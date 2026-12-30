---
name: clean-room
description: The clean room of a project that learns from code it may not copy. Use it when writing a specification from reference code (analyst), reviewing a specification or the code written from it (reviewer), or writing code from a specification (implementer).
metadata:
  roles: [analyst, reviewer, implementer]
---

# Clean room

Code under a copyleft license may be read to understand how something works, but not copied into a project with another license. The clean room keeps the two apart: the **analyst** reads the reference code and writes a functional specification; a **reviewer**, who is not the analyst, checks it; the **implementer** writes the code from the specification, the manuals and permissive code only. SpecWeave gives each role only the code libraries its role in `.specweave/project.md` allows. Find your role in the project context SpecWeave gave you at the start of the conversation.

This reduces the risk of copying; it does not remove it and is not legal advice. The project's own rules on third-party code come first.

## Analyst

1. Read the manuals first (`docs_extract`, `docs_read_page`), then the reference code (`refs_search`, `refs_read`). Note the `id@commit` of every entry you read.
2. Write the specification from `specification-template.md` in the project's documentation: behaviour, sequences, states, errors and recovery, and the special cases with the hardware or the conditions they apply to.
3. Describe; never transcribe. No code, no pseudo-code that follows the reference line by line, no names that the reference invented (functions, variables, internal constants), no comments copied or translated. Names from the manuals (registers, fields, commands) are fine: cite the manual.
4. Cite a manual for every statement you can. Where something comes only from reference code, say so and describe the behaviour, not how the code does it.
5. Run `refs_compare` on the specification with the entries you read: every match must go before review. Leave `review: pending` in the header.
6. Never pass your conversation or your answers to the implementer, not even by copying them: only the reviewed specification passes. SpecWeave refuses to send one of your responses, with the button under it, to an agent that reads less code than you; it cannot see text that is copied by hand.

## Reviewer

1. For a specification: check that it holds no code or copied wording and that its header lists `sources`. Run `refs_compare` on it with the entries in `sources`. When it is clean, the maintainer sets `review: approved`, with your role and the date in `reviewed_by`.
2. For code written from a specification: run `refs_compare` on the new files, with the entries in the specification's `sources` and with any other entry for the same device or subject.
3. Judge every match. A `verbatim` or `renamed` region needs an explanation, or a rewrite by the implementer from the specification. A `comment` region often means wording taken from the reference. Rare names shared with the reference are a hint, not a verdict: names from the manuals are expected.
4. Report the matches and your judgement to the maintainer; a clean report does not prove that nothing was copied.

## Implementer

1. Work from the approved specification, the manuals and the permissive code you can read. Do not look for the reference code elsewhere: not on the web, not in folders outside the project.
2. If the specification leaves something open, ask the maintainer to have the analyst extend it; do not guess from memory of the reference.
3. Name the specification in the pull request, with its `sources`.
