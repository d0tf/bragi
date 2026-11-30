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

Please read [AGENTS.md](AGENTS.md), [SPEC.md](SPEC.md), and [DESIGN.md](DESIGN.md) to stay aligned with Bragi's architecture and visual system, then verify all checks pass locally:

```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
pnpm test
pnpm build
```

All commands must exit `0` with zero warnings and zero TypeScript errors.

## Commit Style

Use [Conventional Commits](https://www.conventionalcommits.org/):
- `feat(player): ...`
- `fix(audio): ...`
- `test(store): ...`
- `docs: ...`

## Cutting a Release

Maintainers publish new Windows installers (`.exe` NSIS & `.msi`) automatically via GitHub Actions:

1. Bump the version in `package.json`, `src-tauri/Cargo.toml`, and `src-tauri/tauri.conf.json`.
2. Commit and push to `master` / `main`.
3. Tag and push:
   ```powershell
   git tag v0.1.0
   git push origin v0.1.0
   ```
4. The [Release workflow](.github/workflows/release.yml) builds and publishes the Windows installers to **GitHub Releases** automatically.
