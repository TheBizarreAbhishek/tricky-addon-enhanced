<p align="center">
  <h1 align="center">Tricky Addon Enhanced</h1>
  <p align="center"><b>by Abhishek Babu</b></p>
  <p align="center">Automated TrickyStore &amp; TEESimulator management with a Liquid Glass WebUI.</p>
  <p align="center">
    <img src="https://img.shields.io/github/v/release/TheBizarreAbhishek/tricky-addon-enhanced?style=for-the-badge&color=orange" alt="Version">
    <img src="https://img.shields.io/github/actions/workflow/status/TheBizarreAbhishek/tricky-addon-enhanced/build.yml?style=for-the-badge&label=build" alt="Build">
    <img src="https://img.shields.io/badge/License-GPLv3-blue?style=for-the-badge" alt="License">
    <img src="https://img.shields.io/badge/Rust-native-B7410E?style=for-the-badge&logo=rust" alt="Rust">
  </p>
  <p align="center">
    <img src="https://img.shields.io/badge/KernelSU-32234%2B-green?style=for-the-badge" alt="KernelSU">
    <img src="https://img.shields.io/badge/APatch-11159%2B-purple?style=for-the-badge" alt="APatch">
    <img src="https://img.shields.io/badge/Magisk-20.4%2B-00AF9C?style=for-the-badge&logo=magisk" alt="Magisk">
  </p>
</p>

---

> [!NOTE]
> This is **my personal fork** of Tricky Addon Enhanced, maintained by **Abhishek Babu** ([TheBizarreAbhishek](https://github.com/TheBizarreAbhishek)).
>
> Please **do NOT report issues to upstream TrickyStore, TEESimulator, or other upstream projects**. Report bugs or feedback in this repository's [Issues](https://github.com/TheBizarreAbhishek/tricky-addon-enhanced/issues).

---

## What is Tricky Addon Enhanced?

A native Rust daemon + modern WebUI that manages **TrickyStore**, **TrickyStore OSS**, **TEESimulator (v3/v4)**, and **TEESimulator-rs** silently in the background — keybox rotation, security patch spoofing, one-click Verified Boot Hash sync, universal Play Integrity (PIF) syncing, HMA-OSS config restore, attestation engine health monitoring, and instant `inotify`-based target list management.

---

## Why Rust?

A single native Rust daemon replaces multiple polling shell scripts:

| Metric | Shell | Rust |
|---|---|---|
| **Wakeups/day** | 884,449 | ~100 (timer fires only) |
| **JVM spawns/day** | 20,170 | ~200 (only when `pm` is needed) |
| **Processes** | 6 | 1 |
| **Background CPU** | ~28 min/day | <1 min/day |
| **Config reads** | 43,200 forks/day | 0 (in-memory struct) |
| **App detection latency** | 10s–minutes | Instant (`inotify`) |

---

## Features

### Keybox Management
- **Built-in Keybox Repo (T.A.K.R.):** full-screen embedded [`keybox.kowx712.cc`](https://keybox.kowx712.cc/) using the official `postMessage` handshake — tap a keybox to download, validate, and set automatically.
- **Smart Auto-Fetch:** only replaces your current keybox when it is **missing, invalid, expired, or revoked** (leaves valid keyboxes untouched).
- **Custom Keybox Pill:** one-tap **`Load .xml`** file picker and **`Paste XML`** dialog.
- **Backup & Restore:** mirrored across both `/data/adb/tricky_store/` and `/data/adb/teesim/`.
- **Device keybox generation:** ECDSA P-256 + RSA-2048 fallback keygen for AOSP-level attestation.

### Universal Engine Support
- **TrickyStore / TrickyStore OSS / TEESimulator v3 / TEESimulator-rs:** `/data/adb/tricky_store/{keybox.xml,target.txt,security_patch.txt}`.
- **TEESimulator v4.0:** full native support for `/data/adb/teesim/{keybox.xml,config.json}` (syncs `keybox.xml`, `verifiedBootHash`, `patchLevel.{system,vendor,boot}`, and `profiles.default.apps` while preserving multi-user `@userId` entries like `com.google.android.gms@150`).

### Universal Play Integrity (PIF) Auto-Fetch
- Fetches fresh fingerprints and writes both `.json` and `.prop` formats to `/data/adb/pif.{json,prop}`, `/data/adb/{tricky_store,teesim}/pif.json`, and popular PIF modules (`playintegrityfix`, `playintegrityfork`, `playintegrityfix_next`, `pif_next`, `playcurl`, `playcurl_next`, plus any module containing `pif.prop` / `custom.pif.prop` / `custom.pif.json`).
- Custom check interval (`min` / `hr` / `day`) and one-tap **Fetch PIF** & **Restart GMS**.

### Security Patch & Verified Boot Hash
- **Security Patch Auto-Update:** pulls Android Security Bulletin dates, updates `security_patch.txt` / `devconfig.toml`, syncs `TEESimulator v4.0` `patchLevel`, and applies via `resetprop-rs`. Includes custom check interval (`min` / `hr` / `day`).
- **One-click VBHash Auto-Detect & Set:** extracts `ro.boot.vbmeta.digest` (with fallbacks: `teesim/harvested.json` → `/data/adb/boot_hash` → APK), persists `/data/adb/boot_hash`, applies via `resetprop-rs`, and syncs `verifiedBootHash` into `TEESimulator`.

### HMA-OSS & Automation
- **Set HMA-OSS Config:** one-tap restore of the bundled HMA-OSS configuration to `/data/misc/hide_my_applist_*/config.json` with proper ownership (`1000:1000`), mode (`0600`), and SELinux context.
- **Auto-Add New Apps:** toggle directly from the 3-dot menu (`inotify`-driven instant updates).
- **Attestation Engine Health Monitor:** monitors TrickyStore and `TEESimulator` (`teesim`) and restarts on crash with backoff/circuit breaker.
- **Conflict Detection:** detects and handles conflicting modules on install.
- **Custom ROM Identity Hiding:** stock-safe LineageOS property scrubbing.

### Modern Liquid Glass WebUI
- **Apple-style Liquid Glass mode:** toggleable frosted translucent UI (`backdrop-filter: blur() saturate()`, specular gradients, optical rims) with dynamic accent mesh glows.
- **Rainbow Accent Color Picker:** continuous `36px` spectrum bar — pick any hue live with instant persistence across reloads.
- **Clean Navigation:** capsule header pill (`Search` + menu), uniform rounded menu pills, full-screen `Keybox & Automation` page, and full-screen `Keybox Repo` view.
- **23 languages** with RTL support and light/dark mode support.

---

## Compatibility

| Root Manager | Minimum Version | WebUI Support |
|---|---|---|
| **KernelSU** | 32234+ | Built-in |
| **APatch** | 11159+ | Built-in |
| **Magisk** | 20.4+ | [KSUWebUIStandalone](https://github.com/5ec1cff/KSUWebUIStandalone) or [WebUI-X](https://github.com/5ec1cff/WebUI-X) required |

**Requires an attestation engine:** [TEESimulator](https://github.com/JingMatrix/TEESimulator), [TrickyStore](https://github.com/5ec1cff/TrickyStore), or compatible forks.

---

## Installation

1. Download the [latest release](https://github.com/TheBizarreAbhishek/tricky-addon-enhanced/releases/latest).
2. Install via KernelSU, APatch, or Magisk.
3. On KernelSU / APatch, hot install applies immediately without rebooting. Magisk applies on next boot.

During install, press **Vol−** for manual target mode or **Vol+** (or wait 10s) for automatic target mode.

---

## Building from Source

Requires Rust toolchain and Android NDK:

```bash
git clone https://github.com/TheBizarreAbhishek/tricky-addon-enhanced.git
cd tricky-addon-enhanced
bash package.sh --no-bump
```

Packaged ZIPs are written to `release/`. Every push to `main` also builds automatically via [GitHub Actions](https://github.com/TheBizarreAbhishek/tricky-addon-enhanced/actions/workflows/build.yml).

---

## Configuration

Settings can be changed from the **WebUI** or via CLI:

```bash
/data/adb/modules/TA_enhanced/bin/arm64-v8a/ta-enhanced config get keybox.enabled
/data/adb/modules/TA_enhanced/bin/arm64-v8a/ta-enhanced config set pif.interval 43200
```

Config lives at `/data/adb/tricky_store/ta-enhanced/config.toml` and is preserved across reinstalls.

<details>
<summary><b>Key Config Reference</b></summary>

| Key | Default | Description |
|---|---|---|
| `keybox.enabled` | `true` | Auto-fetch valid keybox when expired/revoked |
| `keybox.interval` | `21600` | Seconds between revocation/expiry checks (6h) |
| `security_patch.auto_update` | `true` | Auto security patch updates |
| `security_patch.interval` | `86400` | Seconds between patch checks |
| `pif.auto_update` | `true` | Auto Play Integrity (PIF) fingerprint updates |
| `pif.interval` | `86400` | Seconds between PIF checks |
| `automation.enabled` | `true` | Auto-add new apps to target list |
| `automation.use_inotify` | `true` | Instant app detection via `inotify` |
| `health.enabled` | `true` | Attestation engine health monitor |
| `vbhash.enabled` | `true` | Verified Boot Hash spoofing |

</details>

---

## Troubleshooting

<details>
<summary><b>Fingerprint enrollment fails after install</b></summary>

On some devices, runtime VBMeta digest spoofing can interfere with enrolling new fingerprints. Two escape hatches are available under **Keybox & Automation → Compatibility**:

- `touch /data/adb/disable_vbmeta_digest_spoof` — keeps Play Integrity spoofing, disables only digest rewrite.
- `touch /data/adb/disable_prop_handler` — disables the entire boot-state spoof.

Reboot after toggling. Remove the file to restore default behavior.

</details>

---

## Credits

Huge thanks to all upstream developers and open-source projects whose work made this possible:

- **[Abhishek Babu / TheBizarreAbhishek](https://github.com/TheBizarreAbhishek)** — fork maintainer, Liquid Glass WebUI redesign, rainbow accent picker, `Keybox Repo` (`postMessage`) integration, smart expire/revoke auto-fetch, full `TEESimulator v4.0` support, universal PIF (`.json`/`.prop`) sync, one-click VBHash Auto-Detect, and HMA-OSS config restore
- **[Enginex0](https://github.com/Enginex0)** — original Tricky Addon Enhanced developer and native Rust daemon rewrite
- **[KOWX712](https://github.com/KOWX712/Tricky-Addon-Update-Target-List)** — original Tricky Addon concept, WebUI foundation, and the [T.A.K.R. Keybox Repository](https://keybox.kowx712.cc/) (`postMessage` iframe integration API)
- **[JingMatrix](https://github.com/JingMatrix/TEESimulator)** — TEESimulator
- **[5ec1cff](https://github.com/5ec1cff/TrickyStore)** — TrickyStore attestation module
- **[MeowDump / Integrity-Box](https://github.com/MeowDump/Integrity-Box)** — fallback keybox source
- **[Yurikey](https://github.com/Yurii0307/yurikey)** — original keybox source heritage
- **[XtrLumen / TS-Enhancer-Extreme](https://github.com/XtrLumen/TS-Enhancer-Extreme)** — VBHash extraction concept
- **[Zero-Mount](https://github.com/Enginex0/zeromount)** — WebUI design inspiration
- **[j-hc / zygisk-detach](https://github.com/j-hc/zygisk-detach)** — WebUI template
- **[markedjs / marked](https://github.com/markedjs/marked)** — Markdown rendering

---

## License

This project is licensed under the [GNU General Public License v3.0](LICENSE).
