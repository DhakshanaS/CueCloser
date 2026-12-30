# Sales knowledge base (ICM structure)

The copilot reads this folder to answer live client questions. It follows the
[Interpretable Context Methodology](https://github.com/RinDig/Interpretable-Context-Methodology):
plain markdown, loaded in layers, each file small enough for a person to check.

| Layer | File(s) | What it does |
|---|---|---|
| 0 | `CLAUDE.md` | Who the copilot is and the output rules. Always loaded. |
| 1 | `CONTEXT.md` | Routes a client turn to one of the four card types (stages). |
| 2 | `stages/*/CONTEXT.md` | What each card type does, which references it reads. |
| 3 | `_config/`, `shared/`, `stages/*/references/` | Your facts: offer, pricing, objections, questions. |
| 4 | `clients/<name>.md`, the live transcript | The client on this call. Only the picked file is read. |

## Fill it in (about an hour)

1. Answer `setup/questionnaire.md`.
2. Replace every `[fill in]` in `shared/` and `stages/*/references/`.
3. Put **every price in `shared/pricing.yaml`**, and only there. Cards show numbers from that
   file, never numbers the AI made up.
4. Add product names, SKUs and competitor names to `shared/glossary.md`, so the AI knows which one
   was meant when speech recognition gets a name wrong.

The full guide, with a filled-in example and tests to run, is
[docs/KNOWLEDGE_BASE_GUIDE.md](../docs/KNOWLEDGE_BASE_GUIDE.md).

## One file per client

1. Copy `clients/_template.md` to a new file such as `clients/acme.md` and fill in what you know.
   A line that still says `[fill in]` is ignored.
2. Before or during the call, pick the client in the answer window. Cards then use that file, and no other
   client's file.
3. When you stop listening, a separate AI request writes the notes of the call on top of the
   "Call history" section. The app never changes any other text in the file.

Client files hold personal details, and the picked one goes to your AI provider with every card.
Keep real ones out of a shared repository.

Limits (from ICM): `CONTEXT.md` files at most 80 lines, reference files at most 200 lines.
Split a longer file in two.
