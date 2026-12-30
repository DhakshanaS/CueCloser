# Architecture

Notes for people who read or change the code. Start with the [README](../README.md) for the idea.

| Part | Where |
|---|---|
| Sound capture (mic, speaker loopback) | `src-tauri/src/platform/` |
| Speech recognition, turns, model download | `src-tauri/src/stt/` |
| Knowledge base, price check, reply cards, client files | `src-tauri/src/copilot/` |
| AI providers, streaming, failover, request log | `src-tauri/src/ai/` |
| Settings, chats, keys in the OS credential store | `src-tauri/src/config/` |
| Windows, shortcuts, commands for the UI | `src-tauri/src/lib.rs`, `window_coordinator.rs` |
| UI | `src/App.svelte`, `src/windows/`, `src/lib/` |

The path of one answer: capture -> `stt/asr/worker.rs` (one lane per speaker) -> `pipeline.rs` ->
`copilot/auto_reply.rs` (collects words, one request at a time) -> `copilot/kb.rs` + `card.rs` (prompt)
-> `ai/router.rs` (streaming, failover) -> `card.rs` + `pricing.rs` (check) -> `copilot:card` event -> UI.

## Speech recognition

- `src-tauri/src/stt/asr/mod.rs`: the `StreamingAsr` / `AsrEngine` traits and `TurnTracker`.
  A turn ends when the engine signals end-of-turn (probability >= 0.5) and the client has been
  silent for `vadSilenceMs` (default 400 ms), or after a silence fallback (3 x that, min 1.4 s).
  Times are measured in audio samples, so results don't depend on CPU speed.
- `stt/asr/worker.rs`: one thread per speaker, so Client and Me never mix. If the loopback
  sends nothing (Windows does this when no sound plays), the lane feeds silence so turns still end.
- `stt/asr/tinyasr_engine.rs`: TinyASR en-ru-uk (INT4), greedy decoding, KB terms as context
  bias (`asrBiasTerms` setting).
- `stt/asr/models.rs`: model catalog and downloads, pinned to a fixed Hugging Face revision.
- TinyASR is the only engine. The traits stay, so the turn logic and the worker are tested with
  small fake engines and no model file.

Measured on synthetic speech (2 CPU threads, cloud Linux VM): 8.9 s of audio processed in about
1.4 s, and each question ended as its own turn about 0.48 s after the last word.

Real-model check (needs the model files):

```powershell
$env:CUECLOSER_TEST_MODELS="C:\path\to\models"   # folder that holds tinyasr\*.tzf etc.
$env:CUECLOSER_TEST_WAV="C:\path\to\clip-16k-mono.wav"
cd src-tauri; cargo test --release --lib real_model_turns -- --ignored --nocapture
```

`real_model_keeps_up` plays a clip at live speed through the real worker and fails when sound is
skipped. Set `CUECLOSER_TEST_WAV_ME` to a second clip for two people talking at once, and
`CUECLOSER_TEST_BUSY=6` to keep the CPU busy meanwhile.

## Reply cards

- `src-tauri/src/copilot/auto_reply.rs`: the client's words collect through every pause until you
  click **Answer it** in the answer window (`answer_now`). One request then covers everything since
  the last answer, also a sentence that is not finished yet. A failed card keeps the words for the
  next click, and a click with nothing new answers the last words again.
- **Settings -> Audio & Speech -> Automatic Reply Cards** (off by default) also fires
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
- Every AI request is logged in `%LOCALAPPDATA%\dev.cuecloser.app\logs\cuecloser.log` with
  provider, model, HTTP status and request id, never the key.

Real card through Claude Code: `cargo test --lib live_card_from -- --ignored --nocapture`

Client files (`copilot/clients.rs`): `clients/<name>.md` in the knowledge base. `kb::load_for` reads
only the file picked in the answer window (setting `clientFile`), in place of
`shared/current-call.md`. The client can be picked or
changed during a call; the notes go to the one picked when the call ends. When listening stops, the app
waits for the last turns, then one `kind=notes` request through the same AI routes returns JSON,
and the app adds it as a dated entry under `## Call history (written by the app)`. Numbers in that
history count as "said on a call", never as facts or prices. A panic wipe drops notes that are not
written yet. Calls are recorded in memory only with a client picked.

To see the cards your own folder gives for a list of client lines, set `CUECLOSER_TEST_KB` to
the folder and `CUECLOSER_TEST_CALLS` to a text file (one call per line, turns separated by
` | `), then run `cargo test --lib live_cards_from -- --ignored --nocapture`.

## Where the app keeps things (Windows)

| What | Where |
|---|---|
| Settings, chats | `%APPDATA%\dev.cuecloser.app\` |
| Speech model, logs | `%LOCALAPPDATA%\dev.cuecloser.app\` |
| API keys | Windows Credential Manager, `CueCloser:BYOK:<provider>` |

## Checks

```powershell
npm run check; npm test
```

```powershell
cd src-tauri; cargo fmt --check; cargo clippy --all-targets -- -D warnings; cargo test --lib
```

On a PC with little memory, add `-j 2` to the cargo commands.

## Releases

Raise the version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`, then run
the **Release** workflow on GitHub. It builds the installer on a clean machine and makes a draft release.
Don't share an installer built on your own PC: the file holds your Windows user name in its paths.

`npx tauri build` writes the installer to `src-tauri/target/release/bundle/nsis/`. To update an
installed app, run the new installer: settings, keys and client files stay.

The updater code from OpenCluely is still there but off: `plugins.updater.endpoints` in
`tauri.conf.json` is empty. To use it, make your own key pair with `npx tauri signer generate`, replace
`pubkey`, and add your own endpoint. Never use the original project's, or an update would replace this
app with that one.

## Licences of what is linked

- OpenCluely: MIT (see `LICENSE`).
- TinyASR, code and models: Apache-2.0 since commit `ded454fb`, which `Cargo.toml` pins. **Earlier
  commits are GPL-3.0-or-later**, so do not move the pin back.
