# Contributing to CueCloser

Ideas, bug reports and pull requests are welcome. For a larger change, open an issue first.

## Set up

You need Windows 10/11, Rust 1.92+, Node.js 22+, and Visual Studio Build Tools with "Desktop
development with C++".

```powershell
git clone https://github.com/DhakshanaS/CueCloser.git
cd CueCloser
npm ci
npx tauri dev
```

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) shows where things are.

## Before a pull request

```powershell
npm run check
npm test
cd src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --lib
```

## Ground rules

- One fix or feature per pull request, with a test that fails without it.
- No price or number reaches a card without the check in `copilot/pricing.rs`.
- No telemetry. Logs never hold keys, prompts or what people said.
- Never commit a real knowledge base, client file or call recording. Test data is invented.
