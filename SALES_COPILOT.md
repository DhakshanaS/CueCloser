# Sales Copilot

A real-time, invisible desktop assistant for live client calls, built on a fork of
[OpenCluely V2](https://github.com/TechyCSR/OpenCluely) (Tauri v2 + Rust + Svelte 5, Windows).
It listens to the call on your PC, tags the speaker loopback as **Client** and your mic as
**Me**, and shows 3-bullet reply cards grounded in your own knowledge base when the client
stops talking. The overlay stays hidden from screen share
(`WDA_EXCLUDEFROMCAPTURE`).

## Status

| Phase | Work | State |
|---|---|---|
| 0 | Fork, branch `sales-copilot`, upstream remote | Done |
| 1 | `StreamingAsr` trait, TinyASR engine, per-speaker lanes, turn detection, whisper.cpp and Ollama removed | Done |
| 2 | Moonshine Streaming engine (C library + ONNX Runtime) | On hold until TinyASR accuracy is judged |
| 3 | Auto-fire reply request on client turn end, debounce, cancellation | Built, not yet tried on a call |
| 4 | ICM knowledge base loader, `pricing.yaml` validator, Anthropic / DeepSeek / Claude Code backends | Built, not yet tried on a call |
| 5 | Overlay: live captions + reply cards only (interview UI removed) | Started: answer modes, coding languages, resume/profile, code sidebar and auto-typing are gone |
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
cd src-tauri; cargo test --release --lib real_model_turns -- --ignored --nocapture
```

`real_model_keeps_up` plays a clip at live speed through the real worker and fails when sound is
skipped. Set `SALESCOPILOT_TEST_WAV_ME` to a second clip for two people talking at once, and
`SALESCOPILOT_TEST_BUSY=6` to keep the CPU busy meanwhile.

## Reply cards (Phases 3 and 4)

- `src-tauri/src/copilot/auto_reply.rs`: the client's words collect through every pause until you
  click **Answer it** in the answer window (`answer_now`). One request then covers everything since
  the last answer, also a sentence that is not finished yet. A failed card keeps the words for the
  next click, and a click with nothing new answers the last words again.
- **Settings -> Audio & Speech -> Automatic Reply Cards** (off by default, TinyASR only) also fires
  a card at each client turn end: it waits 500 ms (longer while the client still speaks, at most
  3 s), and a new client turn cancels it and asks again with both turns. Turns such as "okay" don't
  fire.
- Each reply has 3 bullets and `full`, the same reply in a few sentences to read aloud. The bullets
  show as soon as the AI has written them. Every bullet and every sentence goes through the price
  and number check.
- The client is heard only with the audio source **Both** or **Computer Speaker Only**.
- Every request holds the whole call since you started listening (at most about 2 hours). The next
  start or a panic wipe forgets it, so stop listening after each call.
- `copilot/kb.rs`: reads the whole `sales-kb/` folder again for each card and leaves out lines
  that still say `[fill in`. **Check** in Settings lists what is missing.
- To use your own folder: **Settings -> Audio & Speech -> Browse**, then pick the top folder of
  your ICM structure (the one with `CLAUDE.md` or `CONTEXT.md`). It counts from the next card on.
  Prices must be in `shared/pricing.yaml`, in the format of `sales-kb/shared/pricing.yaml`.
  Only `.md` and `.yaml` files are read, at most 200 KB together.
- When the AI has nothing to say, no card shows and the next card covers that turn too.
- `copilot/pricing.rs`: validates `pricing.yaml` and checks every number in every bullet. A price
  must match a package, its currency and its billing period. A bullet that fails is replaced with
  an offer to confirm, never shown.
- `copilot/card.rs`: the prompt and the JSON card. The window gets it as a `copilot:card` event.
- Backends: any active route in **Settings -> AI Models**. DeepSeek runs with thinking off.
  Claude Code runs `claude --print` with your own sign-in and no tools; it is slower than an API key.
- Every AI request is logged in `%LOCALAPPDATA%\dev.opencluely.app\logs\opencluely.log` with
  provider, model, HTTP status and request id, never the key. Gemini Live audio sessions are not.

Real card through Claude Code: `cargo test --lib live_card_from -- --ignored --nocapture`

Client files (`copilot/clients.rs`): `clients/<name>.md` in the knowledge base. `kb::load_for` reads
only the file picked in the answer window (setting `clientFile`), in place of
`shared/current-call.md`. The client can be picked or
changed during a call; the notes go to the one picked when the call ends. When listening stops, the app
waits for the last turns, then one `kind=notes` request through the same AI routes returns JSON,
and the app adds it as a dated entry under `## Call history (written by the app)`. Numbers in that
history count as "said on a call", never as facts or prices. A panic wipe drops notes that are not
written yet. Only the TinyASR engine records calls, and only with a client picked.

To see the cards your own folder gives for a list of client lines, set `SALESCOPILOT_TEST_KB` to
the folder and `SALESCOPILOT_TEST_CALLS` to a text file (one call per line, turns separated by
` | `), then run `cargo test --lib live_cards_from -- --ignored --nocapture`.

## Knowledge base

`sales-kb/` follows ICM. Fill it in using `sales-kb/README.md`. Every price lives in
`sales-kb/shared/pricing.yaml` only.

## Install on Windows

`npx tauri build -- -j 2` writes the installer to `src-tauri/target/release/bundle/nsis/`. Use
`npx tauri dev` only while changing the code. To update the installed app, build again and run the
new installer: settings, keys and the client files stay.

Updates from the original project are off (`plugins.updater.endpoints` is empty), because they would
replace this app with the original one.

## Licences

- OpenCluely: MIT (see `LICENSE`).
- **tinyasr is GPL-3.0-or-later, including its models.** Linking it makes the built app a GPL
  work. That is fine for personal use. If you distribute the app, you must ship it under the GPL
  with source, or build it without tinyasr (Moonshine-only, MIT).
- Moonshine models and library: MIT.

## Privacy

Speech recognition runs on your PC. Reply cards send the whole call so far and the whole
knowledge base (except `README.md` and `setup/`) to the AI provider you choose. Cards and
transcripts are not saved.
Check whether your jurisdiction or client contracts require notice before transcribing calls.
