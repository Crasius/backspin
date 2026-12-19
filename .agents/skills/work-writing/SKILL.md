---
name: work-writing
description: "Simplified English for agent text, the German report with a tick per requirement, design reasons and open-work issues. Use when you write a report, doc, comment, commit or issue."
---

# Writing

Every text an agent writes has one goal: the reader gets one meaning on the first pass. The word list is in [references/words.md](references/words.md).

## Scope
- Covered: code comments, commit messages, docs, rules, skills, agent prompts and reports. PR and merge request descriptions have their own skill, `git-mr-description`.
- Exempt: text the product shows to its users (written for its audience in the product language), quoted material and identifiers.

## Simplified English
- One word names one thing in the whole text. Why: a second word makes the reader look for a second thing.
- No word without a fact: no `simply`, `just`, `basically`, `robust`, `seamless`, `powerful`, `properly`.
- Common words ([references/words.md](references/words.md)), no idioms or metaphors, no more than three nouns in a row.
- An abbreviation appears in full the first time, with the short form in brackets.
- Active voice with a named actor, a simple tense, the verb kept: `decide`, not `make a decision`.
- `can` marks a possibility, `must` a requirement, `will` a future event. `may`, `might`, `should` and `would` carry no instruction.
- Instructions and rules state the outcome, not advice: no `prefer`, `consider` or `try to`.
- An instruction has 20 words or fewer, a description 25 or fewer. One instruction per sentence, with its articles.
- The condition comes before the action, a warning before what it warns about. More than three parallel items form a list.
- The reason stands next to a rule when it changes what the reader does. No emojis.

The chat with the maintainer is German, with the same sentence rules. Never address the maintainer by name.

## Report to the maintainer
Every task ends with a German report: facts and pointers, not a story. The evidence lives in the commit bodies; the report cites the hashes. An empty section is left out, "Anforderungen" never.

```
Anforderungen:
- [x] <requirement in the maintainer's words> → <commit>
- [ ] <requirement>: offen, <cause>, <next step> (issue)
- [-] <requirement>: entfällt, <reason>
Geprüft:
- <what you checked and how, in plain words> → <result> (<commit>)
Entschieden:
- <choice>: <one line>, offen für Veto
Bitte entscheiden:
- <question about permission, destruction or scope>: <options and what each changes>
Toolkit-Kandidat:
- <file>: <one-line change>, <why it is generic>
```

- Every requirement of the request gets one tick line, so nothing falls off silently.
- Every open requirement names its cause, not only its symptom, and has a GitLab issue.
- "Bitte entscheiden" holds only questions about permissions, destructive actions or scope; the agent decides the rest.
- Changed rules, skills and tools are named. Why: the maintainer wants to see the workflow improve.
- File names, IDs and commands stay verbatim; the rest is German.

## Design reasons
- A maintainer ruling or a vetoable choice that a later session would otherwise propose again is recorded where the code lives: the reason in the module's doc comment (`//!`), the change in the commit body.
- A ruling the maintainer gave in chat is recorded the same way.
- A changed choice is rewritten in place in the doc comment; the commit body names the old statement.
- A measurement lives in the test or script that makes it; the commit body quotes its numbers.

## Open work
- The GitLab project's issues are the complete list of open work, one issue per open requirement or maintainer action.
- The commit that closes an issue names it (`Closes #<n>`). An issue is never kept open when its work is done.

## Commit messages
- Subject in the imperative, 72 characters or fewer: "Add the retry limit to the import job".
- Body: what changed, why, and the evidence: the check result and what was exercised live.
- Trailer and git rules: `AGENTS.md`.

## Related
- Hub `work`; sibling `work-review` (findings).
