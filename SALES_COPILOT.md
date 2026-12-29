# Sales Copilot

A real-time, invisible desktop assistant for live client calls, built on a fork of
[OpenCluely V2](https://github.com/TechyCSR/OpenCluely) (Tauri v2 + Rust + Svelte 5, Windows).
It listens to the call on your PC, tags the speaker loopback as **Client** and your mic as
**Me**, and (from Phase 3) flashes 3-bullet reply cards grounded in your own knowledge base
when the client stops talking. The overlay stays hidden from screen share
(`WDA_EXCLUDEFROMCAPTURE`).

## Status

| Phase | Work | State |
|---|---|---|
| 0 | Fork, branch `sales-copilot`, upstream remote | Done |
| 1 | `StreamingAsr` trait, TinyASR engine, per-speaker lanes, turn detection, whisper.cpp and Ollama removed | Done |
| 2 | Moonshine Streaming engine (C library + ONNX Runtime) | Next |
| 3 | Auto-fire reply request on client turn end, debounce, cancellation | |
| 4 | ICM knowledge base loader, `pricing.yaml` validator, Anthropic / DeepSeek / Claude Code backends | |
| 5 | Overlay: live captions + reply cards only (interview UI removed) | |
| 6 | Evaluation on role-play calls | |

## Build and run on Windows

Prerequisites (once):

1. [Rust](https://rustup.rs) 1.92 or newer (`rustup default stable`).
2. Visual Studio 2022 Build Tools with **Desktop development with C++**.
3. Node.js 20 or newer.
4. Microsoft Edge WebView2 Runtime (already on Windows 11).

Then, in this folder:

```powershell
npm ci
npx tauri dev          # run with hot reload
npx tauri build        # installer in src-tauri\target\release\bundle
```

First run: open **Settings -> Audio & Speech**, choose **TinyASR (on this PC)**, click
**Download** (about 38 MB), set the audio source to **Dual**, then start listening. Captions
show **Client** and **Me**; each finished client turn sends a `copilot:turn-end` event.

## How speech recognition works (Phase 1)

- `src-tauri/src/stt/asr/mod.rs`: the `StreamingAsr` / `AsrEngine` traits and `TurnTracker`.
  A turn ends when the engine signals end-of-turn (probability >= 0.5) and the client has been
  silent for `vadSilenceMs` (default 400 ms), or after a silence fallback (3 x that, min 1.4 s).
  Times are measured in audio samples, so results don't depend on CPU speed.
- `stt/asr/worker.rs`: one thread per speaker, so Client and Me never mix. If the loopback
  sends nothing (Windows does this when no sound plays), the lane feeds silence so turns still end.
- `stt/asr/tinyasr_engine.rs`: TinyASR en-ru-uk (INT4), greedy decoding, KB terms as context
  bias (`asrBiasTerms` setting).
- `stt/asr/models.rs`: model catalog and downloads, pinned to a fixed Hugging Face revision.
- Switching engines in Settings restarts the listener and loads the new engine.

Measured on synthetic speech (2 CPU threads, cloud Linux VM): 8.9 s of audio processed in about
1.4 s, and each question ended as its own turn about 0.48 s after the last word.

Real-model check (needs the model files):

```powershell
$env:SALESCOPILOT_TEST_MODELS="C:\path\to\models"   # folder that holds tinyasr\*.tzf etc.
$env:SALESCOPILOT_TEST_WAV="C:\path\to\clip-16k-mono.wav"
cd src-tauri; cargo test --release --lib real_model -- --ignored --nocapture
```

## Knowledge base

`sales-kb/` follows ICM. Fill it in using `sales-kb/README.md`. Every price lives in
`sales-kb/shared/pricing.yaml` only.

## Licences

- OpenCluely: MIT (see `LICENSE`).
- **tinyasr is GPL-3.0-or-later, including its models.** Linking it makes the built app a GPL
  work. That is fine for personal use. If you distribute the app, you must ship it under the GPL
  with source, or build it without tinyasr (Moonshine-only, MIT).
- Moonshine models and library: MIT.

## Privacy

Speech recognition runs on your PC. Reply cards (Phase 4) send the last ~90 s of transcript
and the matching KB excerpts to the AI provider you choose; nothing is stored by default.
Check whether your jurisdiction or client contracts require notice before transcribing calls.
