---
kind: specification
schema: 1
subject: <the device or subject, for example "USB xHCI command ring">
author: analyst
# The entries of the code libraries read, as id@commit (the first seven digits are enough).
sources: [<id>@<commit>]
# pending until the review; approved when the maintainer accepts it.
review: pending
reviewed_by: <role, date>
---

# <Subject>

## Scope

What this specification covers and what it leaves out.

## Sources

The manuals cited, with id, revision and section, and the entries in `sources`, with what was learnt from each.

## Behaviour

What the device or component does and what software must do, step by step, each step with its citation. Describe the behaviour, not the code that implements it: no code blocks.

## States and errors

The states, the events that move between them, the errors and how to recover.

## Special cases

Each special case, with the hardware, revision or condition it applies to and where it is known from. A case known only from the reference code says so.

## Open questions

What is not known yet, for the maintainer.
