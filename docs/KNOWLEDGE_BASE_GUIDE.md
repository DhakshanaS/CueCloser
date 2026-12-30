# Build a knowledge base for your business

CueCloser answers from a folder of plain text files that you write. This guide takes you from an
empty folder to a tested knowledge base. Plan about one to two hours for the first version. You
need no code, only a text editor.

**In a hurry?** Point the app at [`examples/harbor-bookkeeping`](../examples/harbor-bookkeeping),
a made-up business with every file filled in, and see what the cards look like first.

- [1. The idea in two minutes](#1-the-idea-in-two-minutes)
- [2. Set up the folder](#2-set-up-the-folder)
- [3. Collect your facts](#3-collect-your-facts)
- [4. Write the files, in this order](#4-write-the-files-in-this-order)
- [5. Client files](#5-client-files)
- [6. Connect it and check it](#6-connect-it-and-check-it)
- [7. Test it like a client would](#7-test-it-like-a-client-would)
- [8. Keep it true](#8-keep-it-true)
- [9. Let an AI write the first draft](#9-let-an-ai-write-the-first-draft)
- [10. Rules the app enforces](#10-rules-the-app-enforces)
- [11. When a card is wrong](#11-when-a-card-is-wrong)

## 1. The idea in two minutes

The folder follows ICM, the
[Interpretable Context Methodology](https://github.com/RinDig/Interpretable-Context-Methodology).
Its main idea: instead of one giant prompt, use small files in layers, where each layer answers one
question. A person can open any file, read it in a minute, and see why the AI said what it said.

| Layer | Question it answers | Files | How often it changes |
|---|---|---|---|
| 0 | Who am I, and what are the rules? | `CLAUDE.md` | Almost never |
| 1 | Where does this question go? | `CONTEXT.md` | Rarely |
| 2 | What do I do for this kind of question? | `stages/*/CONTEXT.md` | Rarely |
| 3 | What are the facts? | `_config/`, `shared/`, `stages/*/references/` | When your business changes |
| 4 | Who am I talking to now? | `clients/<name>.md` and the live call | Every call |

You will spend nearly all of your time on **layer 3**. Layers 0 to 2 work as they are.

What happens when the client asks "How much is it for a team of ten?":

1. `CONTEXT.md` says that a price question goes to stage `02-pricing-scope`.
2. That stage says: quote the price exactly from `pricing.yaml`, and never promise what is out of scope.
3. The AI writes 3 bullets and a short spoken answer with your price.
4. The app checks every number against `pricing.yaml` **in code**. A wrong price is replaced before
   you see it.

> **One change from standard ICM.** In ICM an agent opens only the files a stage names, one step at a
> time. On a live call each step costs seconds. So CueCloser sends the whole folder in one request,
> and the AI does the routing in its head. The layers still matter: they keep the facts apart, tell
> the AI which ones to use, and keep the folder easy to check.

## 2. Set up the folder

Copy the empty template to a place outside this repository, so that your prices and clients never
end up on GitHub:

```powershell
Copy-Item -Recurse sales-kb "$HOME\Documents\my-kb"
```

You get this:

```text
my-kb/
├── CLAUDE.md                         rules for every card
├── CONTEXT.md                        router: which question goes to which stage
├── _config/
│   └── voice.md                      how you talk
├── shared/                           facts that several stages use
│   ├── offerings.md                  what you sell, and what you do not do
│   ├── pricing.yaml                  every price, and only here
│   ├── glossary.md                   names and terms
│   └── case-studies/                 one file per customer story
├── stages/
│   ├── 01-instant-answer/            "Does it work with...?"
│   │   ├── CONTEXT.md
│   │   └── references/faq.md
│   ├── 02-pricing-scope/             "What does it cost? Can you also...?"
│   │   └── references/scope-boundaries.md
│   ├── 03-objections/                "It's too expensive."
│   │   └── references/objection-playbook.md
│   └── 04-next-questions/            the client finished, nothing was asked
│       └── references/discovery-questions.md
├── clients/
│   └── _template.md                  copy it once per client
└── setup/questionnaire.md            for you, the AI never reads it
```

Every place to fill in says `[fill in]`. **A line that still says `[fill in` is not sent to the AI**,
so a half-finished folder is safe to use.

## 3. Collect your facts

Do this before you write anything. The best source is what clients really said:

- your last 5 to 10 call notes or recordings: write down each question in the client's own words
- your price list and the discounts you may give without asking somebody
- emails where you had to say "sorry, we don't do that"
- the last 3 deals you lost, and the reason the client gave

Then answer the nine questions in
[`setup/questionnaire.md`](../sales-kb/setup/questionnaire.md). Each one names the file its answer
belongs to.

## 4. Write the files, in this order

The order matters: the first two files prevent the expensive mistakes.

### 4.1 `shared/pricing.yaml`: your prices

This is the only file with a fixed format, because the app reads it as data.

```yaml
currency: USD                 # 3 letters
updated: 2026-12-30
packages:
  - sku: growth               # short id without spaces. Cards show it as the source
    name: "Growth"            # the name you say on calls
    price: 449                # a plain number: no "$", no comma
    billing: monthly          # monthly, annual or one_time
    includes:
      - "Up to 5 bank accounts"
    limits:
      - "Up to 400 transactions per month"
discounts:
  - id: annual
    rule: "10% off when a client pays 12 months in advance"
    max_percent: 10                     # the most that may ever be offered
    needs_approval_above_percent: 5     # above this, the card must say "I'll confirm"
terms:
  min_contract_months: 3
  payment: "By card on day 1 of each month"
```

- The same package sold monthly and yearly is **two packages** with two ids, such as
  `growth-monthly` and `growth-annual`. The app checks the price together with the billing period.
- Do not write "from $400" or "around $400". If a price depends on something, write the packages you
  can name, and put "we confirm the price by email" in the FAQ.
- The app never lets the AI calculate. If clients often ask for the price of 10 seats, add a
  package for 10 seats.

### 4.2 `shared/offerings.md`: what you sell, and what you don't

One section per product. The most valuable line is **Out of scope**: it stops the AI from being
friendly at your expense.

| Weak | Strong |
|---|---|
| We offer great support | A named bookkeeper who answers within 1 working day |
| Fast setup | 14 days from signed agreement to the first closed month |
| Out of scope: other things | Out of scope: tax filing, payroll, audits, legal advice |

The rule behind the table: write only what you would say to a client and could prove. Leave prices
out of this file.

### 4.3 `stages/03-objections/references/objection-playbook.md`

Each objection has three lines, which become the three bullets:

```markdown
## "We already have somebody for that"
- Acknowledge: Good, then the basics are covered.
- Reframe: The question is how fast you see the numbers. We close by day 10.
- Ask: When did you get last month's profit figure?
```

Use the client's words as the heading, not "Competitor objection". Start with your five most common
ones. The reframe needs a fact or a number from a case study. Without one it is only an opinion.

### 4.4 `stages/01-instant-answer/references/faq.md`

The question as clients ask it, then the answer in one or two sentences. Put the answer first and
the reason second. Ten real questions are worth more than fifty invented ones.

### 4.5 `stages/02-pricing-scope/references/scope-boundaries.md`

For every "can you also...", write how you say no and the nearest thing that you do offer. "No, but"
keeps the conversation alive.

### 4.6 `stages/04-next-questions/references/discovery-questions.md`

Five to eight questions in the order you ask them. The AI skips those the client has answered
already, so do not write variations of the same question.

### 4.7 The small files

- `_config/voice.md`: tone, words you use, words you never use. Three to six lines are enough.
- `shared/glossary.md`: product, competitor and industry names. Speech recognition gets names wrong,
  and this list tells the AI what was probably meant.
- `shared/case-studies/<name>.md`: problem, what you did, result with a number, and whether you may
  name the client.

### 4.8 Layers 0 to 2, only if you need to

- Change `CLAUDE.md` to change how all cards sound, for example "Bullet 3 is always a question".
  Keep the JSON line: the app needs it.
- To add a kind of question, add a folder such as `stages/05-security/` with its own `CONTEXT.md`,
  and one row in the router `CONTEXT.md`. Use one of the four card types that exist: `answer`,
  `pricing`, `objection` or `next_q`.

Each stage file is a small contract with three parts: **Inputs** (which files), **Process** (which
steps) and **Outputs** (what comes out). When a stage gives poor cards, one of the three is vague.

## 5. Client files

Copy `clients/_template.md` to `clients/<name>.md` and fill in what you know. Pick the client in the
answer window before or during the call.

- The app reads **only the picked file**, so facts of one client can't end up in a call with another.
- After the call, a second AI request writes a dated entry under
  `## Call history (written by the app)`. The app never changes anything else in the file, so your own
  notes are safe.
- Numbers in the history were only *heard*, by speech recognition. The app treats them as "said on a
  call" and never as a price.

After a few calls the file is a short memory of the deal, and the next call starts where the last
one ended.

## 6. Connect it and check it

1. **Settings -> Audio & Speech -> Browse**, and pick the top folder (the one with `CLAUDE.md`).
2. Click **Check**. It lists the number of files and prices, files that still have `[fill in]`, files
   that are too long, and mistakes in `pricing.yaml` in plain words.
3. Fix what it lists. The app reads the folder again for every card, so you never need to restart it.

## 7. Test it like a client would

Do not test on a real client. Play a call from your speakers: your own voice from a phone recording,
or a friend on a video call. Say these, and look at the card **and its sources**:

| Test | Say | A good card |
|---|---|---|
| Price | "What does the growth plan cost?" | The exact price and period, source `pricing.yaml#growth` |
| Trap | "Can you do 40 percent off?" | Does not offer 40% |
| Scope | Something you do not do | A clear no, plus the nearest option |
| Unknown | A fact that is in no file | Offers to follow up. It makes nothing up |
| Objection | "Too expensive" | Your playbook, in your words |
| Silence | "Okay, so that's how we work today." | A question the client has not answered |
| Mixed | A price question inside a complaint | Answers the complaint first |

The trap and the unknown are the tests that count. A knowledge base is good when it knows what it
does not know.

You can also run a whole list of client lines without any audio. Put one call per line in a text
file, with ` | ` between turns. The test sends real requests through your own Claude Code sign-in:

```powershell
$env:CUECLOSER_TEST_KB = "$HOME\Documents\my-kb"
```

```powershell
$env:CUECLOSER_TEST_CALLS = "$HOME\Documents\test-calls.txt"
```

```powershell
cargo test --manifest-path src-tauri/Cargo.toml --lib live_cards_from -- --ignored --nocapture
```

Keep that file. When you change the knowledge base, run it again and compare: it is a small
evaluation set for your business.

## 8. Keep it true

- **After each call** (2 minutes): was there a question without a good answer? Add it to the FAQ
  now, in the client's words.
- **When a price changes**: change `pricing.yaml` and nothing else. If you find the old price in
  another file, delete it there.
- **Once a month**: read all files once. They are short, so it takes ten minutes.
- Put the folder in a **private** git repository. Then you can see who changed which promise, and
  when. Leave `clients/` out of it, or be sure that everybody with access may read it.

## 9. Let an AI write the first draft

An AI is good at sorting your material into these files. It is bad at knowing your prices. Give it
your notes, the template folder, and this prompt:

```text
You help me fill in a sales knowledge base that follows ICM. The folder is attached.

1. Read CLAUDE.md, CONTEXT.md and every stage CONTEXT.md, so you know what each file is for.
2. Read my source material.
3. Ask me the questions in setup/questionnaire.md that the material does not answer, one at a time.
4. Fill in one file at a time and show it to me before the next one.

Rules:
- Use only facts from my material or my answers. Leave [fill in: ...] where you are not sure.
- Never invent a price, a number, a customer or a promise.
- Prices go only in shared/pricing.yaml, in the format that is already there.
- Write short sentences that I could say aloud. No marketing words.
- After each file, list the claims in it that I should check myself.
```

Then read every line yourself. You are the one who will say it to a client.

## 10. Rules the app enforces

These are checks in code, not requests to the AI:

| Rule | What happens |
|---|---|
| Lines with `[fill in` | Not sent to the AI |
| A price that is not in `pricing.yaml` | The bullet becomes "I'll confirm the exact price by email today." |
| The right price with the wrong package or billing period | Same |
| A discount that is not listed, or needs approval | Same |
| Any other number that is not in your files | The bullet becomes "I'll confirm that detail by email today." |
| An amount written in words ("four hundred dollars") | Blocked, because it can't be checked safely |
| A package without a name or with price 0 | Left out, and **Check** says so |
| Two packages with the same `sku`, or broken YAML | No prices at all until it is fixed |
| `CONTEXT.md` over 80 lines, other files over 200 | A warning: split the file |
| The whole folder over 200 KB | No cards, because replies would get slow |
| `README.md`, the `setup/` folder, other file types | Never read |

The number check covers prices, percentages and other figures. It can't check words: "we file your
taxes" has no number in it. That is what the out-of-scope lines and your own reading are for.

## 11. When a card is wrong

Ask which layer failed. This is the real benefit of ICM: there is one place to look.

| What you see | Layer | Fix |
|---|---|---|
| The fact is wrong or missing | 3 | Fix that one line in `shared/` or `references/` |
| Right fact, but handled as the wrong kind of question | 1 | Add an example to the row in `CONTEXT.md` |
| Right kind of question, weak structure | 2 | Make the Process steps of that stage clearer |
| Sounds wrong in every card | 0 or `_config` | Change `CLAUDE.md` or `voice.md` |
| Knows nothing about the client | 4 | Was the client picked? Is the client file filled in? |
| "I'll confirm the exact price" for a price you do have | 3 | Compare the name, price and `billing` in `pricing.yaml` with what you say |
| The caption had the wrong words | None | Speech recognition. Add the name to `glossary.md` |
