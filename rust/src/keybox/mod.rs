pub mod sources;
pub mod validate;
pub mod generate;

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context, Result, bail};
use serde::{Serialize, Deserialize};
use tracing::{info, warn, error};

use crate::cli::KeyboxAction;
use crate::config::Config;
use crate::platform::fs::atomic_write;

const TARGET_KEYBOX: &str = "/data/adb/tricky_store/keybox.xml";
const BACKUP_KEYBOX: &str = "/data/adb/tricky_store/keybox.xml.bak";
const TEESIM_DIR: &str = "/data/adb/teesim";
const TEESIM_KEYBOX: &str = "/data/adb/teesim/keybox.xml";
const TEESIM_BACKUP_KEYBOX: &str = "/data/adb/teesim/keybox.xml.bak";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyboxSource {
    #[default]
    Takr,
    Meow,
    Custom,
}

impl fmt::Display for KeyboxSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Takr => write!(f, "takr"),
            Self::Meow => write!(f, "meow"),
            Self::Custom => write!(f, "custom"),
        }
    }
}

impl FromStr for KeyboxSource {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        match s.to_ascii_lowercase().as_str() {
            "takr" | "yurikey" | "upstream" => Ok(Self::Takr),
            "meow" | "megatron" => Ok(Self::Meow),
            "custom" => Ok(Self::Custom),
            _ => bail!("unknown keybox source: {s}"),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SourceInfo {
    pub name: String,
    pub active: bool,
}

#[derive(Debug)]
pub struct FetchResult {
    pub source: &'static str,
}

pub fn handle_keybox(action: KeyboxAction, cfg: &Config) -> Result<()> {
    match action {
        KeyboxAction::Fetch => {
            let result = fetch(cfg)?;
            println!("keybox fetched from {}", result.source);
            Ok(())
        }
        KeyboxAction::Catalog => {
            let entries = sources::fetch_takr_catalog()?;
            println!("{}", serde_json::to_string(&entries)?);
            Ok(())
        }
        KeyboxAction::InstallEntry { source, version } => {
            let data = sources::fetch_takr_entry(&source, &version)?;
            let report = validate::validate_full(&data)
                .with_context(|| format!("validating {source}/{version}"))?;
            if !report.ok {
                let summary = report
                    .keys
                    .iter()
                    .filter(|k| !k.ok)
                    .map(|k| format!("{}: {}", k.algorithm, k.errors.join(", ")))
                    .collect::<Vec<_>>()
                    .join(" | ");
                bail!("{source}/{version} failed validation: {summary}");
            }
            install_data(&data)?;
            println!("installed {source} {version}");
            Ok(())
        }
        KeyboxAction::Validate { path } => {
            use std::io::Write;
            let default_path = if Path::new(TARGET_KEYBOX).exists() {
                TARGET_KEYBOX
            } else if Path::new(TEESIM_KEYBOX).exists() {
                TEESIM_KEYBOX
            } else {
                TARGET_KEYBOX
            };
            let target = path.as_deref().unwrap_or(default_path);
            let report = validate::validate_file_full(Path::new(target))?;
            let mut stdout = std::io::stdout().lock();
            writeln!(stdout, "{}", serde_json::to_string_pretty(&report)?)?;
            stdout.flush()?;
            if report.ok {
                Ok(())
            } else {
                bail!("keybox validation failed: {target}")
            }
        }
        KeyboxAction::SetCustom { path } => {
            set_custom(Path::new(&path))?;
            println!("custom keybox installed from {path}");
            Ok(())
        }
        KeyboxAction::Sources => {
            let sources = get_sources(cfg);
            let json = serde_json::to_string_pretty(&sources)?;
            println!("{json}");
            Ok(())
        }
        KeyboxAction::Generate => {
            generate::generate_and_install()?;
            println!("device keybox generated");
            Ok(())
        }
        KeyboxAction::Backup => {
            backup()?;
            println!("keybox backed up");
            Ok(())
        }
    }
}

pub fn fetch(config: &Config) -> Result<FetchResult> {
    let preferred = KeyboxSource::from_str(&config.keybox.source).unwrap_or_else(|e| {
        warn!("keybox source {:?} invalid ({e}); defaulting to takr", config.keybox.source);
        KeyboxSource::default()
    });
    let custom_url = &config.keybox.custom_url;

    let order = build_source_order(preferred);
    let existing_hash = current_keybox_hash();

    for source in &order {
        let result = match source {
            KeyboxSource::Takr => sources::fetch_takr(),
            KeyboxSource::Meow => sources::fetch_meow(),
            KeyboxSource::Custom => {
                if custom_url.is_empty() {
                    continue;
                }
                sources::fetch_custom_url(custom_url)
            }
        };

        match result {
            Ok(data) => {
                let report = match validate::validate_full(&data) {
                    Ok(r) => r,
                    Err(e) => {
                        warn!("keybox from {} parse failed: {e}", source);
                        continue;
                    }
                };
                if !report.ok {
                    let summary = report
                        .keys
                        .iter()
                        .filter(|k| !k.ok)
                        .map(|k| format!("{}={}", k.algorithm, k.errors.join(",")))
                        .collect::<Vec<_>>()
                        .join("; ");
                    warn!("keybox from {} rejected: {summary}", source);
                    continue;
                }
                let root_type = report
                    .keys
                    .first()
                    .map(|k| k.root_type.as_snake_case())
                    .unwrap_or("unknown");
                let new_hash = sources::compute_sha256(&data);
                if !new_hash.is_empty() && Some(&new_hash) == existing_hash.as_ref() {
                    info!("keybox from {} (root={root_type}) identical to installed, skipping", source);
                    return Ok(FetchResult { source: source_label(source) });
                }
                install_data(&data)?;
                info!("keybox installed from {} (root={root_type})", source);
                return Ok(FetchResult { source: source_label(source) });
            }
            Err(e) => {
                warn!("keybox source {} failed: {e}", source);
            }
        }
    }

    if has_valid_existing_keybox() {
        warn!("all remote sources failed, preserving existing keybox");
        return Ok(FetchResult { source: "existing" });
    }

    bail!("all keybox sources failed")
}

pub fn backup() -> Result<()> {
    let (target, bak_path) = if Path::new(TARGET_KEYBOX).exists() {
        (TARGET_KEYBOX, BACKUP_KEYBOX)
    } else if Path::new(TEESIM_KEYBOX).exists() {
        (TEESIM_KEYBOX, TEESIM_BACKUP_KEYBOX)
    } else {
        bail!("no keybox to backup at {}", TARGET_KEYBOX);
    };
    let bak = Path::new(bak_path);
    if bak.exists() {
        let bak1 = PathBuf::from(format!("{bak_path}.1"));
        std::fs::rename(bak, &bak1)
            .context("failed to rotate backup")?;
    }
    std::fs::copy(target, bak)
        .context("failed to create keybox backup")?;
    info!("keybox backed up to {bak_path}");
    Ok(())
}

pub fn set_custom(path: &Path) -> Result<()> {
    if !path.exists() {
        bail!("custom keybox not found: {}", path.display());
    }
    let data = std::fs::read(path)?;
    let report = validate::validate_full(&data)
        .with_context(|| format!("validating {}", path.display()))?;
    if !report.ok {
        let summary = report
            .keys
            .iter()
            .filter(|k| !k.ok)
            .map(|k| format!("Keybox#{}/Key#{} ({}): {}", k.keybox_index, k.key_index, k.algorithm, k.errors.join("; ")))
            .collect::<Vec<_>>()
            .join(" | ");
        bail!("custom keybox failed validation: {summary}");
    }
    install_data(&data)?;
    let root_type = report
        .keys
        .first()
        .map(|k| k.root_type.as_snake_case())
        .unwrap_or("unknown");
    info!("custom keybox installed from {} (root={root_type})", path.display());
    Ok(())
}

pub fn get_sources(config: &Config) -> Vec<SourceInfo> {
    let active = KeyboxSource::from_str(&config.keybox.source).unwrap_or_else(|e| {
        warn!("keybox source {:?} invalid ({e}); defaulting to takr", config.keybox.source);
        KeyboxSource::default()
    });
    vec![
        SourceInfo { name: "takr".into(), active: active == KeyboxSource::Takr },
        SourceInfo { name: "meow".into(), active: active == KeyboxSource::Meow },
        SourceInfo { name: "custom".into(), active: active == KeyboxSource::Custom },
    ]
}

fn build_source_order(preferred: KeyboxSource) -> Vec<KeyboxSource> {
    let all = [
        KeyboxSource::Takr,
        KeyboxSource::Meow,
        KeyboxSource::Custom,
    ];
    let mut order = vec![preferred];
    for s in all {
        if s != preferred {
            order.push(s);
        }
    }
    order
}

fn install_data(data: &[u8]) -> Result<()> {
    if Path::new(TARGET_KEYBOX).exists() {
        if let Err(e) = backup() {
            error!("backup failed before install: {e}");
            bail!("aborting keybox install: backup failed");
        }
    }
    atomic_write(Path::new(TARGET_KEYBOX), data)
        .context("failed to write keybox")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            TARGET_KEYBOX,
            std::fs::Permissions::from_mode(0o600),
        );
    }
    mirror_to_teesim(data);
    Ok(())
}

pub(crate) fn mirror_to_teesim(data: &[u8]) {
    if !Path::new(TEESIM_DIR).is_dir() {
        return;
    }
    let teesim_kb = Path::new(TEESIM_KEYBOX);
    if teesim_kb.exists() {
        if let Err(e) = std::fs::copy(teesim_kb, TEESIM_BACKUP_KEYBOX) {
            warn!("failed to backup TEESimulator keybox: {e}");
        }
    }
    if let Err(e) = atomic_write(teesim_kb, data) {
        warn!("failed to mirror keybox to TEESimulator: {e}");
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            teesim_kb,
            std::fs::Permissions::from_mode(0o644),
        );
    }
    info!("mirrored keybox to {}", TEESIM_KEYBOX);
}

fn current_keybox_hash() -> Option<String> {
    let data = std::fs::read(TARGET_KEYBOX)
        .or_else(|_| std::fs::read(TEESIM_KEYBOX))
        .ok()?;
    let hash = sources::compute_sha256(&data);
    if hash.is_empty() { None } else { Some(hash) }
}

pub fn has_valid_existing_keybox() -> bool {
    [TARGET_KEYBOX, TEESIM_KEYBOX].iter().any(|p| {
        let path = Path::new(p);
        path.exists() && validate::validate_file(path).is_ok()
    })
}

fn source_label(s: &KeyboxSource) -> &'static str {
    match s {
        KeyboxSource::Takr => "takr",
        KeyboxSource::Meow => "meow",
        KeyboxSource::Custom => "custom",
    }
}
