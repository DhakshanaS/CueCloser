# Security

Please do not report security problems in a public issue. Use
[GitHub's private report form](https://github.com/DhakshanaS/CueCloser/security/advisories/new).

Things that matter most here:

- an API key, a prompt or a transcript in a log, file or request where it does not belong
- a file from `clients/` that reaches a call with another client
- text from a call or an AI reply that runs as code or HTML, or writes outside the call history of a
  client file
- a price or number that reaches a card although it is not in the knowledge base

Only the latest version on `main` gets fixes.
