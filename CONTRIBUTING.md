# Contributing to Bragi

Thank you for helping improve **Bragi**!

## Prerequisites (Windows)

- **Rust** (stable toolchain, edition 2024) via [rustup.rs](https://rustup.rs/)
- **Node.js** 22+ and **pnpm** 12.x (pinned via `packageManager` in `package.json`)
- **WebView2 Runtime** (pre-installed on Windows 10/11) and **Visual Studio C++ Build Tools**

## Local Setup

```powershell
pnpm install
pnpm tauri dev
```

## Before Opening a Pull Request

Please read [AGENTS.md](AGENTS.md), [SPEC.md](SPEC.md), and [DESIGN.md](DESIGN.md) to stay aligned with Bragi's architecture and visual system, then run the full composite check locally (covering Rust formatting/Clippy/tests, frontend Vitest/Vite build, and landing-page CSP/tests):

```powershell
pnpm verify
```

All checks inside `pnpm verify` (`pnpm lint:rust`, `cargo test`, `pnpm test`, `pnpm build`, and `pnpm test:landing`) must exit `0` with zero warnings and zero TypeScript errors.

## Commit Style

Use [Conventional Commits](https://www.conventionalcommits.org/):
- `feat(player): ...`
- `fix(audio): ...`
- `test(store): ...`
- `docs: ...`

## Cutting a Release

Maintainers publish signed Windows installers (`.exe` NSIS & `.msi`) automatically via GitHub Actions:

1. Ensure repository secrets are configured in GitHub Actions: `BRAGI_DISCORD_CLIENT_ID`, `TAURI_SIGNING_PRIVATE_KEY`, and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (see `.env.example` for variable names).
2. Bump the version in lockstep across `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, and `landing-page/index.html`:
   ```powershell
   pnpm version:bump 0.2.0
   ```
3. Run `pnpm verify`, commit the version bump, and push to `main`.
4. Tag and push:
   ```powershell
   git tag v0.2.0
   git push origin v0.2.0
   ```
5. The [Release workflow](.github/workflows/release.yml) verifies tag/manifest parity, stages a draft GitHub Release, validates that every `.sig` file's trusted comment includes `version:<version>`, uploads the `Bragi-setup.exe` stable alias and `SHA256SUMS.txt`, and publishes the release automatically.
