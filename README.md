# Spotiflow

A lightweight, keyboard-first native Spotify desktop client (Windows & Linux) built with **Rust + GPUI (`0.2.2`)** (DirectX 11 + DirectWrite on Windows) and **`librespot` (`0.8.0`)**. Designed as a fast TUI-hybrid GUI with a ~85–115 MB RAM footprint, Vim navigation, a Command Palette (`:`), a local recommendation engine, synced lyrics, waveform view, and a real-time fullscreen PCM/FFT audio visualizer.

## Screenshots

| Home | Synced Lyrics (`L`) |
| :---: | :---: |
| ![Home](assets/screenshots/home.png) | ![Synced Lyrics](assets/screenshots/lyrics.png) |

| Waveform View (`W`) | Command Palette (`:`) |
| :---: | :---: |
| ![Waveform View](assets/screenshots/waveform.png) | ![Command Palette](assets/screenshots/command-palette.png) |

| Visualizer — Black Hole (`6`) | Visualizer — Plasma (`5`) |
| :---: | :---: |
| ![Visualizer Black Hole](assets/screenshots/visualizer-black-hole.png) | ![Visualizer Plasma](assets/screenshots/visualizer-plasma.png) |

<details>
<summary>More visualizer modes (1, 2, 3, 4, 7, 8, 9)</summary>

| Spectrum (`1`) | Waveform (`2`) |
| :---: | :---: |
| ![Visualizer Spectrum](assets/screenshots/visualizer-spectrum.png) | ![Visualizer Waveform](assets/screenshots/visualizer-waveform.png) |

| Radial (`3`) | Flow (`4`) |
| :---: | :---: |
| ![Visualizer Radial](assets/screenshots/visualizer-radial.png) | ![Visualizer Flow](assets/screenshots/visualizer-flow.png) |

| Fractal (`7`) | Fluid (`8`) |
| :---: | :---: |
| ![Visualizer Fractal](assets/screenshots/visualizer-fractal.png) | ![Visualizer Fluid](assets/screenshots/visualizer-fluid.png) |

| Reaction (`9`) | |
| :---: | :---: |
| ![Visualizer Reaction](assets/screenshots/visualizer-reaction.png) | |

</details>

---

## Features

- **Native Audio Engine (`librespot 0.8.0`):** 320 kbps playback over WASAPI and full Spotify Connect (Spirc) support with automatic reconnection after idle/pause disconnects while preserving playback position and volume.
- **Spotify Connect Devices (`d` / `:devices`):** Inspect active devices and transfer playback directly from the keyboard or the top bar.
- **Keyboard-First UI & EN/UK Layouts:** Vim-style navigation (`h/j/k/l`), Command Palette (`:`), and an in-app Manual (`?` / `:man`). Shortcuts and colon commands work seamlessly on both English and Ukrainian keyboard layouts (e.g., `м`, `в`, `і`, `к`, `:рщьу`).
- **3 Built-In Color Themes (`t` / `T` / `:theme`):** `Gruvbox Material Dark`, `Gruvbox Material Light`, and `Red Bull Suzuka`.
- **Synced Lyrics (`L` / `:lyrics`):** Live LRC lyrics fetched from `lrclib.net` (no Spotify Dev Mode limits) with SQLite caching, active line highlighting, auto-scroll, click-to-seek, timing offset (`[` / `]`, ±250 ms), and plain-text / instrumental fallbacks.
- **Waveform View (`W` / `:wave`):** Dedicated 240-bin volume-compensated PCM waveform view (`SoftMixer::attenuation_factor()`) cached in SQLite (`track_waveforms`), with hover timestamp and relative dB readout, drag-to-scrub, scroll ±5s, and toggleable recording (`:waveform on|off|toggle`).
- **OS Keyring Credential Storage:** Spotify Web API OAuth tokens and `librespot` credentials are stored securely in the OS keyring (`Windows Credential Manager`, Linux `Secret Service`, macOS `Keychain`) via `keyring 3.6`, with one-time migration from legacy plaintext files, automatic disk fallback when unavailable, and full cleanup on `:logout`.
- **Playlist Editing & Track Context Menu:** Create playlists (`Sidebar +` / `:pl new <name>`), add tracks via the `Add to playlist` picker (`P` / `:pl-add`), remove tracks (`Del`) or delete owned playlists (`Delete` button in header / `:pl delete`), and right-click (or click `⋯`) any track for quick actions (`Play next`, `Add to queue`, `Add to playlist`, `Start radio`, `Go to artist`).
- **Windows System Tray & Single-Instance Guard:** Native tray icon with playback menu (`Show`, `Play/Pause`, `Next`, `Prev`, `Quit`), `Minimize to tray` toggle in Settings, and automatic window focus on relaunch.
- **Playback Session Persistence:** Automatically saves the active track, playback position, context, and upcoming queue (up to 200 tracks centered around the active item) to SQLite (`playback_session`), restoring your last session paused on startup and clearing it on `:logout`.
- **Queue Management & Smooth Scrubbing:** Add (`Q` / `:queue-add`), remove (`Del`), clear (`:queue-clear`), and reorder upcoming tracks (`Shift+J`/`Shift+K`, `Shift+↑/↓`, or drag the `⋮⋮` handle); continuous drag-to-scrub with hover timestamp preview and mouse-wheel volume control.
- **Unified Search (Search v2):** Single search input in the TopBar (`/` or `Ctrl+K`) with filter chips (`All`, `-s`, `-a`, `-p`, `-b`), `Load more` pagination, and full cursor editing (`←/→`, `Home/End`, `Ctrl+Backspace`, `Ctrl+U/K`).
- **Home v2 & Local Recommendation Engine:**
  - Personalized radio mixes via `librespot` `spclient`, **Local Discover Weekly** (`:discover`), **Daily Mix** (`:daily`), and BPM/energy-matched **Mood mixes** (`:mood focus|energy|chill|night|match`).
  - **Smart Queue / Autoplay** (`a` / `:autoplay`), **Instant Flow** (`F` / `:flow`), **Seed Radio** (`g` / `:seed`), and similar track queuing (`R` / `:similar`).
  - Local SQLite **Taste Profile** (`:taste`) and **Taste Manager** in Settings to view and unblock individual disliked tracks (`x` / `:dislike`) or muted artists (`:mute-artist`).
- **Fullscreen Audio Visualizer (`v` / `:viz`):**
  - **9 GPU Modes:** `1 Spectrum`, `2 Waveform`, `3 Radial`, `4 Flow` (5 morphing parametric shapes), `5 Plasma` (5 wave interference formulas), `6 Black Hole` (relativistic accretion disk), `7 Fractal` (8-fold kaleidoscope with inverted concave fisheye), `8 Fluid` (Navier-Stokes simulation with 5 emitter physics), `9 Reaction` (Gray-Scott reaction-diffusion with 5 Turing regimes).
  - **Song-Adaptive DNA:** Each track deterministically selects mathematical formulas for `Plasma`, `Black Hole`, `Fractal`, `Fluid`, and `Reaction`.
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
│  • Spotify Web API client (reqwest + OAuth 2.0 PKCE + OS keyring)  │
│  • Local Recommendation Engine (Taste Profile, Moods, Smart Queue) │
│  • SQLite cache (library, session, lyrics, waveforms) + LRU covers │
└────────────────────────────────────────────────────────────────────┘
```

### Why Resource Usage Stays Low
- **No Chromium / Electron / WebView** — the UI renders directly on the GPU via DirectX 11 and DirectWrite.
- **Event-driven UI updates** — in normal mode, GPUI redraws only on audio engine events or user input (~0% idle CPU).
- **Virtualized track lists (`uniform_list`)** — playlists with thousands of tracks render only visible rows, while cover art is cached in `BoundedLruImageCache` (128 decoded textures).
- **Fast-path visualizer rendering** — when the visualizer is open, hidden UI chrome is skipped completely, only the active simulation steps, and geometry is drawn via instanced GPU quads and batched `PathBuilder` passes.
- **Local SQLite cache** — library data, playlists, play history, and taste stats load instantly without redundant API calls.

---

## Install / Download

Prebuilt archives for **Windows (`x86_64`)** and **Linux (`x86_64`)** are published on [GitHub Releases](https://github.com/serhiiwolf/spotiflow/releases) alongside `SHA256SUMS` checksums, `LICENSE`, and `THIRD_PARTY_NOTICES.txt`. See [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md) for signing and privacy details.

## Requirements (Build from Source)

**Windows:**
- **Windows 10 / 11** (DirectX 11+)
- **Spotify Premium** (required for native `librespot` audio streaming and Spotify Developer App access)
- **Rust toolchain** (`rustup` / `cargo`)
- **Visual Studio C++ Build Tools + Windows SDK** (`fxc.exe` for compiling GPUI HLSL shaders; `run.ps1` auto-detects it)

**Linux (`x86_64`):**
- `pkg-config`, `libssl-dev`, `libasound2-dev`, `libxkbcommon-dev`, `libxkbcommon-x11-dev`, `libwayland-dev`, `libxcb1-dev`, `libxcb-render0-dev`, `libxcb-shape0-dev`, `libxcb-xfixes0-dev`, `libfontconfig1-dev`, `libfreetype6-dev`, `libvulkan-dev`, `libdbus-1-dev` (see `.github/workflows/release-linux.yml` for the exact CI package list).

---

## Setup

1. Copy `.env.example` to `.env` (optional for pure Spotify Connect mode, required for Library, Playlists, and Search):
   ```powershell
   Copy-Item .env.example .env
   ```
2. Create an app in the [Spotify Developer Dashboard](https://developer.spotify.com/dashboard), add `http://127.0.0.1:8889/callback` as a Redirect URI, and set `SPOTIFY_CLIENT_ID` in `.env`.
   *(Spotiflow uses OAuth 2.0 PKCE — `CLIENT_SECRET` is not required. `SPOTIPY_CLIENT_ID` and an optional `SPOTIFLOW_DEVICE_NAME` are also supported. Tokens and `librespot` credentials are persisted in your OS keyring with automatic fallback to disk.)*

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
| `h` / `l` · `←` / `→` | Seek ±10s · Drag scrubber with hover timestamp preview (`:seek`) |
| `+` / `-` · Mouse Wheel | Volume ±5% · Drag volume bar or scroll wheel over volume (`:v <0-100\|+10>`) |
| `m` | Mute / Unmute audio (`:mute` / `:unmute`) |
| `f` · `x` | Like (`:like`) / Dislike track (`:dislike`) |
| `L` | Toggle Synced Lyrics (`:lyrics`; inside Lyrics: `j/k` scroll, `Enter` seek, `g` resume sync, `[` / `]` ±250 ms offset, `r` refetch) |
| `W` | Toggle Waveform view (`:wave`; drag to scrub, scroll ±5s, hover for timestamp & relative dB) |
| `a` | Toggle endless Smart Queue (`:autoplay`) |
| `s` · `r` | Toggle Shuffle / Cycle Repeat |
| `d` | Spotify Connect Devices (`j/k` + `Enter`, `:devices`) |
| `F` · `g` | Instant Flow (`:flow`) / Seed Radio (`:seed`) |
| `Ctrl+P` | Start / Stop built-in `librespot` engine (`:player`) |

### Navigation, Queue & Text Editing
| Key | Action |
|---|---|
| `1` `2` `3` `4` `5` | Home · Liked · Playlists · Queue · Recent |
| `,` (or `б`) | Open Settings & Taste Manager (`:settings`) |
| `j` / `k` · `↑` / `↓` | Move cursor in lists, lyrics, and menus |
| `P` · Right-click / `⋯` | Open `Add to playlist` picker (`:pl-add`) · Track context menu (`Play next`, `Queue`, `Playlist`, `Radio`) |
| `Q` · `Del` | Add selected track to Queue (`:queue-add`) / Remove from Queue or owned playlist |
| `Shift+J` / `Shift+K` · `⋮⋮` drag | Reorder upcoming tracks in Queue (`Shift+↑/↓` or drag handle) |
| `Backspace` | Navigate back (Artist / Album / Lyrics / Waveform) |
| `h` / `l` · `Tab` | Move across Home grid / Cycle Home filters |
| `Enter` / `Shift+Enter` | Open mix/playlist, play track, or seek lyric / Play selected Home mix immediately |
| `/` or `Ctrl+K` | Focus TopBar search (`Ctrl+L` clear) |
| `←/→` · `Ctrl+←/→` · `Home`/`End` · `Ctrl+Backspace` | Full cursor editing in Search, Command Palette & Client ID (`Ctrl+U/K` line kill) |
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
| `:` · `Tab` · `Alt+↑/↓` | Open Command Palette · Autocomplete · Command history (`Ctrl+P/N`) |
| `?` · `Esc` | Toggle Manual (`:man`) / Close active overlay, Lyrics, or Waveform |
| `Ctrl+Q` | Quit Spotiflow (`:quit`) |

### Command Palette (`:`)
| Command | Description |
|---|---|
| `:lyrics` | Toggle synced LRCLIB lyrics for the active track (`L`) |
| `:wave` · `:waveform [on\|off\|toggle]` | Toggle Waveform view (`W`), or enable/disable PCM waveform capture |
| `:queue-add` · `:queue-clear` | Add selected track to queue (`Q`) or clear upcoming queue |
| `:man` | Open Keybindings & Command Manual (`?`) |
| `:discover` · `:daily` | Open Local Discover Weekly / Daily Mix 01 |
| `:mood <preset>` | Play BPM & energy matched Mood mix (`focus`, `energy`, `chill`, `night`, `match`) |
| `:autoplay [on\|off\|now]` | Toggle Smart Queue or fill queue immediately |
| `:dislike` · `:mute-artist` · `:taste` | Hide track/artist from recommendations or show local Taste Profile |
| `:devices [name]` | Open Connect picker or transfer playback directly |
| `:viz [1-9\|extra\|normal]` | Launch visualizer, switch mode, or set quality |
| `:viz sync <ms\|+20>` | Adjust speaker-sync delay (default `480`) |
| `:theme <name\|next>` | Switch color scheme (`gruvbox-dark`, `gruvbox-light`, `redbull-suzuka`) |
| `:pl <query\|new <name>\|delete\|refresh>` | Jump to playlist, create new, delete open owned playlist, or refresh |
| `:pl-add` | Open `Add to playlist` picker for selected/playing track (`P`) |
| `:home [all\|foryou\|moods\|top\|artists\|refresh]` | Jump to Home, filter mixes, or refresh seeds |
| `:seek <+10\|-10\|1:30>` · `:v <0-100\|+10>` | Seek playback or set volume |
| `:flow` · `:seed` · `:similar <n>` | Instant Flow, Seed Radio, or queue similar tracks |
| `:logout` · `:auth` · `:sync` · `:fs` · `:quit` | Sign out, re-authenticate, sync playlists, fullscreen, quit |

---

## License

Licensed under the [MIT License](LICENSE). Release packages also include `THIRD_PARTY_NOTICES.txt` generated by `scripts/gen_third_party_notices.py` covering all transitive open-source dependencies.
