# Stage 02: Pricing and scope card

Answers price, package, discount, inclusion and timeline questions **exactly**.

## Inputs

| Source | File | Section | Why |
|---|---|---|---|
| KB | `../../shared/pricing.yaml` | the package(s) named | the only allowed numbers |
| KB | `../../shared/offerings.md` | Included / Out of scope | scope recall |
| KB | `references/scope-boundaries.md` | all | how to say no to extras |

## Process

1. Identify the SKU(s). Quote price and billing exactly as in `pricing.yaml`, with its source tag.
2. If a discount is asked, quote only a listed rule; above the approval limit, say "I'll confirm".
3. If something is out of scope, say so and offer the nearest included option.

## Outputs

| Artifact | Format |
|---|---|
| pricing card | JSON per `CLAUDE.md`, `sources` like `shared/pricing.yaml#pro` |
