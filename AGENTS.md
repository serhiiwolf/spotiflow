# Spotiflow — Agent Context & Engineering Guide

> **Spotiflow** is a lightweight, keyboard-first native Windows Spotify desktop client written in **Rust + GPUI (`0.2.2`) + `librespot` (`0.8.0`)**, designed as a fast TUI-hybrid GUI with ~85–115 MB RAM footprint, Vim navigation, a Command Palette (`:`), native 320 kbps Spotify Connect playback, and a real-time PCM/FFT audio visualizer.

- **Repository:** `https://github.com/serhiiwolf/spotiflow` (branch `main`)
- **Platform:** Windows (DirectX 11 + DirectWrite via GPUI, WASAPI via `rodio`, SChannel `native-tls`)
- **Figma Design System:** `fileKey = "gm0CkbdpgLyrfXl3IbNCUZ"`
  - `Spotiflow — 00 Home v2` (`57:1018`)
  - `Spotiflow — 02 Search v2` (`59:1089`)
  - `Spotiflow — 11 Visualizer Overlay` (`50:1010`)
  - `Overlay — Keybindings & Manual (? / :man)` (`59:1337`)
  - `Overlay — Spotify Connect Devices (d)` (`16:1353`)
  - `Overlay — Theme Burger Menu` (`14:1037`)
  - `Overlay — Spotiflow Title Menu` (`43:1147`)
  - `Overlay — Command Palette (:)` (`14:1081`)

---

## 1. Architecture & File Map

```text
spotiflow/
├── Cargo.toml                 # GPUI 0.2.2, librespot 0.8.0, tokio, reqwest, rusqlite; dev deps opt-level=3
├── run.ps1                    # Local dev launcher script
├── assets/icons/*.svg         # Embedded monochrome SVG icons (loaded via ui/assets.rs)
└── src/
    ├── main.rs                # GPUI window bootstrap, custom borderless titlebar, Tokio bridge startup
    ├── config.rs              # App paths (%APPDATA%/spotiflow), .env loader, device name
    ├── models.rs              # Shared domain structs, NavSection, HomeMix, SpotifyDevice, UiCommand, CoreEvent
    ├── cache.rs               # Bundled SQLite cache (playlists, tracks, home mixes, cover art paths)
    ├── bridge.rs              # Tokio <-> GPUI async event loop (handles all UiCommand -> CoreEvent flows)
    ├── audio_viz.rs           # Lock-free PCM tap (480ms RodioSink delay sync), radix-2 FFT, AGC, BPM, Flow shapes, track_seed DNA
    ├── viz_sims.rs            # Pure-Rust FluidSim (80x45 Navier-Stokes, 5 song formulas) & ReactionSim (68x38 Gray-Scott, 5 regimes)
    ├── spotify/
    │   ├── auth.rs            # OAuth 2.0 PKCE local callback flow & token persistence/refresh
    │   ├── api.rs             # Spotify Web API client (2026 Dev Mode compatible, top tracks/artists, devices, transfer, search)
    │   └── player.rs          # librespot 0.8.0 audio engine, Spirc auto-reconnect, PCM tap sink, spclient radio resolution
    └── ui/
        ├── app.rs             # SpotiflowApp root state, Render fast-path, keybindings (EN/UK), colon commands
        ├── theme.rs           # ThemeKind & ThemePalette (Gruvbox Material Dark, Gruvbox Material Light, Red Bull Suzuka)
        ├── assets.rs          # Embedded SVG asset source for GPUI
        ├── image_cache.rs     # BoundedLruImageCache (128 decoded cover art textures)
        ├── components.rs      # Reusable badges (kbd_badge), icons, cover thumbnails, fonts (UI_FONT, MONO_FONT)
        ├── topbar.rs          # Borderless titlebar, brand menu trigger, unified Search input, Connect device pill, window controls
        ├── sidebar.rs         # Library nav (1-3) & scrollable user playlists list
        ├── content.rs         # Home v2, Search v2, Liked Songs, Playlists, Recent, Top Tracks, Queue, Settings
        ├── player_bar.rs      # Bottom player bar, scrubber, volume, Visualizer button, bottom Vim status strip
        ├── overlays.rs        # BrandMenu, ThemeMenu, DevicesMenu (d), Manual (? / :man), CommandPalette (:)
        └── visualizer.rs      # Fullscreen 9-mode GPU visualizer overlay + cursor-idle auto-hide HUD (2.2s)
```

---

## 2. Core Subsystems & Engineering Invariants

### GPUI `0.2.2` & Windows Windowing
- **Borderless Window Controls:** Keep `.track_focus(&self.focus_handle)` strictly on the middle workspace container (`spotiflow-workspace`) — **never** on `TopBar` or `BottomBar` — so GPUI does not swallow Win32 non-client events (`HTCAPTION`, `HTMAXBUTTON`, `HTMINBUTTON`, `HTCLOSE`).
- **Visualizer Render Fast-Path:** When `self.overlay == OverlayKind::Visualizer`, `SpotiflowApp::render` skips building `TopBar`, `Sidebar`, `Content`, and `BottomBar` completely (~70% lower per-frame GPUI CPU).
- **Performance Discipline:** Prefer `window.paint_quad` (instanced GPU quads) over many separate `PathBuilder` tessellations. When using `PathBuilder`, batch same-color strokes into a single `PathBuilder` per pass.
- **`Cargo.toml` Profile:** `[profile.dev.package."*"] opt-level = 3` and `[profile.dev] opt-level = 1` are intentional — do not remove them, as `librespot` + `gpui` + FFT/fluid sims depend on this for smooth dev-mode FPS and fast incremental builds.

### Audio Engine (`librespot 0.8.0`) & Spirc Resilience
- **Auto-Reconnect on Idle Pause:** `player.rs` monitors `spirc_task` completion, reconnects with exponential backoff, retries recoverable `channel closed` errors on demand, and preserves `position_ms` + `volume` across silent reconnects.
- **Speaker-Synced PCM Tap:** `AudioVizTap` captures post-volume PCM samples from the audio sink and applies a configurable ring-buffer delay (default **480 ms**, tunable via `:viz sync <ms>`) to match `librespot`'s `RodioSink` 26-chunk audio buffer so visuals stay locked to speaker output.
- **Spotify Web API 2026 Dev Mode:** Handle `PlaylistPageOutcome::Restricted` gracefully (403/404 on non-owned playlists) and fall back to `librespot` `spclient` where applicable. Radio stations on Home v2 use `spclient` `/inspiredby-mix/v2` for both `SpotifyUri::Track` and `SpotifyUri::Artist`.

### Real-Time Visualizer (9 Modes + Song-Adaptive DNA)
1. `1 Spectrum` · `2 Wave` · `3 Radial` · `4 Flow` · `5 Plasma` · `6 Black Hole` · `7 Fractal` · `8 Fluid` · `9 Reaction`
- **Song-Adaptive DNA (`VizState::set_track`):** On every track change (`CoreEvent::PlaybackUpdated`), `track.uri` is hashed via FNV-1a (`track_seed`) to select per-song mathematical formulas:
  - **Plasma (`40×22` = 880 blocks):** 5 wave interference formulas (`Wave Rings`, `Spiral Vortex`, `Diamond Grid`, `Twin Ripples`, `Hyperbolic Warp`).
  - **Fluid (`80×45` = 3600 cells):** 5 Navier-Stokes emitter physics (`Orbital Jets`, `Crossfire` with vertical shear offset + wall reflection, `Starburst`, `Figure-8 Ribbon`, `Thermal Plumes`).
  - **Reaction (`68×38` = 2584 cells):** 5 Gray-Scott `(feed, kill)` Turing regimes (`Mitosis Cells`, `Coral Labyrinth`, `Pulsing Solitons`, `Maze Worms`, `Chaos Ripples`).
- **Flow (`4 Flow`):** Particles stream along 5 smoothly morphing parametric shapes (`Torus Knot`, `Infinity Lemniscate`, `5-Petal Rose`, `Heart`, `Twin Galaxy Spiral`).
- **Black Hole (`6 Black Hole`):** Relativistic Gargantua accretion disk with identical back/front geometry (zero seam) + gravitational lensing halo.
- **Fractal (`7 Fractal`):** Infinite logarithmic 8-fold kaleidoscopic progression through an **inverted concave pincushion Fisheye** warp reacting to bass and beat pulses.
- **HUD Auto-Hide:** All visualizer chrome (and bottom status bar in fullscreen) auto-hides after `2.2s` of cursor inactivity and reappears on mouse movement.
- **Inactive Sim Gating:** `step_active_sim` only steps the simulation belonging to the active `VizMode` (0% CPU waste on other sims).

### UI, Shortcuts & Localization
- **Unified Search v2:** Single search input in `TopBar` (`/` or `Ctrl+K`), highlighted with `accent_info` border + `×` clear button; `Search` screen has filter chips (`All`, `-s`, `-a`, `-p`, `-b`) and no duplicate input box.
- **Overlays:** `?` / `:man` opens the 2-column Keybindings Manual; `d` / `:devices` / clicking the TopBar device pill opens the Spotify Connect Devices picker (`GET /v1/me/player/devices`, `PUT /v1/me/player`).
- **EN & UK Keyboard Layouts:** Normal-mode shortcuts (`v`/`м`, `d`/`в`, `s`/`і`, `r`/`к`, `h/j/k/l` / `р/о/л/д`, `:`/`Ж`) and colon commands (`normalize_uk_command`) work seamlessly on both English and Ukrainian QWERTY layouts.

---

## 3. Build, Test & QA Commands (Windows PowerShell 5.1)

> **Important:** Stop any running `spotiflow.exe` before building, otherwise Windows locks `target\debug\spotiflow.exe` (`os error 5: Access is denied`).

```powershell
# Add cargo to PATH in fresh shells
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

# Stop running instance if open
Get-Process spotiflow -ErrorAction SilentlyContinue | Stop-Process -Force

# Run unit tests (13 tests covering API parsing, cache, Spirc errors, FFT, Fluid/Crossfire, Reaction)
cargo test

# Dev build (fast incremental ~10–25s, zero warnings expected)
cargo build

# Release build
cargo build --release
```

---

## 4. Guardrails & Conventions
- **Never expose secrets:** Never print, log, or commit `.env`, `SPOTIFY_CLIENT_ID`, OAuth tokens, or `credentials.json`.
- **Zero compiler warnings:** Keep `cargo test` and `cargo build` warning-free.
- **Language:** Communicate with the user in **Ukrainian** (concise, technical, clear); keep code, comments, and UI strings in clean English (except Ukrainian playlist/track data from Spotify).
- **UI Changes:** When making visual UI changes, verify with a live build/screenshot check and keep RAM low (~90–120 MB) and idle CPU near 0%.
