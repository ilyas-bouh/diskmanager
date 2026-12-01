# DiskManager

A fast desktop disk cleaner and disk-space visualizer for Windows, built with **Tauri 2**, **Rust** and **TypeScript**.

Scan a whole drive in seconds, see where the space went as a treemap and a sortable table, then reclaim space from temp files, caches, logs and build output with a dry-run preview and per-file error reporting.

---

## Contents

- [Features](#features)
- [Screenshots](#screenshots)
- [Tech stack](#tech-stack)
- [Architecture](#architecture)
- [Getting started](#getting-started)
- [Running as administrator](#running-as-administrator)
- [Safety model](#safety-model)
- [Project layout](#project-layout)
- [Testing](#testing)
- [Developer guide](#developer-guide)

## Features

### Disk tree visualizer
- Scans a full drive or any folder with a parallel walker; live progress (files, folders, bytes, current path) streams to the UI.
- Squarified **treemap** plus a **sortable table** with proportional bars, file and folder counts.
- Drill into folders by clicking a tile or row; breadcrumbs, *Up* button, `Backspace` / `Alt+↑` to go back up.
- **Search** within the current folder (case-insensitive, largest matches first) and jump straight to any hit.
- **File-type breakdown** for the current folder, and a **Scan issues** tab listing anything that couldn't be read.
- Reveal any item in Explorer or copy its path.
- Symlinks and junctions are listed but never followed, so a scan never loops and never counts data twice.

### Cleaner
- Built-in rules for user/system temp, Internet and shader caches, thumbnail cache, Chrome/Edge/Brave/Firefox caches, crash dumps and error reports, Windows Update and Delivery Optimization caches, setup/servicing logs, package-manager caches and the Recycle Bin.
- Optional **project build artifacts** (`node_modules`, Rust `target`, `__pycache__`, `.next`, …) inside folders you choose, recognised only when the matching project file sits next to them.
- Each rule is tagged **Safe**, **Moderate** or **Expert** and shows recoverable size, item count, the largest locations and any unreadable paths.
- **Preview (dry run)** re-validates every file without deleting anything.
- Clean reports what was freed and, for each file that survived, why: *in use*, *access denied*, *already gone* or *blocked by safety rules*.

### General
- Dark and light themes (follows the OS on first launch, then remembers your choice).
- Detects whether it is elevated and can restart itself through UAC.

## Screenshots

> Captures go in [`docs/screenshots/`](docs/screenshots/). Replace the placeholders below after taking them (1600×1000 recommended).

| Dark | Light |
| --- | --- |
| ![Disk tree, dark theme](docs/screenshots/tree-dark.png) | ![Disk tree, light theme](docs/screenshots/tree-light.png) |
| ![Cleaner, dark theme](docs/screenshots/cleaner-dark.png) | ![Cleaner, light theme](docs/screenshots/cleaner-light.png) |

The themes are based on the two reference designs in [`assets/theme-inspiration/`](assets/theme-inspiration/):
[`dark-reference.png`](assets/theme-inspiration/dark-reference.png) and [`light-reference.png`](assets/theme-inspiration/light-reference.png).

## Tech stack

| Layer | Choice | Why |
| --- | --- | --- |
| Shell | Tauri 2 | Native window with the system WebView2: small binary, low memory, Rust backend. |
| Backend | Rust (stable, 2021 edition) | Fast, safe filesystem work; easy parallelism. |
| Traversal | `jwalk` + `rayon` | Parallel directory reads with depth-first ordered output. |
| Win32 | `windows-sys` | Elevation check, UAC relaunch, drive info, Recycle Bin. |
| Errors | `thiserror` | Typed errors serialized as `{ kind, message }`. |
| Frontend | TypeScript (strict), Vite, plain DOM | No framework: tiny bundle, direct control over a few hundred treemap tiles. |
| Plugins | `tauri-plugin-dialog`, `tauri-plugin-opener` | Folder picker; "show in Explorer". |

## Architecture

```
┌──────────────── WebView (TypeScript) ────────────────┐
│  main.ts ─ VisualizerView ─ Treemap                   │
│          └ CleanerView    ─ confirmDialog / toast     │
│  api.ts  (typed invoke + event wrappers)              │
└───────────────▲──────────────────────┬────────────────┘
        events  │ tree:progress …      │ invoke("start_tree_scan", …)
                │                      ▼
┌──────────────── Rust (src-tauri) ─────────────────────┐
│ commands.rs → scan::spawn ─ tree::build_tree (jwalk)  │
│             → clean::spawn_scan ─ discover            │
│             → clean::run ─ delete (rayon) + safety    │
│             → platform (elevation, drives, bin)       │
│ state.rs: finished trees / clean scans keyed by id    │
└───────────────────────────────────────────────────────┘
```

- Long work runs on dedicated threads and reports through **throttled events** (about 8 per second), so the UI never blocks and the IPC channel is never flooded.
- A finished scan stays in Rust memory. The UI **pulls one folder level at a time** (`tree_list`) instead of receiving a multi-million-node payload.
- The cleaner deletes **exactly the files the user previewed**, re-checking each one against the safety guard at delete time.

The full walkthrough, with UML component, class and sequence diagrams, is in [`docs/dev-notes.html`](docs/dev-notes.html).

## Getting started

### Prerequisites (Windows)

1. **Rust** (stable) via [rustup](https://rustup.rs), using the default `x86_64-pc-windows-msvc` toolchain.
2. **Visual Studio 2022 Build Tools**, with the *Desktop development with C++* workload (MSVC + Windows SDK). Rust's MSVC target needs Microsoft's linker and SDK libraries.
3. **Node.js** 20 or newer.
4. **WebView2 runtime**, which ships with Windows 10 21H2+ and Windows 11.

### Run in development

```powershell
npm install
npm run tauri dev
```

### Build an installer

```powershell
npm run tauri build
```

The NSIS and MSI installers are written to `src-tauri/target/release/bundle/`.

### Useful scripts

| Command | What it does |
| --- | --- |
| `npm run typecheck` | Strict TypeScript check of the frontend. |
| `npm run build` | Type-check and bundle the frontend into `dist/`. |
| `cargo check` / `cargo test` (in `src-tauri/`) | Check and test the backend. |
| `cargo clippy --all-targets` | Lints. |

## Running as administrator

Some cleaner rules (Windows Temp, Windows Update cache, system crash dumps, servicing logs, …) and some folders in the tree view need administrator rights. There are three ways to get them:

1. **Restart from the app.** In a release build, click **Elevate** in the sidebar or **Restart as administrator** in the Cleaner. Windows shows a UAC prompt and the app reopens elevated.
2. **Always elevated build.** Build with the manifest set to `requireAdministrator`:
   ```powershell
   $env:DISKMANAGER_REQUIRE_ADMIN = "1"; npm run tauri build
   ```
   This is off by default: a `requireAdministrator` exe can't be started by a non-elevated `tauri dev` (Windows error 740).
3. **During development**, start your terminal with *Run as administrator* and run `npm run tauri dev` there. The in-app relaunch is disabled in dev builds, because relaunching would kill the dev server the window depends on.

## Safety model

- **Allow-list, not block-list.** The cleaner only looks where a rule points, plus artifact folders under directories you add yourself.
- **Hard guard on every file**, enforced at delete time:
  - The file must lie strictly inside the folder it was discovered in, with no `..` components.
  - Nothing inside Program Files, System32 / SysWOW64 / WinSxS, `.ssh` or `.gnupg`. Inside `C:\Windows`, only explicitly allowed folders (Temp, SoftwareDistribution\Download, Logs, Minidump, …).
  - Drive roots, the user profile, Documents/Desktop/Downloads/… and their ancestors can never be a deletion root.
  - No parent folder may be a symlink or junction. This is re-checked right before deleting, so a folder swapped for a junction after the scan can't redirect deletes.
- **Recent files are skipped** for temp and log rules (24 h to 7 days), so installers and running apps keep their working files.
- **Expert rules** (project artifacts) are never pre-selected, need a separate acknowledgement checkbox, and are rejected by the backend without an explicit `allowExpert` flag.
- Deletion is **permanent** and does not use the Recycle Bin. That's the point of a cleaner, and the confirmation dialog says so.
- Files in use are skipped and reported, never forced.

## Project layout

```
.
├─ index.html                 App shell
├─ src/                       Frontend (TypeScript)
│  ├─ main.ts                 Boot, navigation, theme toggle, session badge
│  ├─ api.ts                  Typed command/event wrappers
│  ├─ types.ts                Mirrors of the Rust payloads
│  ├─ views/visualizer.ts     Disk tree view
│  ├─ views/cleaner.ts        Cleaner view
│  ├─ components/             Treemap, dialog, toast
│  └─ styles/                 theme.css (tokens), app.css (components)
├─ src-tauri/                 Backend (Rust)
│  ├─ src/scan/               Tree builder + queries
│  ├─ src/clean/              Rules, discovery, safety guard, deletion
│  ├─ src/platform.rs         Win32: elevation, drives, Recycle Bin
│  ├─ src/commands.rs         Tauri command surface
│  ├─ windows/app.manifest.in Application manifest template
│  └─ build.rs                Manifest embedding + admin build switch
├─ assets/theme-inspiration/  Reference images for the two themes
└─ docs/dev-notes.html        Developer guide
```

## Testing

```powershell
cd src-tauri
cargo test
```

Unit tests cover tree aggregation and ordering, search and subtree filtering, listing overflow, extension stats, glob and env expansion, artifact detection with marker files, the safety guard (prefix boundaries, `\\?\` paths, Windows directory allow-list, junction detection), dry-run versus real deletion, empty-folder pruning, and rejection of files outside their root.

## Developer guide

Open [`docs/dev-notes.html`](docs/dev-notes.html) in a browser. It covers the module map, every command and event, data structures, scan, clean and elevation flows as sequence diagrams, platform workarounds, performance notes and maintenance recipes (adding a rule, adding a command, changing themes).

## License

MIT
