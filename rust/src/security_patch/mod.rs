pub mod bulletin;

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Serialize;
use tracing::{info, warn};

use crate::cli::SecurityPatchAction;
use crate::config::Config;
use crate::platform::fs::atomic_write;
use crate::platform::props::{getprop, set as prop_set};

const TS_DIR: &str = "/data/adb/tricky_store";
const SECURITY_PATCH_FILE: &str = "/data/adb/tricky_store/security_patch.txt";
const DEVCONFIG_TOML: &str = "/data/adb/tricky_store/devconfig.toml";
const TS_MODULE_PROP: &str = "/data/adb/modules/tricky_store/module.prop";
const TEESIM_CONFIG_FILE: &str = "/data/adb/teesim/config.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TrickyStoreVariant {
    James,
    Standard,
    Legacy,
}

impl std::fmt::Display for TrickyStoreVariant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::James => write!(f, "James"),
            Self::Standard => write!(f, "Standard"),
            Self::Legacy => write!(f, "Legacy"),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PatchDates {
    pub system: String,
    pub boot: String,
    pub vendor: String,
}

pub fn handle_security_patch(action: SecurityPatchAction, cfg: &Config) -> Result<()> {
    match action {
        SecurityPatchAction::Set => {
            set(cfg)?;
            println!("security patch dates applied");
            Ok(())
        }
        SecurityPatchAction::Update { force } => {
            if force {
                update_force()?;
            } else {
                update(cfg)?;
            }
            println!("security patch dates updated");
            Ok(())
        }
        SecurityPatchAction::Show => {
            let output = show_current()?;
            println!("{output}");
            Ok(())
        }
        SecurityPatchAction::SetCustom { system, boot, vendor } => {
            set_custom(&system, &boot, &vendor)?;
            println!("custom security patch dates applied");
            Ok(())
        }
    }
}

pub fn read_device_dates() -> PatchDates {
    PatchDates {
        system: get_system_patch_date().unwrap_or_default(),
        boot: get_boot_patch_date().unwrap_or_default(),
        vendor: get_vendor_patch_date().unwrap_or_default(),
    }
}

pub fn get_system_patch_date() -> Option<String> {
    getprop("ro.build.version.security_patch")
}

pub fn get_boot_patch_date() -> Option<String> {
    getprop("ro.bootimage.build.date.security_patch")
        .or_else(|| getprop("ro.vendor.build.security_patch"))
        .or_else(|| getprop("ro.build.version.security_patch"))
}

pub fn get_vendor_patch_date() -> Option<String> {
    getprop("ro.vendor.build.security_patch")
        .or_else(|| getprop("ro.build.version.security_patch"))
}

pub fn detect_variant() -> TrickyStoreVariant {
    let prop_content = std::fs::read_to_string(TS_MODULE_PROP).unwrap_or_default();

    if prop_content.contains("James") && !prop_content.contains("beakthoven") {
        return TrickyStoreVariant::James;
    }

    if prop_content.contains("TEESimulator") || prop_content.contains("beakthoven") {
        return TrickyStoreVariant::Standard;
    }

    if let Some(version) = extract_version_code(&prop_content) {
        if version >= 158 {
            return TrickyStoreVariant::Standard;
        }
    }

    TrickyStoreVariant::Legacy
}

pub fn set(config: &Config) -> Result<()> {
    let dates = if config.security_patch.custom_date.is_empty() {
        read_device_dates()
    } else {
        PatchDates {
            system: config.security_patch.custom_date.clone(),
            boot: config.security_patch.custom_date.clone(),
            vendor: config.security_patch.custom_date.clone(),
        }
    };

    if dates.system.is_empty() {
        bail!("cannot read system security patch date");
    }

    let variant = detect_variant();
    info!("detected TrickyStore variant: {variant}");
    if patch_file_already_matches(&variant, &dates) {
        if let Err(e) = sync_teesim_patch_levels(&dates) {
            warn!("failed to sync patchLevel to TEESimulator: {e}");
        }
        if !matches!(variant, TrickyStoreVariant::Legacy) {
            sync_security_patch_props(&dates);
        }
        return Ok(());
    }
    write_patch_dates(&variant, &dates)
}

fn patch_file_already_matches(variant: &TrickyStoreVariant, dates: &PatchDates) -> bool {
    match variant {
        TrickyStoreVariant::Standard => {
            let Ok(content) = std::fs::read_to_string(SECURITY_PATCH_FILE) else { return false; };
            content.contains(&format!("system={}", dates.system))
                && content.contains(&format!("boot={}", dates.boot))
                && content.contains(&format!("vendor={}", dates.vendor))
        }
        TrickyStoreVariant::James => {
            let Ok(content) = std::fs::read_to_string(DEVCONFIG_TOML) else { return false; };
            content.contains(&format!("securityPatch = \"{}\"", dates.system))
        }
        TrickyStoreVariant::Legacy => false,
    }
}

pub fn set_custom(system: &str, boot: &str, vendor: &str) -> Result<()> {
    let device = read_device_dates();
    let dates = PatchDates {
        system: if system == "prop" { device.system } else { system.to_string() },
        boot: if boot == "prop" { device.boot } else { boot.to_string() },
        vendor: if vendor == "prop" { device.vendor } else { vendor.to_string() },
    };

    let variant = detect_variant();
    write_patch_dates(&variant, &dates)
}

pub fn update(config: &Config) -> Result<()> {
    if !config.security_patch.auto_update {
        info!("security patch auto-update is disabled");
        return Ok(());
    }
    if !config.security_patch.custom_date.is_empty() {
        info!("enforcing user custom patch: {}", config.security_patch.custom_date);
        return set(config);
    }
    update_force()
}

pub fn update_force() -> Result<()> {
    let latest = bulletin::fetch_latest_patch()?;
    let dates = PatchDates {
        system: latest.clone(),
        boot: latest.clone(),
        vendor: latest,
    };

    let variant = detect_variant();
    info!("updating security patch to {} (variant: {variant})", dates.system);
    write_patch_dates(&variant, &dates)
}

pub fn show_current() -> Result<String> {
    let variant = detect_variant();
    let dates = read_device_dates();
    let mut output = String::new();

    output.push_str(&format!("variant: {variant}\n"));
    output.push_str(&format!("system: {}\n", dates.system));
    output.push_str(&format!("boot: {}\n", dates.boot));
    output.push_str(&format!("vendor: {}\n", dates.vendor));

    match variant {
        TrickyStoreVariant::James => {
            let path = Path::new(DEVCONFIG_TOML);
            if path.exists() {
                let content = std::fs::read_to_string(path)?;
                if let Some(line) = content.lines().find(|l| l.starts_with("securityPatch")) {
                    output.push_str(&format!("config: {line}\n"));
                }
            }
            output.push_str(&format!("config_file: {DEVCONFIG_TOML}\n"));
        }
        TrickyStoreVariant::Standard => {
            let path = Path::new(SECURITY_PATCH_FILE);
            if path.exists() {
                let content = std::fs::read_to_string(path)?;
                output.push_str(&format!("config_content:\n{content}"));
            }
            output.push_str(&format!("config_file: {SECURITY_PATCH_FILE}\n"));
        }
        TrickyStoreVariant::Legacy => {
            output.push_str("config_file: (resetprop only)\n");
        }
    }

    Ok(output)
}

fn write_patch_dates(variant: &TrickyStoreVariant, dates: &PatchDates) -> Result<()> {
    crate::platform::fs::ensure_dir(Path::new(TS_DIR))?;

    let res = match variant {
        TrickyStoreVariant::James => write_james(dates),
        TrickyStoreVariant::Standard => write_standard(dates),
        TrickyStoreVariant::Legacy => write_legacy(dates),
    };
    if res.is_ok() {
        if let Err(e) = sync_teesim_patch_levels(dates) {
            warn!("failed to sync patchLevel to TEESimulator: {e}");
        }
        // Keep system & vendor security patch props aligned across all engines
        // so Play Integrity never sees 2026-12-01 vs 2026-12-05 mismatch.
        if !matches!(variant, TrickyStoreVariant::Legacy) {
            sync_security_patch_props(dates);
        }
    }
    res
}

pub fn sync_props_from_saved() {
    let variant = detect_variant();
    if matches!(variant, TrickyStoreVariant::Legacy) {
        return;
    }
    let mut dates = PatchDates {
        system: String::new(),
        boot: String::new(),
        vendor: String::new(),
    };
    if let Ok(content) = std::fs::read_to_string(TEESIM_CONFIG_FILE) {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) {
            if let Some(pl) = json
                .get("profiles")
                .and_then(|p| p.get("default"))
                .and_then(|d| d.get("patchLevel"))
            {
                if let Some(s) = pl.get("system").and_then(|x| x.as_str()) {
                    dates.system = s.to_string();
                }
                if let Some(v) = pl.get("vendor").and_then(|x| x.as_str()) {
                    dates.vendor = v.to_string();
                }
                if let Some(b) = pl.get("boot").and_then(|x| x.as_str()) {
                    dates.boot = b.to_string();
                }
            }
        }
    }
    if dates.system.is_empty() {
        if let Ok(content) = std::fs::read_to_string(SECURITY_PATCH_FILE) {
            for line in content.lines() {
                if let Some(v) = line.strip_prefix("system=") {
                    dates.system = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("vendor=") {
                    dates.vendor = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("boot=") {
                    dates.boot = v.trim().to_string();
                }
            }
        }
    }
    if dates.vendor.is_empty() && !dates.system.is_empty() {
        dates.vendor = dates.system.clone();
    }
    if !dates.system.is_empty() || !dates.vendor.is_empty() {
        sync_security_patch_props(&dates);
    }
}

fn sync_security_patch_props(dates: &PatchDates) {
    if !dates.system.is_empty()
        && getprop("ro.build.version.security_patch").as_deref() != Some(dates.system.as_str())
    {
        if let Err(e) = prop_set("ro.build.version.security_patch", &dates.system) {
            warn!("failed to sync ro.build.version.security_patch: {e}");
        }
    }
    if !dates.vendor.is_empty()
        && getprop("ro.vendor.build.security_patch").as_deref() != Some(dates.vendor.as_str())
    {
        if let Err(e) = prop_set("ro.vendor.build.security_patch", &dates.vendor) {
            warn!("failed to sync ro.vendor.build.security_patch: {e}");
        }
    }
}

pub fn sync_teesim_patch_levels(dates: &PatchDates) -> Result<bool> {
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
                let pl = obj
                    .entry("patchLevel".to_string())
                    .or_insert_with(|| serde_json::json!({}));
                if let Some(pl_obj) = pl.as_object_mut() {
                    for (k, v) in [
                        ("system", dates.system.as_str()),
                        ("vendor", dates.vendor.as_str()),
                        ("boot", dates.boot.as_str()),
                    ] {
                        if !v.is_empty() && pl_obj.get(k).and_then(|x| x.as_str()) != Some(v) {
                            info!("updating patchLevel.{k}='{v}' on TEESimulator profile '{name}'");
                            pl_obj.insert(k.to_string(), serde_json::Value::String(v.to_string()));
                            changed = true;
                        }
                    }
                }
            }
        }
    }

    if changed {
        let bytes = serde_json::to_vec_pretty(&json)
            .context("failed to serialize TEESimulator config.json")?;
        atomic_write(path, &bytes)
            .context("failed to write TEESimulator config.json")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644));
        }
        info!("synced patchLevel into TEESimulator config.json");
    }

    Ok(true)
}

fn write_james(dates: &PatchDates) -> Result<()> {
    let path = Path::new(DEVCONFIG_TOML);
    let content = if path.exists() {
        std::fs::read_to_string(path)?
    } else {
        String::new()
    };

    let new_line = format!("securityPatch = \"{}\"", dates.system);

    let updated = if content.contains("securityPatch") {
        content.lines()
            .map(|line| {
                if line.trim_start().starts_with("securityPatch") {
                    new_line.as_str()
                } else {
                    line
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else if content.contains("[deviceProps]") {
        content.lines()
            .flat_map(|line| {
                if line.trim() == "[deviceProps]" {
                    vec![line, &new_line as &str]
                } else {
                    vec![line]
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else if content.is_empty() {
        new_line
    } else {
        format!("{content}\n{new_line}")
    };

    atomic_write(path, updated.as_bytes())
        .context("failed to write devconfig.toml")?;
    info!("wrote security patch to devconfig.toml: {}", dates.system);
    Ok(())
}

fn write_standard(dates: &PatchDates) -> Result<()> {
    let content = format!(
        "system={}\nboot={}\nvendor={}\n",
        dates.system, dates.boot, dates.vendor
    );
    atomic_write(Path::new(SECURITY_PATCH_FILE), content.as_bytes())
        .context("failed to write security_patch.txt")?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            SECURITY_PATCH_FILE,
            std::fs::Permissions::from_mode(0o644),
        );
    }

    info!("wrote security patch to security_patch.txt");
    Ok(())
}

fn write_legacy(dates: &PatchDates) -> Result<()> {
    if let Err(e) = prop_set("ro.build.version.security_patch", &dates.system) {
        warn!("resetprop-rs system patch failed: {e}");
    }
    if !dates.vendor.is_empty() {
        if let Err(e) = prop_set("ro.vendor.build.security_patch", &dates.vendor) {
            warn!("resetprop-rs vendor patch failed: {e}");
        }
    }
    info!("applied security patch via resetprop-rs");
    Ok(())
}

fn extract_version_code(prop_content: &str) -> Option<u32> {
    prop_content.lines()
        .find(|l| l.starts_with("versionCode="))
        .and_then(|l| l.strip_prefix("versionCode="))
        .and_then(|v| v.trim().parse().ok())
}
