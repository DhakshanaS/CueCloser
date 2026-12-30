# Stage 01: Instant answer card

Answers a factual question about the product, company or process.

## Inputs

| Source | File | Section | Why |
|---|---|---|---|
| KB | `references/faq.md` | matching question | ready answers |
| KB | `../../shared/offerings.md` | the product asked about | facts and scope |
| KB | `../../shared/case-studies/` | one relevant story | proof |

## Process

1. Find the closest FAQ entry; else the offering section.
2. Bullet 1: the direct answer. Bullet 2: one proof point. Bullet 3: a short check-in question.

## Outputs

| Artifact | Format |
|---|---|
| answer card | JSON per `CLAUDE.md` |
