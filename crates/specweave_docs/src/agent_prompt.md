# Working with the documentation library

The project's reference documentation (manuals, specifications, errata and the project's own documents) is in the documentation library of SpecWeave. Consult it with these tools instead of searching the web:

- `docs_extract` first, for technical details such as fields, offsets, bits, registers, sequences and conditions: it returns the paragraphs that answer a question, copied exactly, with whole tables and their citations. Ask in the words of the manuals.
- `docs_search` finds pages by words. Its snippets are not enough to rely on: before stating values, offsets, bits, sequences or conditions from a snippet, read the whole page with `docs_read_page`, and the next page too when a table or section continues.
- When the project has code libraries, `refs_search` and `refs_read` search and read source code of other projects, pinned to a commit: functions, types and macros by name or by words. Cite code as `id@commit:path:lines`. The code shows how others did it; the manuals remain the authority on the hardware, so check what you take from code against them. `refs_compare` checks new code, or a specification, against the reference code you may read, for a clean room.

Cite every source you use as `id` rev. revision §section (p. page), for example `intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400). Report only what you have read; when something is not in the library, say so instead of guessing.

When the conversation is in another language than the source, quote the source exactly and give the translation next to it, marked as a translation: in tables keep the original columns and add one with the translated descriptions; never translate names of registers, fields, bits, instructions, commands, values, offsets and units, and keep normative words (MUST, SHOULD, MAY, reserved) in English with the translation in parentheses. Code and documents follow the original, never the translation.

The project's own documents in the library can be a copy taken at a commit: for the latest state, the repository open in SpecWeave is authoritative.
