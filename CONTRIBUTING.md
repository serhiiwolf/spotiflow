# Contributing to Spotiflow

Thanks for contributing. Spotiflow aims to stay lightweight, keyboard-first, and easy to build.

## Setup

1. Fork the repository and create a branch from `main`.
2. See [README.md](README.md) for platform prerequisites (Windows SDK / Linux dev packages) and optional Spotify Developer App setup (`.env.example` -> `.env`).
3. Never commit `.env`, `SPOTIFY_CLIENT_ID`, OAuth tokens, or credential files.

## Development & Verification

```powershell
# Windows: build and run dev profile
.\run.ps1

# Run unit tests (Windows & Linux)
cargo test
```

On Windows, close any running `spotiflow.exe` before rebuilding so Cargo can replace the binary.

## Pull Requests

- Keep changes focused on a single fix or feature.
- Match existing module layout and code style.
- Use [Conventional Commits](https://www.conventionalcommits.org/) prefixes when possible (`feat`, `fix`, `perf`, `docs`, `chore`, `ci`).
- Ensure `cargo test` passes with zero warnings. Both Windows and Linux CI checks run automatically on PRs to `main`.
- Attach before/after screenshots for visual UI changes.

## License

By contributing, you agree that your contributions will be licensed under the [MIT License](LICENSE).
