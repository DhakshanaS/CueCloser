# Router (Layer 1)

Read the Client's last turn and pick ONE stage.

| If the client... | Stage | Card |
|---|---|---|
| asks about price, cost, discount, billing, budget, contract length | `stages/02-pricing-scope` | pricing |
| asks what is included, limits, timelines, deliverables, "can you also..." | `stages/02-pricing-scope` | pricing |
| pushes back: too expensive, not now, using a competitor, need to think, risk | `stages/03-objections` | objection |
| asks any other factual question about the product, company, process | `stages/01-instant-answer` | answer |
| finished a point and nothing was asked | `stages/04-next-questions` | next_q |

Always also load: `_config/voice.md` and `shared/glossary.md`.

If two stages fit, prefer: objections > pricing-scope > instant-answer.
