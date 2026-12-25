use std::path::Path;
use tracing::{info, warn};
use crate::platform::fs::atomic_write;

const TARGET_FILE: &str = "/data/adb/tricky_store/target.txt";
const TEESIM_CONFIG_FILE: &str = "/data/adb/teesim/config.json";
pub(crate) const AUTO_ADDED: &str = "/data/adb/tricky_store/.automation/auto_added.txt";

pub fn read_target() -> anyhow::Result<Vec<String>> {
    let path = Path::new(TARGET_FILE);
    if !path.exists() {
        return Ok(read_teesim_apps()
            .into_iter()
            .map(|l| strip_suffix(&l).to_string())
            .collect());
    }
    let content = std::fs::read_to_string(path)?;
    Ok(content
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| strip_suffix(l).to_string())
        .collect())
}

pub fn read_target_raw() -> anyhow::Result<Vec<String>> {
    let path = Path::new(TARGET_FILE);
    if !path.exists() {
        return Ok(read_teesim_apps());
    }
    let content = std::fs::read_to_string(path)?;
    Ok(content
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

pub fn write_target(entries: &[String]) -> anyhow::Result<()> {
    let mut content = entries.join("\n");
    if !content.is_empty() {
        content.push('\n');
    }
    atomic_write(Path::new(TARGET_FILE), content.as_bytes())?;
    if let Err(e) = sync_teesim_apps(entries) {
        warn!("failed to sync target apps to TEESimulator: {e}");
    }
    Ok(())
}

fn read_teesim_apps() -> Vec<String> {
    let Ok(content) = std::fs::read_to_string(TEESIM_CONFIG_FILE) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) else {
        return Vec::new();
    };
    val.get("profiles")
        .and_then(|p| p.get("default"))
        .and_then(|d| d.get("apps"))
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn sync_teesim_apps(entries: &[String]) -> anyhow::Result<bool> {
    let path = Path::new(TEESIM_CONFIG_FILE);
    if !path.exists() {
        return Ok(false);
    }
    let content = std::fs::read_to_string(path)?;
    let mut root: serde_json::Value = serde_json::from_str(&content)?;

    let Some(default_profile) = root
        .get_mut("profiles")
        .and_then(|p| p.get_mut("default"))
        .and_then(|d| d.as_object_mut())
    else {
        return Ok(false);
    };

    let existing: Vec<String> = default_profile
        .get("apps")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let mut desired: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for entry in entries {
        let trimmed = entry.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let clean = strip_suffix(trimmed).to_string();
        if !clean.is_empty() && seen.insert(clean.clone()) {
            desired.push(clean);
        }
    }

    // Preserve existing multi-user entries (e.g. com.google.android.gms@150)
    // AND automatically mirror any targeted user-0 package installed in secondary
    // profiles (Samsung Secure Folder 150, Dual Messenger 95, Work Profile 10, etc.).
    let base_pkgs: Vec<String> = desired
        .iter()
        .filter(|p| !p.contains('@'))
        .cloned()
        .collect();
    for old in &existing {
        if let Some((base, _user)) = old.split_once('@') {
            if seen.contains(base) && seen.insert(old.clone()) {
                desired.push(old.clone());
            }
        }
    }
    if let Ok(user_dirs) = std::fs::read_dir("/data/user") {
        let mut uids: Vec<String> = user_dirs
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                if name != "0" && !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()) {
                    Some(name)
                } else {
                    None
                }
            })
            .collect();
        uids.sort();
        for uid in uids {
            let user_root = Path::new("/data/user").join(&uid);
            for base in &base_pkgs {
                if user_root.join(base).exists() {
                    let entry = format!("{base}@{uid}");
                    if seen.insert(entry.clone()) {
                        desired.push(entry);
                    }
                }
            }
        }
    }

    if existing == desired {
        return Ok(false);
    }

    default_profile.insert(
        "apps".to_string(),
        serde_json::Value::Array(
            desired
                .into_iter()
                .map(serde_json::Value::String)
                .collect(),
        ),
    );

    let json = serde_json::to_string_pretty(&root)?;
    atomic_write(path, json.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644));
    }
    info!("synced target apps into TEESimulator config.json");
    Ok(true)
}

pub fn add_package(pkg: &str, exclude_list: &[String]) -> anyhow::Result<bool> {
    if is_excluded(pkg, exclude_list) {
        return Ok(false);
    }

    let lines = read_target_raw()?;
    let bare = strip_suffix(pkg);

    for line in &lines {
        if strip_suffix(line) == bare {
            return Ok(false);
        }
    }

    let mut lines = lines;
    lines.push(pkg.to_string());
    write_target(&lines)?;
    Ok(true)
}

pub fn remove_package(pkg: &str) -> anyhow::Result<bool> {
    let lines = read_target_raw()?;
    let original_len = lines.len();
    let bare = strip_suffix(pkg);
    let filtered: Vec<String> = lines
        .into_iter()
        .filter(|l| strip_suffix(l) != bare)
        .collect();

    let changed = filtered.len() != original_len;
    if changed {
        write_target(&filtered)?;
    }
    Ok(changed)
}

pub(crate) fn record_auto_added(pkg: &str) -> anyhow::Result<()> {
    let path = Path::new(AUTO_ADDED);
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let bare = strip_suffix(pkg);
    if existing.lines().any(|l| strip_suffix(l.trim()) == bare) {
        return Ok(());
    }
    let mut content = existing;
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(pkg);
    content.push('\n');
    atomic_write(path, content.as_bytes())
}

pub(crate) fn forget_auto_added(pkg: &str) -> anyhow::Result<()> {
    let path = Path::new(AUTO_ADDED);
    if !path.exists() {
        return Ok(());
    }
    let bare = strip_suffix(pkg);
    let mut content = String::new();
    for line in std::fs::read_to_string(path)?.lines() {
        if strip_suffix(line.trim()) != bare {
            content.push_str(line);
            content.push('\n');
        }
    }
    atomic_write(path, content.as_bytes())
}

pub(crate) fn write_auto_added(entries: &[String]) -> anyhow::Result<()> {
    let mut content = entries.join("\n");
    if !content.is_empty() {
        content.push('\n');
    }
    atomic_write(Path::new(AUTO_ADDED), content.as_bytes())
}

fn is_excluded(pkg: &str, exclude_list: &[String]) -> bool {
    exclude_list.iter().any(|pattern| {
        if pattern.ends_with('*') {
            let prefix = &pattern[..pattern.len() - 1];
            pkg.starts_with(prefix)
        } else {
            pkg == pattern
        }
    })
}

fn strip_suffix(s: &str) -> &str {
    s.trim_end_matches('!').trim_end_matches('?')
}
