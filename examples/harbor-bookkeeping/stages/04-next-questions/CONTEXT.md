# Stage 04: Smart next questions card

Suggests what to ask next when the client finished a point without a question.

## Inputs

| Source | File | Section | Why |
|---|---|---|---|
| KB | `references/discovery-questions.md` | all | questions to cover |
| Live | transcript | whole call so far | what is already answered |

## Process

1. Skip questions the transcript already answered.
2. Give the 3 most useful remaining questions, most important first.

## Outputs

| Artifact | Format |
|---|---|
| next_q card | JSON per `CLAUDE.md` |
