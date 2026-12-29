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
| 4 | the live transcript | Changes every call; never stored here. |

## Fill it in (about an hour)

1. Answer `setup/questionnaire.md`.
2. Replace every `[fill in]` in `shared/` and `stages/*/references/`.
3. Put **every price in `shared/pricing.yaml`**, and only there. Cards show numbers from that
   file, never numbers the AI made up.
4. Add product names, SKUs and competitor names to `shared/glossary.md`. They also help speech
   recognition hear them correctly.

Limits (from ICM): `CONTEXT.md` files at most 80 lines, reference files at most 200 lines.
Split a longer file in two.
