<div align="center">

<img src="src-tauri/icons/128x128.png" width="96" alt="DiskManager icon">

# DiskManager

**See where your disk space went, clean it up safely, and free RAM.**

A small, fast Windows desktop app built with Tauri 2, Rust and TypeScript.

<img src="docs/screenshots/tree-dark.png" alt="Disk tree view in the dark theme" width="900">

</div>

---

## User manual

1. [Install](#1-install)
2. [A tour of the window](#2-a-tour-of-the-window)
3. [Disk tree: find what takes up space](#3-disk-tree-find-what-takes-up-space)
4. [Cleaner: reclaim disk space](#4-cleaner-reclaim-disk-space)
5. [Memory: free up RAM](#5-memory-free-up-ram)
6. [Running as administrator](#6-running-as-administrator)
7. [What DiskManager will never do](#7-what-diskmanager-will-never-do)
8. [Troubleshooting](#8-troubleshooting)

[For developers](#for-developers)

---

## 1. Install

DiskManager runs on **Windows 10 (21H2 or newer) and Windows 11**.

**Download:** get the installer from the [Releases page](https://github.com/ilyas-bouh/diskmanager/releases). See the [code signing policy](#code-signing-policy).

**Uninstall:** open Windows **Settings** → **Apps**, pick **DiskManager**, then **Uninstall**.

To build it from source instead:

```powershell
git clone https://github.com/ilyas-bouh/diskmanager.git
cd diskmanager
npm install
npm run tauri build
```

The installers (`.exe` and `.msi`) appear in `src-tauri/target/release/bundle/`. Run either one, then start **DiskManager** from the Start menu. You need the [build prerequisites](#prerequisites) first.

## 2. A tour of the window

| Where | What it is |
| --- | --- |
| **Disk tree** (bottom bar) | Shows what is using space on a drive or in a folder. |
| **Cleaner** (bottom bar) | Removes temporary files, caches and leftovers. |
| **Memory** (bottom bar) | Shows RAM use and frees memory. |
| Round dark button (middle of the bottom bar) | Runs the main action of the open page: scan, scan for junk, or clear RAM. |
| Sun / moon button (bottom bar) | Switches between the dark and light themes. Your choice is remembered. |
| Name and shield (top corners) | The top left says whether you are a standard user or an administrator. The shield button restarts as administrator. |

Both themes show the same things:

<img src="docs/screenshots/tree-light.png" alt="Disk tree view in the light theme" width="900">

## 3. Disk tree: find what takes up space

### Scan

Pick a drive card, or type a folder path and press **Scan**. **Browse** opens a folder picker. Progress is shown live, and **Stop** ends the scan and keeps what was found so far.

### Explore

- The **size map** draws each item as a tile: the bigger the tile, the more space it takes.
- **Click a folder** tile or table row to open it.
- Go back with the **breadcrumbs**, the **Up** button, `Backspace` or `Alt` + `↑`.
- **Search** looks inside the current folder and lists the largest matches first.
- Each row has buttons to **show the item in Explorer** or **copy its path**.

### See which file types are heavy

Open the **File types** tab for a breakdown of the current folder by extension.

<img src="docs/screenshots/tree-types.png" alt="File type breakdown" width="900">

Folders that could not be read are listed under **Scan issues**. Shortcuts that point to other folders (symlinks and junctions) are listed but not followed, so nothing is counted twice.

## 4. Cleaner: reclaim disk space

<img src="docs/screenshots/cleaner-dark.png" alt="Cleaner view after a scan" width="900">

1. Press **Scan for junk**. Nothing is deleted by scanning.
2. Tick the rules you want. **Details** shows the largest files each rule found.
3. Press **Preview (dry run)** to check the files again without deleting them.
4. Press **Clean selected** and confirm.

> [!WARNING]
> Cleaning deletes files **permanently**. They do not go to the Recycle Bin.

### Risk levels

| Level | Meaning | Ticked for you? |
| --- | --- | --- |
| **Safe** | Windows or the app recreates it automatically. | Yes |
| **Moderate** | It has to be downloaded or rebuilt again. | No |
| **Expert** | Your project folders. Needs an extra confirmation. | No |

### What it can clean

| Area | Items |
| --- | --- |
| Temporary files | Your temp folder and the Windows temp folder |
| Caches | Internet, GPU shader, thumbnail and package manager caches |
| Browsers | Chrome, Edge, Brave and Firefox caches |
| Crashes and logs | App and system crash dumps, error reports, setup and servicing logs |
| Updates | Windows Update downloads and Delivery Optimization |
| Recycle Bin | Empties it |
| Project build output | `node_modules`, Rust `target`, `__pycache__`, `.next` and similar |

To clean **project build output**, first press **Add folder** and choose where your code lives. A folder is only picked up when its project file sits next to it.

After cleaning, a report shows what was freed and why anything was left behind: *in use*, *access denied*, *already gone* or *blocked by safety rules*.

## 5. Memory: free up RAM

<img src="docs/screenshots/memory-dark.png" alt="Memory view with live RAM usage" width="900">

The four tiles and the load bar update every two seconds. Tick what to clear, then press **Clear RAM**.

| Option | What happens | Needs administrator |
| --- | --- | --- |
| **Program working sets** | Running programs give back memory they are not actively using. | No |
| **System file cache** | Windows releases memory used to cache files. | Yes |
| **Modified page list** | Changed pages are written to disk so their memory can be reused. | Yes |
| **Standby list** | Cached copies of recently used data are dropped. | Yes |

The result shows available memory before and after.

<img src="docs/screenshots/memory-light.png" alt="Memory clearing result in the light theme" width="900">

> [!NOTE]
> No files are deleted and no programs are closed. The gain is **temporary**: Windows fills memory again as you work, and programs may feel slightly slower for a moment while they reload what they need.

## 6. Running as administrator

Without administrator rights, some cleaner rules, some folders and most memory options are limited. To get them:

- **In the app:** press the shield button (top right), or **Restart as administrator**, and accept the Windows prompt.
- **Always:** build an installer that starts elevated.
  ```powershell
  $env:DISKMANAGER_REQUIRE_ADMIN = "1"; npm run tauri build
  ```

## 7. What DiskManager will never do

- Delete anything outside the locations its rules point to, or the project folders you added.
- Delete from Program Files, System32, SysWOW64, WinSxS, `.ssh` or `.gnupg`.
- Delete a drive root, your user profile, Documents, Desktop or Downloads as a whole.
- Follow a symlink or junction while deleting.
- Force a file that is in use. It is skipped and reported.

Temporary files and logs that were changed recently are also skipped, so installers and running programs keep their working files.

## 8. Troubleshooting

| You see | What to do |
| --- | --- |
| "Access denied" or **Scan issues** | Restart as administrator. |
| Files "in use" after cleaning | Close the program that holds them, or restart the PC, then clean again. |
| Memory options greyed out | Restart as administrator. |
| Little memory gained | Expected when most RAM is already available. |
| The shield button is disabled | You are on a development build. Start the terminal as administrator instead. |

---

## For developers

### Tech stack

| Layer | Choice |
| --- | --- |
| Shell | Tauri 2, using the system WebView2 |
| Backend | Rust, with `jwalk` and `rayon` for parallel scanning |
| Windows APIs | `windows-sys` |
| Frontend | Strict TypeScript and Vite, no framework |

### Architecture

```
┌──────────────── WebView (TypeScript) ─────────────────┐
│  main.ts ─ VisualizerView ─ Treemap                    │
│          ├ CleanerView    ─ confirmDialog / toast      │
│          └ MemoryView                                  │
│  api.ts  (typed invoke + event wrappers)               │
└───────────────▲──────────────────────┬─────────────────┘
        events  │                      │ invoke
                │                      ▼
┌──────────────── Rust (src-tauri) ──────────────────────┐
│ commands.rs → scan    (tree builder and queries)        │
│             → clean   (discover, safety guard, delete)  │
│             → memory  (status and clearing)             │
│             → platform (elevation, drives, Recycle Bin) │
└─────────────────────────────────────────────────────────┘
```

The full walkthrough, with UML diagrams, is in [`docs/dev-notes.html`](docs/dev-notes.html). Download it and open it in a browser.

### Prerequisites

1. **Rust** (stable, MSVC toolchain) via [rustup](https://rustup.rs).
2. **Visual Studio 2022 Build Tools** with *Desktop development with C++*.
3. **Node.js** 20 or newer.
4. **WebView2 runtime**, which ships with current Windows.

### Commands

| Command | What it does |
| --- | --- |
| `npm run tauri dev` | Run with hot reload |
| `npm run tauri build` | Build the app and installers |
| `npm run typecheck` | Check the TypeScript |
| `cargo test` (in `src-tauri/`) | Run the backend tests |
| `cargo clippy --all-targets` (in `src-tauri/`) | Lint |

`cargo test trims_all -- --ignored` also runs a real working-set trim of the whole machine.

### Project layout

```
.
├─ index.html                 App shell
├─ src/                       Frontend (TypeScript)
│  ├─ views/                  Disk tree, Cleaner and Memory views
│  ├─ components/             Treemap, dialog, toast
│  └─ styles/                 Theme tokens and component styles
├─ src-tauri/                 Backend (Rust)
│  ├─ src/scan/               Tree builder and queries
│  ├─ src/clean/              Rules, discovery, safety guard, deletion
│  ├─ src/memory.rs           RAM status and clearing
│  └─ src/platform.rs         Elevation, drives, Recycle Bin
└─ docs/                      Developer guide and screenshots
```

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

*Status: current installers are not signed yet.*

| Role | Members |
| --- | --- |
| Committers and reviewers | [ilyas-bouh](https://github.com/ilyas-bouh) |
| Approvers | [ilyas-bouh](https://github.com/ilyas-bouh) |

**Privacy:** This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

## License

[MIT](LICENSE)
