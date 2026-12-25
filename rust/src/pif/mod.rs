pub mod sources;

use std::path::Path;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tracing::info;

pub use sources::PifPayload;
use crate::cli::PifAction;
use crate::config::Config;
use crate::platform::fs::atomic_write;

pub const PRIMARY_PIF: &str = "/data/adb/pif.json";
pub const PRIMARY_PIF_PROP: &str = "/data/adb/pif.prop";
pub const MODULE_PIF_FIX: &str = "/data/adb/modules/playintegrityfix/custom.pif.json";
pub const MODULE_PIF_FORK: &str = "/data/adb/modules/playintegrityfork/custom.pif.json";
pub const TS_PIF: &str = "/data/adb/tricky_store/pif.json";
pub const TEESIM_PIF: &str = "/data/adb/teesim/pif.json";

const MODULES_DIR: &str = "/data/adb/modules";
const KNOWN_PIF_MODULES: &[&str] = &[
    "playintegrityfix",
    "playintegrityfork",
    "playintegrityfix_next",
    "pif_next",
    "playcurl",
    "playcurl_next",
];

fn format_pif_prop(payload: &PifPayload, existing_path: Option<&Path>) -> String {
    let sdk = payload
        .device_initial_sdk_int
        .as_deref()
        .or(payload.first_api_level.as_deref())
        .unwrap_or("34");

    // Preserve user's existing spoof*/DEBUG flags if present
    let mut flags: Vec<(String, String)> = vec![
        ("spoofBuild".into(), "true".into()),
        ("spoofProps".into(), "true".into()),
        ("spoofProvider".into(), "false".into()),
        ("spoofSignature".into(), "false".into()),
        ("spoofVendingBuild".into(), "true".into()),
        ("spoofVendingSdk".into(), "false".into()),
        ("DEBUG".into(), "false".into()),
    ];

    if let Some(p) = existing_path {
        if let Ok(old) = std::fs::read_to_string(p) {
            for line in old.lines() {
                let line = line.trim();
                if let Some((k, v)) = line.split_once('=') {
                    let key = k.trim();
                    if let Some(entry) = flags.iter_mut().find(|(fk, _)| fk == key) {
                        entry.1 = v.trim().to_string();
                    }
                }
            }
        }
    }

    let mut out = format!(
        "FINGERPRINT={}\nMANUFACTURER={}\nMODEL={}\nSECURITY_PATCH={}\nDEVICE_INITIAL_SDK_INT={}\n",
        payload.fingerprint,
        payload.manufacturer,
        payload.model,
        payload.security_patch,
        sdk
    );
    for (k, v) in flags {
        out.push_str(&format!("{k}={v}\n"));
    }
    out
}

fn format_pif_fork_prop(payload: &PifPayload, existing_path: Option<&Path>) -> String {
    let sdk = payload
        .first_api_level
        .as_deref()
        .or(payload.device_initial_sdk_int.as_deref())
        .unwrap_or("34");
    let mut out = format!(
        "MANUFACTURER={}\nMODEL={}\nFINGERPRINT={}\nPRODUCT={}\nDEVICE={}\nSECURITY_PATCH={}\nDEVICE_INITIAL_SDK_INT={}\n",
        payload.manufacturer,
        payload.model,
        payload.fingerprint,
        payload.product,
        payload.device,
        payload.security_patch,
        sdk
    );
    if let Some(p) = existing_path {
        if let Ok(old) = std::fs::read_to_string(p) {
            for line in old.lines() {
                let t = line.trim();
                if t.starts_with("spoof") || t.starts_with("DEBUG=") || t.starts_with("verboseLogs=") {
                    out.push_str(t);
                    out.push('\n');
                }
            }
        }
    }
    out
}

fn write_readable(path: &Path, data: &[u8]) -> Result<()> {
    atomic_write(path, data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644));
    }
    Ok(())
}

pub fn kill_gms() {
    info!("restarting Google Play Services attestation process (com.google.android.gms.unstable)");
    let _ = std::process::Command::new("killall")
        .args(["-9", "com.google.android.gms.unstable"])
        .output();
    let _ = std::process::Command::new("killall")
        .args(["-9", "com.android.vending"])
        .output();
    let _ = std::process::Command::new("killall")
        .args(["com.google.android.gms"])
        .output();
}

pub fn apply(payload: &PifPayload, kill: bool) -> Result<()> {
    let json_bytes = serde_json::to_vec_pretty(payload)
        .context("failed to serialize PIF payload")?;

    // 1. Write primary /data/adb/pif.json and /data/adb/pif.prop
    write_readable(Path::new(PRIMARY_PIF), &json_bytes)
        .context("failed to write /data/adb/pif.json")?;
    let primary_prop_path = Path::new(PRIMARY_PIF_PROP);
    let primary_prop = format_pif_prop(
        payload,
        primary_prop_path.is_file().then_some(primary_prop_path),
    );
    let _ = write_readable(primary_prop_path, primary_prop.as_bytes());

    // 2. Write to Tricky Store & TEESimulator directories if present
    for dir_file in [TS_PIF, TEESIM_PIF] {
        let p = Path::new(dir_file);
        if let Some(parent) = p.parent() {
            if parent.exists() {
                let _ = write_readable(p, &json_bytes);
            }
        }
    }

    // 3. Detect & write to ALL known / installed PIF modules (JSON + PROP formats)
    let mut updated_modules = Vec::new();
    let mods_root = Path::new(MODULES_DIR);
    if let Ok(entries) = std::fs::read_dir(mods_root) {
        for entry in entries.flatten() {
            let mod_dir = entry.path();
            if !mod_dir.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let is_known = KNOWN_PIF_MODULES.contains(&name.as_str());
            let has_pif_file = mod_dir.join("pif.prop").is_file()
                || mod_dir.join("custom.pif.prop").is_file()
                || mod_dir.join("custom.pif.json").is_file();

            if !is_known && !has_pif_file {
                continue;
            }

            let is_fork = name.contains("fork");
            let json_target = mod_dir.join("custom.pif.json");
            let _ = write_readable(&json_target, &json_bytes);

            if is_fork {
                let prop_target = mod_dir.join("custom.pif.prop");
                let content = format_pif_fork_prop(
                    payload,
                    prop_target.is_file().then_some(prop_target.as_path()),
                );
                let _ = write_readable(&prop_target, content.as_bytes());
            } else {
                let prop_target = mod_dir.join("pif.prop");
                let existing = if prop_target.is_file() {
                    Some(prop_target.as_path())
                } else if primary_prop_path.is_file() {
                    Some(primary_prop_path)
                } else {
                    None
                };
                let content = format_pif_prop(payload, existing);
                let _ = write_readable(&prop_target, content.as_bytes());
                if mod_dir.join("custom.pif.prop").is_file() {
                    let _ = write_readable(&mod_dir.join("custom.pif.prop"), content.as_bytes());
                }
            }
            updated_modules.push(name);
        }
    }

    info!(
        "applied PIF: model={}, fingerprint={}, modules={:?}",
        payload.model, payload.fingerprint, updated_modules
    );

    if kill {
        kill_gms();
    }

    Ok(())
}

pub fn fetch_and_apply(cfg: &Config) -> Result<PifPayload> {
    let payload = match cfg.pif.source.to_ascii_lowercase().as_str() {
        "generator" => sources::fetch_generator(Some(&cfg.pif.target_device))?,
        "custom" => sources::fetch_custom(&cfg.pif.custom_url)?,
        _ => sources::fetch_flashstation(&cfg.pif.target_device)?,
    };

    apply(&payload, cfg.pif.kill_gms)?;
    Ok(payload)
}

pub fn read_current() -> Option<PifPayload> {
    let candidates = [
        PRIMARY_PIF,
        MODULE_PIF_FIX,
        MODULE_PIF_FORK,
        TS_PIF,
    ];

    for path in candidates {
        if let Ok(content) = std::fs::read_to_string(path) {
            if let Ok(payload) = serde_json::from_str::<PifPayload>(&content) {
                return Some(payload);
            }
        }
    }

    None
}

pub fn handle_pif(action: PifAction, cfg: &Config) -> Result<()> {
    match action {
        PifAction::Fetch => {
            let pif = fetch_and_apply(cfg)?;
            println!("PIF successfully updated:");
            println!("  Model:       {}", pif.model);
            println!("  Product:     {}", pif.product);
            println!("  Fingerprint: {}", pif.fingerprint);
            println!("  Patch:       {}", pif.security_patch);
            Ok(())
        }
        PifAction::Show => {
            match read_current() {
                Some(pif) => {
                    println!("{}", serde_json::to_string_pretty(&pif)?);
                }
                None => {
                    println!("No active pif.json found");
                }
            }
            Ok(())
        }
        PifAction::SetCustom { path } => {
            let content = std::fs::read_to_string(&path)
                .with_context(|| format!("failed to read custom PIF file at '{path}'"))?;
            let payload: PifPayload = serde_json::from_str(&content)
                .context("file content is not valid PIF JSON")?;
            apply(&payload, cfg.pif.kill_gms)?;
            println!("Custom PIF applied successfully (Model: {})", payload.model);
            Ok(())
        }
        PifAction::Apply => {
            match read_current() {
                Some(pif) => {
                    apply(&pif, true)?;
                    println!("PIF reapplied and GMS restarted");
                }
                None => {
                    bail!("No current PIF found to apply. Run 'ta-enhanced pif fetch' first.");
                }
            }
            Ok(())
        }
        PifAction::KillGms => {
            kill_gms();
            println!("Google Play Services killed");
            Ok(())
        }
    }
}
