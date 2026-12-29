# Code Signing Policy

This document describes how official Windows binaries for Spotiflow are built and verified, and how signing will be handled once approved by the [SignPath Foundation](https://signpath.org/). It also serves as the project's privacy policy.

Windows release binaries are currently unsigned. After approval, free code signing will be provided by [SignPath.io](https://signpath.io/), with a certificate issued by [SignPath Foundation](https://signpath.org/).

## Scope

Only official Windows `x86_64` release builds of `spotiflow.exe` are eligible for signing. Binaries are built from the public repository at `https://github.com/serhiiwolf/spotiflow` on GitHub-hosted `windows-latest` runners via `.github/workflows/release-windows.yml`.

Releases are published exclusively on [GitHub Releases](https://github.com/serhiiwolf/spotiflow/releases) inside `spotiflow-<tag>-windows-x86_64.zip`, alongside `SHA256SUMS-windows.txt`, `LICENSE`, and `THIRD_PARTY_NOTICES.txt`.

## Roles and Responsibilities

All commits to `main` and release tags (`v*`) are reviewed before signing. Multi-factor authentication is required on maintainer GitHub and SignPath accounts.

- Authors and Committers: Serhii Shevchenko (`@serhiiwolf`) and external contributors submitting pull requests on GitHub.
- Reviewers: Serhii Shevchenko (`@serhiiwolf`).
- Approvers: Serhii Shevchenko (`@serhiiwolf`).

Every signing request must come from an automated GitHub Actions build artifact generated from this repository. Local developer builds and unreviewed forks are never signed.

## Privacy Policy

Spotiflow does not collect, store, or transmit telemetry, crash reports, analytics, or advertising identifiers. The project runs no backend server of its own.

All user data stays on the local machine:

- Spotify Web API OAuth tokens and `librespot` credentials are stored in the OS keyring (Windows Credential Manager, Linux Secret Service, or macOS Keychain), with automatic fallback to local disk when a keyring is unavailable.
- Playlists, cached track metadata, lyrics, waveforms, playback session state, play history, and taste preferences are stored locally in SQLite inside the user's application data directory.
- Signing out (`:logout`) clears stored credentials and the saved playback session.

To provide playback, metadata, lyrics, and local recommendations, Spotiflow connects directly from the user's device to the following third-party services:

- Spotify (`accounts.spotify.com`, `api.spotify.com`, `open.spotify.com`, `i.scdn.co`, and `librespot` / `spclient` endpoints) for authentication, library access, cover art, and audio streaming using the user's own Spotify Premium account and optional OAuth 2.0 PKCE Client ID.
- LRCLIB (`lrclib.net`) to fetch synced and plain lyrics by track metadata.
- ReccoBeats (`api.reccobeats.com`), Deezer (`api.deezer.com`), and iTunes (`itunes.apple.com`) for optional audio features and artist or track metadata used by local recommendations.

No personal data is shared with the Spotiflow maintainer or with any third party outside the requests listed above.

## Reporting Security Issues

If you discover a vulnerability or suspect a compromised release binary, open a private security advisory on GitHub or report it through `https://github.com/serhiiwolf/spotiflow/security`.
