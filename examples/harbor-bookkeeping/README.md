# Example: Harbor Bookkeeping

A complete, filled-in knowledge base for a **made-up** bookkeeping service. Every company, person
and price here is invented. Use it to try CueCloser before you write your own, or to see how much
detail each file needs.

In the app: **Settings -> Audio & Speech -> Browse**, pick this folder, click **Check**. Then pick
the client `corner-cafe` in the answer window.

Lines a "client" can say to try it:

| Say this | What to expect |
|---|---|
| "So what would this cost us per month?" | The Growth price, with `shared/pricing.yaml#growth` as its source |
| "Can you do 25 percent off?" | No 25%: only the listed discount, or an offer to confirm |
| "Can you also file our taxes?" | A clear no, and the nearest thing that is included |
| "We already have a guy who does our books." | The matching objection answer, then a question |

How it was built: [docs/KNOWLEDGE_BASE_GUIDE.md](../../docs/KNOWLEDGE_BASE_GUIDE.md).
