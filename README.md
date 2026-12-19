<p align="center">
  <img src="app-icon.png" alt="Lockshot" width="220" height="220">
</p>

<p align="center">
  A fast, open source screenshot and markup tool for macOS, Windows, and Linux. Freeze every display, capture areas, windows, or scrolling threads, annotate or redact, and export cleanly.
</p>

<p align="center">
  <strong>No login. No AI.</strong> No cloud uploads, accounts, or tracking — now or ever.
</p>

<p align="center">
  <a href="https://lockshot.razorkode.com"><strong>Product Page &amp; Downloads</strong></a> ·
  <a href="https://github.com/fylzero/lockshot/releases/latest">Latest Releases</a> ·
  <a href="https://buymeacoffee.com/fylzero">Buy Me a Coffee</a>
</p>

<p align="center">
  <img src="docs/demo.gif" alt="Lockshot demo showing annotation tools, pixelation, and export" width="100%">
</p>

## Install

Download installers for **macOS (Apple Silicon)**, **Windows (x64 & ARM64)**, and **Linux (AppImage, `.deb`, `.rpm`)** at **[lockshot.razorkode.com](https://lockshot.razorkode.com)** or from [GitHub Releases](https://github.com/fylzero/lockshot/releases/latest).

On macOS with [Homebrew](https://brew.sh):

```sh
brew install fylzero/tap/lockshot
```

## Development

Built with [Tauri](https://v2.tauri.app/), Vue, and Rust. Prerequisites: **Bun**, **Rust**, and platform build tools ([Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) — on Linux also install PipeWire, XCB, GBM, and Clang dev packages).

```bash
git clone https://github.com/fylzero/lockshot.git
cd lockshot
bun install
bun run tauri dev # Windows: bunx tauri dev
```

Build a release bundle with `bun run tauri build` (`bunx tauri build` on Windows), or sign and install locally on macOS with `bun run install:mac`. Run checks with `bun run build` and `cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`.

Release docs: [macOS](docs/macos-releases.md) · [Windows](docs/windows-releases.md) · [Linux](docs/linux-releases.md) · [Contributing](CONTRIBUTING.md)

## License

MIT — see [LICENSE](LICENSE). Copyright (c) 2026 RazorKode LLC.
