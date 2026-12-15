# Spotiflow

A lightweight, keyboard-first native Windows Spotify desktop client built with **Rust + GPUI (`0.2.2`)** (DirectX 11 + DirectWrite) and **`librespot` (`0.8.0`)**. Designed as a fast TUI-hybrid GUI with a ~85–115 MB RAM footprint, Vim navigation, a Command Palette (`:`), a local recommendation engine, and a real-time fullscreen PCM/FFT audio visualizer.

---

## Features

- **Native Audio Engine (`librespot 0.8.0`):** 320 kbps playback over WASAPI and full Spotify Connect (Spirc) support with automatic reconnection after idle/pause disconnects while preserving playback position and volume.
- **Spotify Connect Devices (`d` / `:devices`):** Inspect active devices and transfer playback directly from the keyboard or the top bar.
- **Keyboard-First UI & EN/UK Layouts:** Vim-style navigation (`h/j/k/l`), Command Palette (`:`), and an in-app Manual (`?` / `:man`). Shortcuts and colon commands work seamlessly on both English and Ukrainian keyboard layouts (e.g., `м`, `в`, `і`, `к`, `:рщьу`).
- **3 Built-In Color Themes (`t` / `T` / `:theme`):** `Gruvbox Material Dark`, `Gruvbox Material Light`, and `Red Bull Suzuka`.
- **Home v2 & Local Recommendation Engine:**
  - Personalized radio mixes via `librespot` `spclient`, **Local Discover Weekly** (`:discover`), **Daily Mix** (`:daily`), and BPM/energy-matched **Mood mixes** (`:mood focus|energy|chill|night|match`).
  - **Smart Queue / Autoplay** (`a` / `:autoplay`), **Instant Flow** (`F` / `:flow`), **Seed Radio** (`g` / `:seed`), and similar track queuing (`R` / `:similar`).
  - Local SQLite **Taste Profile** (`:taste`) powered by listening history, track dislikes (`x` / `:dislike`), and muted artists (`:mute-artist`).
- **Unified Search (Search v2):** Single search input in the TopBar (`/` or `Ctrl+K`) with filter chips (`All`, `-s`, `-a`, `-p`, `-b`).
- **Fullscreen Audio Visualizer (`v` / `:viz`):**
  - **9 GPU Modes:** `1 Spectrum`, `2 Waveform`, `3 Radial`, `4 Flow` (5 morphing parametric shapes), `5 Plasma` (5 wave interference formulas), `6 Black Hole` (relativistic accretion disk), `7 Fractal` (8-fold kaleidoscope with inverted concave fisheye), `8 Fluid` (Navier-Stokes simulation with 5 emitter physics), `9 Reaction` (Gray-Scott reaction-diffusion with 5 Turing regimes).
  - **Song-Adaptive DNA:** Each track deterministically selects mathematical formulas for `Plasma`, `Fluid`, and `Reaction`.
  - **Speaker-Synced PCM Tap:** Configurable ring-buffer delay (default `480 ms`, tunable via `{` / `}` or `:viz sync <ms>`) compensating for `RodioSink` buffering.
  - **`Normal` / `Extra` Quality Presets** (`q` / `:viz extra`) and automatic HUD hiding after 2.2s of cursor inactivity.

---

## Architecture

```text
┌────────────────────────────────────────────────────────────────────┐
│                    GPUI UI Thread (DirectX 11)                     │
│  TopBar • Sidebar • Home v2 / Search v2 / Virtualized Lists        │
│  Overlays (Manual, Devices, Themes, Command Palette) • Visualizer  │
└──────────────────────▲──────────────────────────┬──────────────────┘
                       │ async_channel            │ tokio::mpsc
                       │ (CoreEvent)              │ (UiCommand)
┌──────────────────────┴──────────────────────────▼──────────────────┐
│                  Tokio Background Runtime Thread                   │
│  • librespot 0.8 (WASAPI + Spotify Connect / Spirc + PCM Tap)      │
│  • Spotify Web API client (reqwest + OAuth 2.0 PKCE)               │
│  • Local Recommendation Engine (Taste Profile, Moods, Smart Queue) │
│  • SQLite cache (rusqlite bundled) + Bounded LRU cover art cache   │
└────────────────────────────────────────────────────────────────────┘
```

### Why Resource Usage Stays Low
- **No Chromium / Electron / WebView** — the UI renders directly on the GPU via DirectX 11 and DirectWrite.
- **Event-driven UI updates** — in normal mode, GPUI redraws only on audio engine events or user input (~0% idle CPU).
- **Virtualized track lists (`uniform_list`)** — playlists with thousands of tracks render only visible rows, while cover art is cached in `BoundedLruImageCache` (128 decoded textures).
- **Fast-path visualizer rendering** — when the visualizer is open, hidden UI chrome is skipped completely, only the active simulation steps, and geometry is drawn via instanced GPU quads and batched `PathBuilder` passes.
- **Local SQLite cache** — library data, playlists, play history, and taste stats load instantly without redundant API calls.

---

## Requirements (Windows)

- **Windows 10 / 11** (DirectX 11+)
- **Spotify Premium** (required for native `librespot` audio streaming and Spotify Developer App access)
- **Rust toolchain** (`rustup` / `cargo`)
- **Visual Studio C++ Build Tools + Windows SDK** (`fxc.exe` for compiling GPUI HLSL shaders; `run.ps1` auto-detects it)

---

## Setup

1. Copy `.env.example` to `.env` (optional for pure Spotify Connect mode, required for Library, Playlists, and Search):
   ```powershell
   Copy-Item .env.example .env
   ```
2. Create an app in the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard), add `http://127.0.0.1:8889/callback` as a Redirect URI, and set `SPOTIFY_CLIENT_ID` in `.env`.
   *(Spotiflow uses OAuth 2.0 PKCE — `CLIENT_SECRET` is not required. `SPOTIPY_CLIENT_ID` and an optional `SPOTIFLOW_DEVICE_NAME` are also supported.)*

---

## Build, Run & Test

```powershell
# Build and run (dev profile with optimized dependencies)
.\run.ps1

# Optimized release build (lowest RAM and CPU)
.\run.ps1 -Release

# Build only without launching
.\run.ps1 -BuildOnly

# Run unit tests
cargo test
```

> **Note:** Close any running `spotiflow.exe` instance before rebuilding; otherwise Windows locks the binary (`Access is denied`).

---

## Keybindings

The full interactive reference is always available inside the app via `?` or `:man`.

### Playback & Audio
| Key | Action |
|---|---|
| `Space` | Play / Pause (`:play`) |
| `n` / `>` · `p` / `<` | Next / Previous track (`:next` / `:prev`) |
| `h` / `l` · `←` / `→` | Seek ±10s (`Shift+←/→` in Visualizer, `:seek`) |
| `+` / `-` | Volume ±5% (`:v <0-100|+10>`) |
| `m` | Mute / Unmute audio (`:mute` / `:unmute`) |
| `f` · `x` | Like (`:like`) / Dislike track (`:dislike`) |
| `a` | Toggle endless Smart Queue (`:autoplay`) |
| `s` · `r` | Toggle Shuffle / Cycle Repeat |
| `d` | Spotify Connect Devices (`j/k` + `Enter`, `:devices`) |
| `F` · `g` | Instant Flow (`:flow`) / Seed Radio (`:seed`) |
| `Ctrl+P` | Start / Stop built-in `librespot` engine (`:player`) |

### Navigation & Library
| Key | Action |
|---|---|
| `1` `2` `3` `4` `5` | Home · Liked · Playlists · Queue · Recent |
| `,` (or `б`) | Open Settings (`:settings`) |
| `j` / `k` · `↑` / `↓` | Move cursor in lists and menus |
| `h` / `l` · `Tab` | Move across Home grid / Cycle Home filters |
| `Enter` / `Shift+Enter` | Open mix/playlist or play track / Play selected Home mix immediately |
| `/` or `Ctrl+K` | Focus TopBar search (`Ctrl+L` to clear) |
| `R` · `Ctrl+R` | Queue similar tracks (`:similar`) / Sync library (`:sync`) |
| `t` / `T` · `b` | Theme menu / Cycle theme / Spotiflow brand menu (`Recent`, `Top Tracks`) |

### Visualizer & Overlays
| Key | Action |
|---|---|
| `v` | Toggle fullscreen Audio Visualizer (`:viz`) |
| `1` – `9` | Switch visualizer mode (inside Viz) |
| `[` / `]` · `←` / `→` | Previous / Next visualizer mode |
| `q` · `{` / `}` | Toggle `Normal`/`Extra` quality · Adjust sync delay ±20 ms |
| `F11` | Toggle native fullscreen (`:fs`) |
| `:` | Open Vim-style Command Palette |
| `?` · `Esc` | Toggle Manual (`:man`) / Close active overlay |
| `Ctrl+Q` | Quit Spotiflow (`:quit`) |

### Command Palette (`:`)
| Command | Description |
|---|---|
| `:man` | Open Keybindings & Command Manual |
| `:discover` · `:daily` | Open Local Discover Weekly / Daily Mix 01 |
| `:mood <preset>` | Play BPM & energy matched Mood mix (`focus`, `energy`, `chill`, `night`, `match`) |
| `:autoplay [on\|off\|now]` | Toggle Smart Queue or fill queue immediately |
| `:dislike` · `:mute-artist` · `:taste` | Hide track/artist from recommendations or show local Taste Profile |
| `:devices [name]` | Open Connect picker or transfer playback directly |
| `:viz [1-9\|extra\|normal]` | Launch visualizer, switch mode, or set quality |
| `:viz sync <ms\|+20>` | Adjust speaker-sync delay (default `480`) |
| `:theme <name\|next>` | Switch color scheme (`gruvbox-dark`, `gruvbox-light`, `redbull-suzuka`) |
| `:pl <query\|refresh>` | Jump to playlist or refresh list |
| `:home [all\|foryou\|moods\|top\|artists\|refresh]` | Jump to Home, filter mixes, or refresh seeds |
| `:seek <+10\|-10\|1:30>` · `:v <0-100\|+10>` | Seek playback or set volume |
| `:flow` · `:seed` · `:similar <n>` | Instant Flow, Seed Radio, or queue similar tracks |
| `:auth` · `:sync` · `:fs` · `:quit` | Re-authenticate, sync playlists, fullscreen, quit |
