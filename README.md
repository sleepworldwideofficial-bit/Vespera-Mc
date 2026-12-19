<div align="center">

# ✨ Vespera · 暮星

**Where twilight meets starlight, shape vast worlds one block at a time.**  
*暮色垂落星野，于方寸像素间筑起心中旷野。*

A lightweight, native cross-platform **Minecraft launcher** written in pure **Rust** (`eframe/egui` + `tokio` + `reqwest` + `flate2`).

![Version](https://img.shields.io/badge/version-v1.0.0-10B981?style=flat-square)
![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS-38BDF8?style=flat-square)
![Built with Rust](https://img.shields.io/badge/built%20with-Rust-orange?style=flat-square)
![Language](https://img.shields.io/badge/UI-中文%20%7C%20English-8B5CF6?style=flat-square)

</div>

---

## ✨ Features / 核心特性

### ⚡ Windows & Intel / AMD Hardware Tuning
- **Auto Hardware Detection**: Detects CPU vendor & architecture (Intel hybrid P/E cores, AMD Ryzen X3D / multi-CCD), primary discrete GPU, and system memory.
- **Intel Optimization**: Enables `AES / AESIntrinsics`, `FMA`, and `VectorCmov` (Java 17+); caps GC threads to P-Core scale on hybrid CPUs to reduce frame-time spikes.
- **AMD Optimization**: Enables `AES / SHA`, activates `NUMA` on multi-CCD / X3D CPUs with single-CCD GC thread limits, and applies Radeon OpenGL stability/threading options on Windows.
- **Windows System Boost**: Launches via `javaw.exe` (no console window), supports **High** process priority, one-click **High Performance / Balanced** power plan switching (`powercfg`), and disables conflicting Java2D DDraw/D3D paths.
- **JVM & Graphics Presets**: Balanced G1GC, Aikar Ultra G1GC, ZGC / Extreme ZGC (Java 21+), plus `options.txt` presets (`Balanced` / `High FPS` / `PotatoUltra`) with automatic `.bak` backup & restore.

### 🚀 High-Speed Downloads & Multi-Task Queue
- **Auto Fastest Mirror**: Automatically benchmarks BMCLAPI vs Mojang and MCIM vs Modrinth CDN, with seamless fallback to official sources.
- **Multi-Segment Parallel Downloads**: Files `>= 4MB` supporting HTTP Range automatically use **6 concurrent segments**.
- **Low-Overhead Async I/O**: 64-idle-connection HTTP pool with `tcp_nodelay`, 32 blocking threads, 128KB buffered writes, async SHA-1 verification, and configurable concurrency (`4–64`).
- **Full Queue Control**: Pause, resume, cancel, and monitor live download speed per task or globally.

### 🔐 Multi-Mode Authentication
- **Microsoft Official Login**: Standard desktop OAuth flow (paste redirect URL) and optional Device Code flow (custom Azure Client ID), with silent `refresh_token` renewal before launch.
- **Third-Party Login (Yggdrasil / authlib-injector)**: Built-in **LittleSkin** & **MUA** presets, automatic `X-Authlib-Injector-API-Location` discovery, multi-profile selection, token validation/refresh, and automatic `authlib-injector.jar` caching. Plaintext passwords are **never** saved.
- **Offline Accounts**: Standard UUID v3 generation, local `64×64` / `64×32` PNG skin import, pixel head preview, Classic/Slim model switch, and local singleplayer resource-pack injection.

### 🧩 Content Center, AI Modpack Builder & Deduplication
- **All-in-One Content Browser**: Search, paginate, and download **Mods**, **Shaders**, **Resource Packs** (25 style & resolution categories), **Modpacks** (`.mrpack` / CurseForge `.zip`), **Worlds**, and **Schematics** (**MineMev** public API), with optional auto-translation of descriptions.
- **DeepSeek AI Modpack Studio**: Describe your desired playstyle and let DeepSeek plan and build a complete instance (MC + loader + concurrent deduplicated mods + preset configs), plus post-launch real `config/` balance tuning (using your own DeepSeek API key).
- **Two-Layer Mod Deduplication**: Pre-download checks (filename, SHA-1, project ID/slug, mutually exclusive rendering engines like `sodium ↔ embeddium`) + pre-commit JAR metadata checks (`fabric.mod.json`, `quilt.mod.json`, `neoforge.mods.toml`, `mods.toml`, `mcmod.info`). Includes local duplicate scanning & one-click disable.

### 🗂️ Instance, World, Schematic & Config Management
- **Worlds**: Import/export `.zip`, duplicate, delete, and edit `level.dat` (pure Rust `flate2`, auto `.bak` backup).
- **Schematics (Litematica)**: Scan `.litematic` / `.schem` / `.schematic` / `.nbt` with parsed metadata (title, author, dimensions, block & region count), import/rename/delete, and one-click install **Litematica / Forgematica + MaLiLib**.
- **Visual Config Editor**: Edit vanilla `options.txt` and mod `.json` / `.json5` / `.toml` / `.properties` / `.cfg` with built-in Chinese dictionaries and optional DeepSeek translation for unlisted keys.
- **Modpack Export/Import**: Export instances to standard `.mrpack` with custom name, version, author, summary, folders, and selected worlds.

### 🎨 UI & Experience
- **Bilingual UI**: Switch between `简体中文` and `English` in **Settings**.
- **Rotating Poetic Taglines**: 16 original bilingual twilight-themed taglines — different every time you launch.
- **Customizable Themes**: 6 accent palettes (including custom RGB), 4 surface styles (3 dark + 1 light), and smooth 60fps animations.

---

## 🛠️ Build from Source / 从源码构建

### Prerequisites
- [Rust](https://rustup.rs/) (stable toolchain)
- On Windows: `x86_64-pc-windows-msvc` toolchain

### Windows One-Click Build & Package
```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1
```
Outputs `dist\Vespera-Windows-x86_64-v1.0.0.zip` (containing windowless `Vespera.exe`) and cleans intermediate `target\` caches automatically.

### macOS Build
```bash
cargo test
cargo build --release
```

### GitHub Actions
This repository includes `.github/workflows/release-windows.yml`. Enable **Actions** and run **"Build Windows Release"** to build and download `Vespera-Windows-x86_64-v1.0.0.zip` in the cloud.

---

## 📁 Local Data Paths

| OS | Launcher Config & Cache | Default Minecraft Dir |
| --- | --- | --- |
| **Windows** | `%APPDATA%\vespera\` | `%APPDATA%\.minecraft` |
| **macOS** | `~/Library/Application Support/vespera/` | `~/Library/Application Support/minecraft` |

---

## ⚠️ Disclaimer / 免责声明

1. **Unofficial Notice**: Vespera is an independent third-party Minecraft launcher and is **not** affiliated with, endorsed by, or sponsored by Mojang AB, Microsoft, or any of their affiliates. Minecraft is a trademark of Mojang AB.
2. **Security**: OAuth/Yggdrasil tokens and user-provided API keys are stored **locally only**. Plaintext passwords are never saved or uploaded. Please support the official game.
3. **Third-Party Content & AI**: Mods, shaders, resource packs, modpacks, worlds, schematics, and DeepSeek AI-generated plans come from third-party communities or your own API key. Always back up important worlds before installing content or modifying configs.

---

## 📬 Feedback & Contact / 意见反馈

Found a bug or have a feature request? Reach out at:  
**`sleepworldwide.official@gmail.com`**
