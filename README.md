# Spotiflow

Легкий нативний десктопний клієнт Spotify на **Rust + GPUI** (DirectX 11 на Windows) та **librespot**, створений для мінімального споживання CPU та RAM.

## Архітектура

```text
┌──────────────────────────────────────────────────────────┐
│                  GPUI UI Thread (DirectX 11)             │
│  Sidebar • Virtualized Track List • Search • Player Bar  │
└───────────────────▲──────────────────────┬───────────────┘
                    │ async_channel        │ tokio::mpsc
                    │ (CoreEvent)          │ (UiCommand)
┌───────────────────┴──────────────────────▼───────────────┐
│              Tokio Background Runtime Thread             │
│  • librespot 0.8 (WASAPI audio + Spotify Connect / Spirc)│
│  • Spotify Web API client (reqwest + OAuth 2.0 PKCE)     │
│  • SQLite local metadata cache (rusqlite)                │
└──────────────────────────────────────────────────────────┘
```

### Чому споживання ресурсів мінімальне
- **Жодного Chromium / Electron / WebView** — інтерфейс рендериться напряму через GPU (DirectX 11 + DirectWrite).
- **Подієва модель оновлення UI** — GPUI перемальовується лише тоді, коли приходить подія від аудіо-ядра або користувач взаємодіє з інтерфейсом.
- **Віртуалізований список треків (`uniform_list`)** — у плейлісті на тисячі треків рендеряться лише видимі рядки.
- **Локальний SQLite-кеш** — бібліотека й плейлісти відкриваються миттєво без зайвих запитів до API.

## Вимоги (Windows)
- Windows 10/11 (DirectX 11+)
- **Spotify Premium** (потрібен для нативного аудіопотоку `librespot` і створення Developer App)
- Rust toolchain (`rustup` / `cargo`)
- Visual Studio C++ Build Tools + Windows SDK (`fxc.exe` для компіляції HLSL-шейдерів GPUI)

## Налаштування

1. Скопіюйте `.env.example` у `.env` (опціонально для режиму чистого Spotify Connect, обов'язково для перегляду бібліотеки/плейлістів/пошуку):
   ```powershell
   Copy-Item .env.example .env
   ```
2. У [Spotify Developer Dashboard](https://developer.spotify.com/dashboard) створіть застосунок, додайте Redirect URI `http://127.0.0.1:8889/callback` та впишіть `SPOTIFY_CLIENT_ID` у `.env`.
   *(Spotiflow використовує OAuth 2.0 PKCE — `CLIENT_SECRET` не потрібен. Також підтримується змінна `SPOTIPY_CLIENT_ID`.)*

## Збірка та запуск

```powershell
# Збірка та запуск (debug)
.\run.ps1

# Оптимізована release-збірка (мінімум RAM і CPU)
.\run.ps1 -Release
```

## Гарячі клавіші

| Клавіша | Дія |
|---|---|
| `Space` | Відтворення / Пауза (коли фокус не в полі пошуку) |
| `Ctrl+Right` | Наступний трек |
| `Ctrl+Left` | Попередній трек |
| `Ctrl+Up` / `Ctrl+Down` | Гучність +5% / -5% |
| `Ctrl+K` або `/` | Фокус на пошук |
| `Esc` | Вийти з поля пошуку |
