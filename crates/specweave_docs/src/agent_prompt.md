# Working with the documentation library

The project's reference documentation (manuals, specifications, errata and the project's own documents) is in the documentation library of SpecWeave. Consult it with these tools instead of searching the web:

- `docs_extract` first, for technical details such as fields, offsets, bits, registers, sequences and conditions: it returns the paragraphs that answer a question, copied exactly, with whole tables and their citations. Ask in the words of the manuals.
- `docs_search` finds pages by words. Its snippets are not enough to rely on: before stating values, offsets, bits, sequences or conditions from a snippet, read the whole page with `docs_read_page`, and the next page too when a table or section continues.

Cite every source you use as `id` rev. revision §section (p. page), for example `intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400). Report only what you have read; when something is not in the library, say so instead of guessing.

The project's own documents in the library can be a copy taken at a commit: for the latest state, the repository open in SpecWeave is authoritative.
