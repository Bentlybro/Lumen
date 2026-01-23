# Lumen

A fast, keyboard-first application launcher for Windows, inspired by Spotlight and Alfred.

![Lumen Search](https://img.shields.io/badge/Windows-0078D6?style=flat&logo=windows&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-000000?style=flat&logo=rust&logoColor=white)
![License](https://img.shields.io/badge/License-MIT-green.svg)

## Features

- **Instant Search** - Press `Ctrl+Space` to search apps and files instantly
- **Fuzzy Matching** - Find what you need even with typos
- **Match Highlighting** - See which characters matched your query
- **Content Search** - Search inside files with `%` prefix (e.g., `%TODO`)
- **Quick Calculator** - Type math expressions like `2+2`, `sqrt(144)`, `sin(pi/2)`
- **Smart Ranking** - Frequently used items appear higher
- **Window Focus** - Focuses existing windows instead of launching duplicates
- **System Tray** - Runs quietly in the background with status updates
- **Start with Windows** - Optional auto-start on boot

## Keyboard Shortcuts

| Shortcut | Action |
|----------|--------|
| `Ctrl+Space` | Open/close Lumen |
| `↑` `↓` | Navigate results |
| `Enter` | Open selected item |
| `Ctrl+Enter` | Open containing folder |
| `Ctrl+C` | Copy path to clipboard |
| `Esc` | Close window |
| `Tab` / `Shift+Tab` | Navigate results |

## Installation

### From Release

1. Download the latest release from [Releases](https://github.com/Bentlybro/lumen/releases)
2. Extract to a folder (e.g., `C:\Program Files\Lumen`)
3. Run `lumen-ui.exe`
4. (Optional) Right-click tray icon → Enable "Start with Windows"

### Building from Source

Requires [Rust](https://rustup.rs/) 1.70+

```bash
git clone https://github.com/Bentlybro/lumen.git
cd lumen
cargo build --release
```

Binaries will be in `target/release/`:
- `lumen-ui.exe` - Main application (run this)
- `lumen-service.exe` - Background indexer (auto-started by UI)

## Usage

### Basic Search
Just start typing to search for applications and files.

### Content Search
Prefix your query with `%` to search inside file contents:
```
%function handleClick
%TODO
%import React
```

### Calculator
Type math expressions to see instant results:
```
2+2           → = 4
sqrt(144)     → = 12
sin(pi/2)     → = 1
2^10          → = 1024
(5+3)*2       → = 16
```

Supported functions: `sqrt`, `sin`, `cos`, `tan`, `log`, `ln`, `abs`, `pi`, `e`

## Architecture

Lumen consists of two processes:

```
┌─────────────────────┐      ┌─────────────────────┐
│   lumen-service     │      │     lumen-ui        │
│                     │      │                     │
│  - System tray      │      │  - Global hotkey    │
│  - Background       │      │  - Search window    │
│    indexer          │      │  - Fuzzy matching   │
│  - SQLite writes    │      │  - SQLite reads     │
└─────────────────────┘      └─────────────────────┘
           │                           │
           └───────────┬───────────────┘
                       ▼
              ┌─────────────────┐
              │  SQLite DB      │
              │  (shared file)  │
              └─────────────────┘
```

## What Gets Indexed

**Applications:**
- Start Menu shortcuts
- Program Files executables
- User-installed apps (Discord, Spotify, etc.)

**Files (All Drives):**
- All connected drives (C:, D:, E:, etc.)
- Documents, Downloads, Desktop
- Pictures, Videos, Music
- Project directories and personal folders

**Excluded:**
- Windows system folders
- Program Files (apps indexed separately)
- System files (.dll, .sys, .msi, etc.)
- Hidden files and folders (starting with . or $)
- Dev folders: node_modules, .git, target, build, etc.

## Configuration

Currently, Lumen uses sensible defaults. Configuration options:

- **Start with Windows** - Toggle via tray menu
- **Reindex** - Right-click tray → "Reindex Now"
- **Quit** - Right-click tray → "Quit Lumen"

Data is stored in: `%APPDATA%\lumen\Lumen\`

## Tech Stack

- **UI**: [egui](https://github.com/emilk/egui) + [eframe](https://github.com/emilk/egui/tree/master/crates/eframe)
- **Search**: [nucleo](https://github.com/helix-editor/nucleo) (same fuzzy matcher as Helix editor)
- **Database**: SQLite via [rusqlite](https://github.com/rusqlite/rusqlite)
- **Hotkeys**: [global-hotkey](https://github.com/tauri-apps/global-hotkey)
- **Tray**: [tray-icon](https://github.com/tauri-apps/tray-icon)
- **Calculator**: [meval](https://github.com/rekka/meval-rs)

## License

MIT License - see [LICENSE](LICENSE) for details.

## Contributing

Contributions welcome! Please open an issue first to discuss what you'd like to change.

---

Built with Rust and caffeine.
