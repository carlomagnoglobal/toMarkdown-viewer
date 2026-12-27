# Text analysis: what could be added

Report for a decision, 26 December 2026, based on version 0.6.7.

> **Decision, 27 December 2026:** build everything, with way 3 (all in groups, nothing removed). The rest of this report is as it was written before that.

## What was built

All proposals, with these differences:

| Proposal | Difference |
|---|---|
| A4, one window | Not done: with way 3, Document Statistics stays. It now counts in the same way, so both agree |
| B7, names and dates | Simple rules only. People, places and organizations are not told apart |
| C6, compare | A folder or tag is compared with the rest of the vault; a note, with the 30 notes most like it |
| C8, changes | Starts with the first analysis: there is nothing about earlier weeks except the dates of the files |
| D1 and D2 | Off until you allow them in a dialog. Settings can turn them off again |

**Speed:** the analysis of a vault of about 8,600 notes and 11,300 files took 9.8 to 11.2 seconds, and 9.8 to 10.4 with version 0.6.7 (about 14% more processor time), on a computer that was also busy with other work. With "Notes only" it took 1.3 seconds.

## Short answer

Yes, both sections can grow. Today they **count** (words, characters, tokens) but they do not say what the text is about, what is wrong with it, or where to look next.

I recommend this order:

1. **First, correct the counting** (A1 to A3). Every later number depends on it.
2. **Then add the four additions with the most value**: key terms (B1), clickable results (B2), a vault health tab (C1) and near-duplicate notes (C2).
3. **Decide on the rest after using those.** Topic maps and changes over time are possible, but cost more and may be used less.

All of this can run on the computer, without internet. Only D1 and D2 would send text out, and I suggest leaving them for later.

## What exists today

| Place | Shows |
|---|---|
| **Document**: Text Analysis | Summary, and full tables of words, characters and tokens |
| **Document**: Document Statistics | Reading ease, grade level, sentences, top 15 words |
| **Vault graph**: Text analysis | The same tables for all files (first 1,000 rows), and files by type |

The app also has these elsewhere, so they are **not** proposed as new: word, tag, property and token graphs; related notes; unlinked mentions; search by meaning; the task list; AI summary and tag suggestions.

## What a real vault shows

I measured a vault of 8,583 notes with a separate script that only reads. Its rules are simpler than the app's, so take the numbers as approximate.

| Finding | Value | What it suggests |
|---|---|---|
| "Words" counted by splitting at spaces | 3.85 million | |
| The same without code, links, properties, symbols and numbers | 3.10 million | About 20% of the "words" are not words (A1) |
| Most used words | and, the, or, a, not, is, to | The top of the table says little about the content (B1) |
| Language | 8,471 English, 85 Spanish, 27 too short to tell | Reading ease is wrong for some notes (A2) |
| Notes with no links in or out | 411 | Hard to find by browsing (C1) |
| Links to notes that do not exist | 385, to 232 targets | Can be listed and repaired (C1) |
| Exact copies of another note | 8 extra copies, in 5 groups | Few exact copies; similar ones were not measured (C2) |
| Long paragraphs found in more than one note | 547 | Repeated text is common (C2) |
| Notes under 50 words | 164 | Possible unfinished notes (C1) |

## Proposals

**Value** is my judgment. **Size** compares the work: *small* changes one or two places, *medium* adds a new part with its own tests, *large* needs a new method or stored data.

### A. Correct what is there

| | Proposal | Why | Value | Size |
|---|---|---|---|---|
| **A1** | Count **prose** apart from code, properties and links, and show both | Symbols such as `\|` and `-` count as words today | High | Small |
| **A2** | **Detect the language** and use a reading formula for it | The formula and the syllable count are made for English. Accented vowels are not counted, so Spanish results are wrong | High for Spanish notes | Medium |
| **A3** | Count **sentences** properly | Every period ends a sentence today: "0.6.7" counts as three. Code is included too | High | Small |
| **A4** | Join the two document windows into one, with tabs | Two similar commands show different word totals for the same note | Medium | Small |

A1 and A3 will change numbers you already know. The old total should stay visible next to the new one.

### B. For one document

| | Proposal | What you would see | Value | Size |
|---|---|---|---|---|
| **B1** | **Key terms** | Words and phrases typical of this note compared with the vault, instead of "the" and "and" | High | Medium |
| **B2** | **Clickable results** | Click a word to see each place it is used; filter, sort and save a table as CSV | High | Medium |
| **B3** | **Phrases** | Frequent groups of two and three words | Medium | Small |
| **B4** | **Structure** | Words and reading time per heading, skipped heading levels, very long sections | Medium | Small |
| **B5** | **Writing hints** | Longest sentences, repeated words, very long paragraphs, each with a link to its place | Medium | Medium |
| **B6** | **AI size** | Tokens per heading, and share of a context size you choose | Medium | Small |
| **B7** | **Names and dates** | People, places, dates and amounts in the text | Low: simple rules make many mistakes | Medium |

### C. For the whole vault

| | Proposal | What you would see | Value | Size |
|---|---|---|---|---|
| **C1** | **Vault health** | Broken and ambiguous links, unlinked notes, very short notes, notes without properties; click to open | High | Small: most of it is already computed but not shown |
| **C2** | **Similar notes** | Groups of notes that are nearly equal, and repeated paragraphs. It only reports, never deletes | High | Medium |
| **C3** | **Per folder and per note** | Words, tokens and size by folder; longest and shortest notes | High | Small |
| **C4** | **Choose what is analyzed** | Only a folder, a tag or notes, without code files | Medium | Small |
| **C5** | **Languages** | Notes by language; click to list them. Needs A2 | Medium | Small |
| **C6** | **Compare** | This note, folder or tag against the vault: what is typical, what is missing | Medium | Medium |
| **C7** | **Topic map** | A new graph with notes grouped by subject, each group named by its key terms. Needs B1 | High if it works well, but uncertain | Large |
| **C8** | **Changes over time** | Growth of words and notes per week | Medium | Large: it must store results, and starts empty |
| **C9** | **Color the graph** | Global graph colored by length, language or reading ease | Low to medium | Small after A2 |

### D. Would send text to an outside service

| | Proposal | Remark | Value | Size |
|---|---|---|---|---|
| **D1** | Exact Claude token count | Today it is an estimate. The exact count needs the API key and sends the note | Low | Small |
| **D2** | AI review of a note or of the topics | Costs money per use. For a whole vault, the cost could be high | Medium | Medium |

If you want these, they should be off by default and ask before the first use.

### Not recommended

- **Feelings in the text** (positive or negative): of little use for technical notes, and unreliable with simple methods.
- **Automatic category** (technical, legal, finance…): the library has it, but with only 12 English words per category.
- **Automatic deletion or merging** of similar notes: too easy to lose text.

## Current state and future state

The sketches show the idea, not the final design. "Future" means after stages 1 to 3 (see [Suggested stages](#suggested-stages)). The codes at the right point to the proposals above.

The numbers in the document sketches are **invented examples**. Those in the vault sketches come from the measured vault, and are approximate.

### One document: today

```text
┌─ Text analysis ──────────────────────────────────────────────────────┐
│ [Summary]  Words (812)  Characters (74)  Tokens (1,020)              │
├──────────────────────────────────────────────────────────────────────┤
│ Words            2,400      <- includes symbols, code and links      │
│ Distinct words     812                                               │
│ Characters      15,300                                               │
│ Spaces           2,310                                               │
│ OpenAI tokens    3,450                                               │
│ Claude tokens   ~3,600                                               │
└──────────────────────────────────────────────────────────────────────┘
```

```text
┌─ Document statistics (another window) ───────────────────────────────┐
│ (no tabs)                                                            │
├──────────────────────────────────────────────────────────────────────┤
│ Reading ease 48.2     <- English formula, whatever the language      │
│ Sentences 310         <- "0.6.7" counts as three                     │
│ Top words: a table of 15, not clickable                              │
└──────────────────────────────────────────────────────────────────────┘
```

### One document: future

```text
┌─ Text analysis ──────────────────────────────────────────────────────┐
│ [Summary]  Key terms  Words  Structure*  Characters and tokens       │
├──────────────────────────────────────────────────────────────────────┤
│ Language         Spanish                                      A2     │
│ Words            1,920 prose  +  480 code, links, symbols     A1     │
│ Sentences          118                                        A3     │
│ Reading ease     Spanish formula                              A2     │
│ Tokens           3,450 OpenAI, ~3,600 Claude                         │
├──────────────────────────────────────────────────────────────────────┤
│ Key terms: firewall, open port, access rule                   B1     │
│ Phrases:   "open port" 14, "access rule" 9                    B3     │
│ Click a word -> every place it is used        [Save as CSV]   B2     │
└──────────────────────────────────────────────────────────────────────┘
```

\* Structure (B4) belongs to stage 4.

### Whole vault: today

```text
┌─ Vault graph > Text analysis ────────────────────────────────────────┐
│ [Files]  Summary  Words  Characters  Tokens                          │
├──────────────────────────────────────────────────────────────────────┤
│ Type     Files   Share    Size                                       │
│ .md      8,583   75.6%    ...                                        │
├──────────────────────────────────────────────────────────────────────┤
│ Words:   1. and   2. the   3. or   4. a   5. not                     │
│ Nothing can be clicked. Problems are not shown.                      │
└──────────────────────────────────────────────────────────────────────┘
```

### Whole vault: future

```text
┌─ Vault graph > Text analysis ────────────────────────────────────────┐
│ [Summary]  Health  Content  Folders  Files  Characters and tokens    │
├──────────────────────────────────────────────────────────────────────┤
│ Analyze: (whole vault v)   [x] notes only                     C4     │
├──────────────────────────────────────────────────────────────────────┤
│ HEALTH                                                        C1     │
│   Broken links           385   > show                                │
│   Notes with no links    411   > show                                │
│   Under 50 words         164   > show                                │
│ CONTENT                                                              │
│   Key terms of the vault, without "the" and "and"             B1     │
│   Similar notes and repeated paragraphs        > compare      C2     │
│ FOLDERS                                                              │
│   Words, tokens and size; longest and shortest notes          C3     │
└──────────────────────────────────────────────────────────────────────┘
```

### Side by side

| Question | Today | Future | Code |
|---|---|---|---|
| How long is the text? | One total, with symbols and code | Prose apart from the rest | A1 |
| Is it easy to read? | Right only for English | Right for English and Spanish, "not available" for others | A2, A3 |
| What is it about? | Not answered | Key terms and phrases | B1, B3 |
| Where is this word used? | Not answered | Click it | B2 |
| What must I repair? | Not answered | Health tab, click to open | C1 |
| Do I have the same text twice? | Not answered | Groups of similar notes | C2 |
| Which folder is the largest? | Not answered | Table by folder | C3 |
| How many tokens for AI? | One total | The same; by heading in stage 4 | B6 |

### Keep, improve, discard, postpone

This is my suggestion. Write your own choice in the last column.

| Item | Exists today | Suggestion | Reason | Your choice |
|---|---|---|---|---|
| Files by type | Yes | **Keep** | Clear and correct | |
| Token totals | Yes | **Keep** | Useful for AI work | |
| Word, tag, property and token graphs | Yes | **Keep** | Not affected by this plan | |
| Word count | Yes | **Improve** (A1) | About 20% are not words | |
| Reading ease and sentences | Yes | **Improve** (A2, A3) | Wrong for Spanish and for versions, code and links | |
| Word tables | Yes | **Improve** (B1, B2, B3) | Common words hide the content; nothing can be clicked | |
| Whole-vault view | Yes | **Improve** (C1 to C4) | It counts, but does not show what to do | |
| Characters and tokens tabs | Yes | **Improve**: join in one | Rarely needed apart; makes room for new tabs | |
| Document Statistics as its own window | Yes | **Discard** the window, keep its content (A4) | Two windows give different totals | |
| "Spaces" row | Yes | **Discard** | I see no decision that depends on it | |
| Feelings, automatic category, automatic merging | No | **Discard** | Unreliable, or text could be lost | |
| Structure, writing hints, tokens by heading | No | **Postpone** to stage 4 (B4, B5, B6) | Useful, but not urgent | |
| Languages list, graph colors | No | **Postpone** to stage 4 (C5, C9) | Need A2 first | |
| Names and dates, comparison, topic map, changes over time | No | **Postpone** to stage 5 (B7, C6, C7, C8) | Costly or uncertain | |
| Exact Claude count, AI review | No | **Postpone** to stage 5 (D1, D2) | Send text to an outside service | |

## If nothing is removed

Here every proposal is added and everything that exists stays, including the "Spaces" row and the separate Document Statistics window. So A4 (join the two windows) is left out. A `+` marks what is new. Numbers for the document are invented examples.

### One document

```text
┌─ Text analysis ────────────────────────────────────────────────────────────┐
│ [Summary]  Words  Characters  Tokens                                       │
│ +Key terms  +Phrases  +Structure  +Writing hints  +AI size  +Names, dates  │
├────────────────────────────────────────────────────────────────────────────┤
│ Words              2,400                                                   │
│ + Prose            1,920                                         A1        │
│ + Code, links...     480                                         A1        │
│ Distinct words       812                                                   │
│ Characters        15,300                                                   │
│ Spaces             2,310                                                   │
│ OpenAI tokens      3,450                                                   │
│ Claude tokens     ~3,600     + [Exact count: sends the note]     D1        │
│ + Language       Spanish                                         A2        │
│ + [AI review: sends the note]                                    D2        │
├────────────────────────────────────────────────────────────────────────────┤
│ In every table:  + Filter  + Sort  + Save as CSV  + click a word  B2       │
└────────────────────────────────────────────────────────────────────────────┘
```

```text
┌─ Document statistics (still its own window) ───────────────────────────────┐
│ Reading ease, grade level, sentences, top 15 words                         │
│ + Formula for the language of the note                           A2        │
│ + Sentences without code and version numbers                     A3        │
└────────────────────────────────────────────────────────────────────────────┘
```

### Whole vault

```text
┌─ Vault graph ──────────────────────────────────────────────────────────────┐
│ Global  Current  Word  Tags  Properties  Tokens  +Topics  [Text analysis]  │
│ + Global graph, color by: length, language, reading ease         C9        │
├────────────────────────────────────────────────────────────────────────────┤
│ [Files]  Summary  Words  Characters  Tokens                                │
│ +Health  +Similar  +Folders  +Key terms  +Phrases  +Languages              │
│ +Compare  +Changes                                                         │
├────────────────────────────────────────────────────────────────────────────┤
│ + Analyze: (whole vault v)   [ ] notes only                      C4        │
├────────────────────────────────────────────────────────────────────────────┤
│ Files, Summary, Words, Characters, Tokens: the same as today               │
│ + Health      broken links, unlinked and very short notes        C1        │
│ + Similar     nearly equal notes, repeated paragraphs            C2        │
│ + Folders     words, tokens and size; longest, shortest notes    C3        │
│ + Key terms   and phrases of the whole vault                 B1, B3        │
│ + Languages   notes by language                                  C5        │
│ + Compare     a note, folder or tag against the vault            C6        │
│ + Changes     words and notes per week                           C8        │
│ + Topics      a new graph, notes grouped by subject              C7        │
└────────────────────────────────────────────────────────────────────────────┘
```

### The same, but in groups

One row of groups, and the tabs of the chosen group below it. Nothing is lost, and only a few tabs show at once.

```text
┌─ Text analysis of one document, in groups ─────────────────────────────────┐
│ [Overview]   Content   Writing   Tokens                                    │
├────────────────────────────────────────────────────────────────────────────┤
│ Overview   Summary . +Structure                                            │
│ Content    Words . Characters . +Key terms . +Phrases . +Names, dates      │
│ Writing    +Writing hints                                                  │
│ Tokens     Tokens . +AI size                                               │
└────────────────────────────────────────────────────────────────────────────┘
```

```text
┌─ Text analysis of the whole vault, in groups ──────────────────────────────┐
│ [Overview]   Health   Content   Tokens                                     │
├────────────────────────────────────────────────────────────────────────────┤
│ Overview   Summary . Files . +Folders . +Languages . +Changes              │
│ Health     +Problems . +Similar                                            │
│ Content    Words . Characters . +Key terms . +Phrases . +Compare           │
│ Tokens     Tokens                                                          │
└────────────────────────────────────────────────────────────────────────────┘
```

### The three ways compared

| | Today | 1. My suggestion | 2. Add all, remove nothing | 3. Add all, in groups |
|---|---|---|---|---|
| Tabs for one document | 4 | 5 | 10 | 4 groups, 10 tabs in them |
| Tabs for the whole vault | 5 | 6 | 13 | 4 groups, 13 tabs in them |
| Windows for one document | 2 | 1 | 2 | 2 |
| Existing things removed | | The second window and the "Spaces" row | None | None |
| Work | | Stages 1 to 3 (and 4 for Structure) | All stages | All stages, plus the groups |
| Advantage | | Simple, and quick to be useful | You find everything where it is today | Complete and still tidy |
| Disadvantage | | You must get used to small changes | Crowded: two or three rows of tabs, and two windows with different totals | One more click to reach some tables |

**If you do not want to remove anything, I recommend way 3.** It can also be built stage by stage: the groups first, then each new tab in its place. You do not have to accept all the proposals to use it.

## Risks

- **Speed.** I have not timed the vault analysis for this report. It should be measured before and after each step. Comparing all notes with each other (C7) is the most demanding part.
- **Memory.** Phrases (B3) produce far more rows than words. For a vault, rare ones must be dropped.
- **Too many tabs.** The vault view has five tabs already. New ones should replace or join old ones where possible: characters and tokens could share one.
- **Languages.** Lists of common words are needed for each language. I suggest English and Spanish first, and "not available" for others instead of a wrong number.

## Suggested stages

Each stage is useful alone, so you can stop after any of them.

| Stage | Contains | Result |
|---|---|---|
| **1. Trust the numbers** | A1, A2, A3, A4 | Correct counts, in one window |
| **2. Find problems** | C1, C3, C4 | The vault view tells you what to repair |
| **3. Understand the content** | B1, B2, B3, C2 | Key terms, clickable tables, similar notes |
| **4. Refine** | B4, B5, B6, C5, C9 | Help for writing and for AI use |
| **5. Decide later** | B7, C6, C7, C8, D1, D2 | Only if the earlier stages show a need |

## Your decision

Fill in the last column of [Keep, improve, discard, postpone](#keep-improve-discard-postpone), or just tick the stages you want:

- [ ] Stage 1: trust the numbers
- [ ] Stage 2: find problems
- [ ] Stage 3: understand the content
- [ ] Stage 4: refine
- [ ] Stage 5: discuss again later

Questions that change the work:

1. **Languages**: are English and Spanish enough?
2. **Main use**: is it more for *writing* better notes, for *keeping the vault in order*, or for *preparing text for AI*? This decides whether stage 2, 3 or 4 comes first.
3. **Outside services**: should analysis always stay on the computer, or may D1 and D2 exist as options?
4. **Interface**: way 1 (my suggestion), 2 (add all) or 3 (add all, in groups)?

## Where the code is

For whoever does the work:

- Document: `text_metrics` and `doc_stats` in `src/main.rs`; `showTextMetrics` and `showDocStats` in `ui/index.html`.
- Vault: `src/vault_metrics.rs`; `loadVaultMetrics` in `ui/index.html`.
- Usable parts of the library `to_markdown_mcp`: `vault_index` (C1), `simhash` and `group_near_duplicates` (C2), `tf_idf` (B1), `build_outline` (B4), `detect_language` (A2, basic), `extract_entities` (B7, basic).
