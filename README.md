<div align="center">

<img src="docs/images/logo.png" width="96" alt="CueCloser icon: a speech bubble with three lines" />

# CueCloser

**A live sales-call copilot that answers from your own knowledge base, and can't make up a price.**

Tauri v2 · Rust · Svelte 5 · on-device speech recognition · Windows 10/11

[How it works](#how-it-works) ·
[Design decisions](#design-decisions) ·
[Quick start](#quick-start) ·
[Build your knowledge base](docs/KNOWLEDGE_BASE_GUIDE.md) ·
[Architecture](docs/ARCHITECTURE.md)

<a href="https://cdn.jsdelivr.net/gh/DhakshanaS/CueCloser@5714653/docs/media/cuecloser-demo.mp4"><img src="docs/media/cuecloser-demo.webp" width="300" alt="CueCloser demo: a client asks for 25 percent off, one click brings up an answer card, and the price check replaces the wrong number" /></a>

**[▶ Watch with sound](https://cdn.jsdelivr.net/gh/DhakshanaS/CueCloser@5714653/docs/media/cuecloser-demo.mp4)** (29 seconds)

<sub>The app's real interface, showing the made-up example business. The video call and the "Generic AI" chat are drawn, and the wait for the answer is shortened.</sub>

</div>

---

A client asks "what does it cost, and can you also do X?" You have about two seconds before the
silence gets awkward. The answer exists, somewhere in your price list, your FAQ and your head.

CueCloser listens to both sides of the call on your PC. Click **Answer it** and a card appears:
three bullets to glance at, then the same answer in full sentences to read aloud. Every fact comes
from a folder of text files that you wrote, and every number is checked in code before you see it.

A real card, for the made-up business in
[`examples/harbor-bookkeeping`](examples/harbor-bookkeeping):

```text
Client   Can you do 25 percent off on the growth plan?

PRICING
  • Growth is USD 449 per month, billed monthly by card.
  • Discount is only 10% off, for 12 months paid in advance.
  • I'll confirm the exact price by email today.          <- replaced by the check

Read aloud
  The Growth package is USD 449 per month, billed by card on day 1. Our only discount is 10% off
  when you pay 12 months in advance. I'll confirm the exact price by email today. Would paying
  12 months upfront work for your budget?

Sources   shared/pricing.yaml#growth, #annual, #terms
Blocked   "25 is not in pricing.yaml"
```

The model had repeated the client's 25 in its third bullet. The knowledge base has no such discount, so
the app swapped the line before it reached the screen.

## The idea: three projects that solve each other's problem

I did not start from an empty folder. I looked for a strong existing piece for each part of the
problem, and picked three open source projects from three different worlds:

| Piece | What it is good at | What it lacks alone |
|---|---|---|
| [OpenCluely](https://github.com/TechyCSR/OpenCluely) | A light desktop overlay that captures mic and speaker sound separately | Knows nothing about your business. Built for interviews and coding |
| [TinyASR](https://github.com/dkaraush/tinyasr) | Streaming speech recognition in a 38 MB model, on a normal CPU, with end-of-turn detection | Gives words, not answers |
| [ICM](https://github.com/RinDig/Interpretable-Context-Methodology) | A way to structure context as small files in layers, so people can read and fix it | Made for step-by-step agent work, not for a live call |

Each one covers a gap of the others. The overlay gives two clean sound channels, so no model has to
guess who is speaking. TinyASR turns them into text without a cloud service or a bill per minute. ICM
gives the AI facts that a salesperson, not a developer, can keep up to date.

The work was in the joints between them: making an agent methodology fit into one fast request, making speech
recognition keep up on a busy laptop, and making it safe to read an AI's words to a paying client.

## How it works

```mermaid
flowchart LR
    subgraph PC["On your PC"]
        SPK["Speaker sound<br/>(Client)"] --> L1["TinyASR lane"]
        MIC["Microphone<br/>(Me)"] --> L2["TinyASR lane"]
        L1 --> T["Transcript<br/>of the whole call"]
        L2 --> T
        KB["ICM knowledge base<br/>+ one client file"] --> P["Prompt"]
        T -->|"Answer it"| P
        CHECK["Number check<br/>against pricing.yaml"] --> CARD["Reply card"]
        NOTES["Call notes in<br/>clients/name.md"] --> KB
    end
    P --> LLM["AI provider<br/>you choose"]
    LLM -->|"streamed JSON"| CHECK
    T -->|"call ends"| LLM2["Notes request"]
    LLM2 --> NOTES
```

1. **Hear.** Speaker sound is the client, the microphone is you. Each has its own recognition thread.
2. **Collect.** The client's words add up through every pause until you click **Answer it**.
3. **Ground.** The whole call, your knowledge base and one client file go out in a single request.
4. **Check.** Code compares each number in the reply with your files, and replaces what doesn't match.
5. **Remember.** When the call ends, a second request writes dated notes into the client's file, so
   the next call starts where this one stopped.

## Design decisions

The interesting part of applied AI is where the model stops and ordinary code begins. These are the
choices I would defend in a review.

**The model proposes, code decides.** A prompt that says "never invent a price" is a wish.
[`pricing.rs`](src-tauri/src/copilot/pricing.rs) reads every number in a reply and accepts a price only
if amount, currency, package and billing period match `pricing.yaml`. Otherwise the line becomes "I'll
confirm the exact price by email today", which is still something you can say. Amounts written as
words are blocked too, since they would slip past a check on digits.

**No vector database.** A small company's sales knowledge fits in the context window. Retrieval would
add a step that can silently miss the one line that matters. Instead the whole folder (at most 200 KB)
goes into the prompt as a stable prefix that providers can cache, and ICM's router becomes a decision
the model takes inside one request instead of an extra round trip.

**Two sound channels instead of speaker recognition.** Telling voices apart with a model is hard and
fails in ways you can't see. Windows already knows which sound came from the speakers and which from
the microphone.

**A button beat automation.** The first version answered by itself whenever the client paused. But
people pause in the middle of a thought, so a pause is a poor sign that it is your turn. Now the
words collect until you click. Automatic cards are still there as a setting, off by default.

**Show the first useful words first.** The model writes bullets before the long answer, and the app
reads them out of the unfinished JSON. You can start talking while the rest is still being written.

**Different trust for different text.** Your files are facts. What was heard on a call is only "said
on a call": it can never become a price, not even weeks later through the notes. The transcript is
marked as data and never as instructions, and the call notes can only be added in one place of a file.

**Memory is a text file.** What the app remembers about a client is Markdown that you can open,
correct or delete. No hidden profile.

### A bug worth telling

In early tests, words were cut apart and then whole pieces of speech went missing. A faster model
would not have helped. When Windows plays no sound, it sends no audio at all, so the app fills in silence to let a
turn end. But after a slow step, it took *its own delay* for silence and added even more audio to the
queue. Being late made it later. The fix was to tell "the source is quiet" apart from "I am behind".
A live-speed test with the real model now fails if any sound is skipped.

## What I measured

Small samples from one Windows PC. They show the order of size, and are not a benchmark.

| What | Result |
|---|---|
| Click to first bullets, Claude Haiku 5.5 | about 5 s usually, 1.3 to 7.3 s over 9 answers |
| Full spoken answer after the bullets | about 0.5 s later |
| Click to first bullets, Claude Sonnet 5.5 without thinking | 4.4 s, 1 answer |
| Speech model download | about 38 MB |
| Windows installer | about 7 MB |
| Automated tests | about 170 in Rust and 64 in the UI |

**Not measured yet:** word error rate on real calls and accents, and how often a card is really used.
Both need recordings that people agreed to. That is the next step, before any new feature.

## Quick start

**[Download CueCloser for Windows](https://github.com/DhakshanaS/CueCloser/releases/latest)** (about
7 MB), and run the `-setup.exe` file. The installer is not signed, so Windows may show a warning: choose
**More info -> Run anyway**. It is built on GitHub from the code you see here, and the release lists its
SHA-256 checksum.

You also need the example folder: [download the code as a ZIP](https://github.com/DhakshanaS/CueCloser/archive/refs/heads/main.zip)
and unpack it, or clone the repository.

<details>
<summary>Build it yourself instead</summary>

You need [Rust](https://rustup.rs) 1.92+, [Node.js](https://nodejs.org) 22+, and
[Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with
"Desktop development with C++".

```powershell
git clone https://github.com/DhakshanaS/CueCloser.git
```

```powershell
cd CueCloser; npm ci; npx tauri build
```

The installer is then in `src-tauri\target\release\bundle\nsis\`. To change the code, use
`npx tauri dev` instead.

</details>

Then, in the app:

1. **Settings -> AI Models**: add a key for one provider and click **Test**. Claude, Gemini, OpenAI,
   Groq, DeepSeek, OpenRouter, Claude Code or your own OpenAI-compatible server all work.
2. **Settings -> Audio & Speech**: download the speech model, and set the sound source to **Both**.
3. In the same place, **Browse** to `examples/harbor-bookkeeping` and click **Check**.
4. Press `Alt+R` to listen, play a video or join a test call, and click **Answer it**.

Then make it yours: **[Build a knowledge base for your business](docs/KNOWLEDGE_BASE_GUIDE.md)**.
It takes one to two hours, needs no code, and ends with tests that show whether it can be trusted.

| Shortcut | Action |
|---|---|
| `Alt+R` | Start or stop listening |
| `Ctrl+Shift+C` | Open the answer window |
| `Ctrl+Shift+V` | Hide or show the overlay |
| `Ctrl+Shift+S` / `Ctrl+Shift+A` | Ask about the screen, or a part of it |
| `Ctrl+Alt+Q` | Hide everything and clear the session |

## Privacy and fair use

- **Sound never leaves your PC.** The text of the call, your knowledge base and the picked client file
  go to the AI provider you chose. There is no server of mine, no account and no telemetry.
- API keys are kept in Windows Credential Manager. Requests are logged with provider, model, status
  and request id, never with the key or the text.
- The overlay is hidden from screen sharing, so that your notes are not on the client's screen. You can
  turn that off in **Settings -> Stealth & Keys**.
- **Tell people.** In many places you must inform the other side, or get their consent, before a call is
  transcribed. That is your responsibility. "I use an assistant that takes notes, is that okay?" is
  one sentence, and a good start for a relationship.
- Not meant for interviews, exams, or any place where such help is not allowed.

## Limits

- Tested on Windows 11 only. The macOS code from OpenCluely is still there, but I have not run it.
- The speech model knows English, Russian and Ukrainian. Names are its weak spot.
- The number check covers numbers. It can't catch a wrong promise made in words.

## Credits

CueCloser stands on other people's work:

- **[OpenCluely](https://github.com/TechyCSR/OpenCluely)** by TechyCSR (MIT). This is a fork: the
  overlay, sound capture, screen reading and provider code started there, and its history is kept here.
- **[TinyASR](https://github.com/dkaraush/tinyasr)** (Apache-2.0). Its models were trained mainly on
  YODAS v3 (CC BY 3.0).
- **[ICM](https://github.com/RinDig/Interpretable-Context-Methodology)** by RinDig (MIT), the
  structure of the knowledge base.
- [Silero VAD](https://github.com/snakers4/silero-vad) (MIT), which finds speech in sound.

What I added: the streaming recognition lanes and turn detection, the ICM loader, the price and number
check, reply cards, client files with call notes, and the knowledge base template, guide and example.
I built it with Claude Code as a coding partner. The product decisions, the hands-on testing
and the choice of what to combine are mine.

## Licence

[MIT](LICENSE)
