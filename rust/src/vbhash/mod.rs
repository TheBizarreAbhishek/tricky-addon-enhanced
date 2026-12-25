pub mod keystore;

use std::path::Path;

use anyhow::{Context, Result};
use tracing::{debug, info, warn};

use crate::config::Config;

const BOOT_HASH_FILE: &str = "/data/adb/boot_hash";
const TEESIM_CONFIG_FILE: &str = "/data/adb/teesim/config.json";
const TEESIM_HARVEST_FILE: &str = "/data/adb/teesim/harvested.json";

pub fn handle_vbhash(action: crate::cli::VbhashAction, cfg: &Config) -> Result<()> {
    use crate::cli::VbhashAction;
    match action {
        VbhashAction::Extract => {
            if !cfg.vbhash.enabled {
                println!("vbhash disabled");
                return Ok(());
            }
            match extract() {
                Ok(hash) => {
                    if let Err(e) = sync_teesim(&hash) {
                        warn!("failed to sync verifiedBootHash to TEESimulator: {e}");
                    }
                    println!("{hash}");
                    Ok(())
                }
                Err(e) => Err(e),
            }
        }
        VbhashAction::Pass => {
            if !cfg.vbhash.enabled {
                debug!("vbhash disabled, skipping pass");
                return Ok(());
            }
            pass()
        }
        VbhashAction::Show => {
            match get_stored() {
                Some(hash) => println!("{hash}"),
                None => println!("no valid hash stored"),
            }
            Ok(())
        }
        VbhashAction::AutoSet => {
            let hash = auto_set()?;
            println!("{hash}");
            Ok(())
        }
        VbhashAction::Sync { hash } => {
            let target_hash = match hash {
                Some(h) => {
                    let lower = h.trim().to_ascii_lowercase();
                    if !verify_hash_format(&lower) {
                        anyhow::bail!("invalid verified boot hash format");
                    }
                    lower
                }
                None => extract()?,
            };
            let synced = sync_teesim(&target_hash)?;
            if synced {
                println!("synced {target_hash} to teesim");
            } else {
                println!("teesim config not present");
            }
            Ok(())
        }
    }
}

pub fn get_stored() -> Option<String> {
    let content = std::fs::read_to_string(BOOT_HASH_FILE).ok()?;
    let hash = content.lines().next()?.trim().to_string();
    if verify_hash_format(&hash) {
        Some(hash)
    } else {
        None
    }
}

pub fn persist(hash: &str, source: &str) -> Result<()> {
    info!("persisting vbhash from {source}");
    crate::platform::fs::atomic_write(Path::new(BOOT_HASH_FILE), hash.as_bytes())
        .context("failed to write boot_hash")?;
    std::process::Command::new("chmod")
        .args(["644", BOOT_HASH_FILE])
        .status()
        .ok();
    Ok(())
}

pub fn extract_from_property() -> Option<String> {
    let val = crate::platform::props::getprop("ro.boot.vbmeta.digest")?;
    let lower = val.to_ascii_lowercase();
    if verify_hash_format(&lower) {
        Some(lower)
    } else {
        None
    }
}

pub fn extract_from_teesim_harvest() -> Option<String> {
    let content = std::fs::read_to_string(TEESIM_HARVEST_FILE).ok()?;
    let json: serde_json::Value = serde_json::from_str(&content).ok()?;
    let val = json.get("verifiedBootHash")?.as_str()?.trim();
    let lower = val.to_ascii_lowercase();
    if verify_hash_format(&lower) && lower != "0".repeat(64) {
        Some(lower)
    } else {
        None
    }
}

pub fn extract() -> Result<String> {
    let stored = get_stored();

    if let Some(hash) = extract_from_property() {
        if stored.as_deref() != Some(&*hash) {
            debug!("vbhash changed, updating persisted file");
            persist(&hash, "property")?;
        }
        return Ok(hash);
    }

    if let Some(hash) = extract_from_teesim_harvest() {
        if stored.as_deref() != Some(&*hash) {
            persist(&hash, "teesim-harvest")?;
        }
        return Ok(hash);
    }

    if let Some(hash) = stored {
        debug!("property unavailable, using persisted hash");
        return Ok(hash);
    }

    match keystore::extract_from_apk() {
        Ok(hash) => {
            persist(&hash, "apk")?;
            Ok(hash)
        }
        Err(e) => {
            warn!("all vbhash extraction methods failed");
            Err(e).context("all VBHash extraction methods failed")
        }
    }
}

pub fn sync_teesim(hash: &str) -> Result<bool> {
    let path = Path::new(TEESIM_CONFIG_FILE);
    if !path.is_file() {
        return Ok(false);
    }
    let content = std::fs::read_to_string(path)
        .context("failed to read TEESimulator config.json")?;
    let mut json: serde_json::Value = serde_json::from_str(&content)
        .context("failed to parse TEESimulator config.json")?;

    let mut changed = false;
    if let Some(profiles) = json.get_mut("profiles").and_then(|v| v.as_object_mut()) {
        for (name, profile) in profiles.iter_mut() {
            if let Some(obj) = profile.as_object_mut() {
                let cur = obj.get("verifiedBootHash").and_then(|v| v.as_str()).unwrap_or("");
                if !cur.eq_ignore_ascii_case(hash) {
                    info!("updating verifiedBootHash on TEESimulator profile '{name}'");
                    obj.insert(
                        "verifiedBootHash".to_string(),
                        serde_json::Value::String(hash.to_string()),
                    );
                    changed = true;
                }
            }
        }
    }

    if changed {
        let bytes = serde_json::to_vec_pretty(&json)
            .context("failed to serialize TEESimulator config.json")?;
        crate::platform::fs::atomic_write(path, &bytes)
            .context("failed to write TEESimulator config.json")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644));
        }
        info!("synced verifiedBootHash into TEESimulator config.json");
    }

    Ok(true)
}

pub fn auto_set() -> Result<String> {
    let hash = extract()?;
    persist(&hash, "auto-set")?;
    if let Err(e) = crate::platform::props::set("ro.boot.vbmeta.digest", &hash) {
        warn!("resetprop-rs failed for ro.boot.vbmeta.digest ({e}), trying system resetprop");
        let _ = std::process::Command::new("resetprop")
            .args(["-n", "ro.boot.vbmeta.digest", &hash])
            .status();
    }
    if let Err(e) = sync_teesim(&hash) {
        warn!("failed to sync verifiedBootHash to TEESimulator: {e}");
    }
    info!("vbhash auto-set complete: {}", &hash[..8]);
    Ok(hash)
}

pub fn pass() -> Result<()> {
    let hash = extract()?;
    if let Err(e) = sync_teesim(&hash) {
        warn!("failed to sync verifiedBootHash to TEESimulator during pass: {e}");
    }
    info!("vbhash pass complete: {}", &hash[..8]);
    Ok(())
}

fn verify_hash_format(hash: &str) -> bool {
    hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())
}
