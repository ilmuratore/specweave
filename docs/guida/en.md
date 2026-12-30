# SpecWeave guide

Versione italiana: [it.md](it.md).

This guide explains how to install SpecWeave, prepare the documentation library and work with the AI agents. Read it in order the first time. After that, each section stands on its own.

**Contents**

1. [What SpecWeave is](#1-what-specweave-is)
2. [Installation](#2-installation)
3. [First run in five minutes](#3-first-run-in-five-minutes)
4. [The library](#4-the-library)
5. [The Docs panel and the PDF reader](#5-the-docs-panel-and-the-pdf-reader)
6. [Local models: search by meaning](#6-local-models-search-by-meaning)
7. [The agents](#7-the-agents)
8. [Project file: agent roles](#8-project-file-agent-roles)
9. [Skills](#9-skills)
10. [Reference code](#10-reference-code)
11. [Clean room](#11-clean-room)
12. [Plugins](#12-plugins)
13. [Translation next to the original](#13-translation-next-to-the-original)
14. [Updates](#14-updates)
15. [Folders, logs and privacy](#15-folders-logs-and-privacy)
16. [Common problems](#16-common-problems)
17. [Command summary](#17-command-summary)
18. [License](#18-license)

---

## 1. What SpecWeave is

SpecWeave is a development environment that runs on your computer. It brings three things into one window:

- **a full code editor**, with Git, a terminal and language servers for the most common languages. It is built on [Zed](https://github.com/zed-industries/zed);
- **a technical documentation library**: the manuals, specifications and documents of your project, indexed and searchable;
- **two AI agents**, Claude Agent and Codex, that can read that library.

The third is what matters most. Say you ask an agent what a register or a field of a specification means. The agent does not search the web and does not answer from memory. It uses SpecWeave's tools to **find the right paragraphs in your documents and quote them word for word**, with the document name, revision, section and page. So you can always check where each value comes from.

**The local AI never writes text.** SpecWeave can run small models on your graphics card, but they only *find* and *order* paragraphs. The text in a citation is always copied from the documents, never reworded.

**Who it is for.** SpecWeave was born to develop the Torven operating system, and it works for any project with documents to follow: firmware, drivers, protocols, regulations, internal standards.

**Interface language.** Menus and buttons are in English. The agents answer in the language you write in.

## 2. Installation

### Windows (10 and 11, x64)

1. Open the [latest release](https://github.com/ilmuratore/specweave/releases/latest) page and download `SpecWeave-x86_64.exe`.
2. Run it. The installer speaks five languages (English, Italian, German, French, Spanish) and uses the system one.
3. The installer is **not signed**, so Windows may show "Windows protected your PC" or "unknown publisher". Choose **More info → Run anyway**.
4. Follow the steps and start SpecWeave at the end.

The installer contains everything the library needs, including PDFium, the engine that reads PDFs. The local models are optional and are downloaded later, from inside SpecWeave (section 6).

**Uninstall:** go to **Settings → Apps → Installed apps → SpecWeave → Uninstall**. Settings, index and models stay in the folders of section 15: delete them by hand if you want.

SpecWeave uses its own folders and names. If you also have Zed installed, the two programs do not interfere.

### Linux (x86_64)

From the [latest release](https://github.com/ilmuratore/specweave/releases/latest) page, download the package for your distribution:

| Distribution | File | Installation |
|---|---|---|
| Debian, Ubuntu, Linux Mint, Pop!_OS | `specweave_<version>-1_amd64.deb` | `sudo apt install ./specweave_<version>-1_amd64.deb` |
| Fedora, RHEL, Rocky, Alma | `specweave-<version>-1.x86_64.rpm` | `sudo dnf install ./specweave-<version>-1.x86_64.rpm` |
| openSUSE | `specweave-<version>-1.x86_64.rpm` | `sudo zypper install --allow-unsigned-rpm ./specweave-<version>-1.x86_64.rpm` |
| All the others (Arch, …) | `specweave-linux-x86_64.tar.gz` | see below |

With `.deb` and `.rpm`:
- SpecWeave is installed in `/opt/specweave`;
- the `specweave` command is available in the terminal;
- the entry appears in the applications menu.

The `.rpm` is not signed: `dnf` installs it and only shows a warning about the OpenPGP checks, while on recent Fedora releases `rpm -i` on its own refuses it ("no signature"). So use `dnf` or `zypper`, as in the table.

To uninstall: `sudo apt remove specweave` or `sudo dnf remove specweave` (`sudo zypper remove specweave` on openSUSE).

**With the `.tar.gz`** SpecWeave is installed in your home folder, without administrator rights. The repository's install script does it all:

```bash
curl -fsSLO https://raw.githubusercontent.com/ilmuratore/specweave/main/script/install.sh
SPECWEAVE_BUNDLE_PATH=./specweave-linux-x86_64.tar.gz sh install.sh
```

The script extracts SpecWeave into `~/.local/specweave.app`, creates the `~/.local/bin/specweave` command and adds the menu entry. If system libraries are missing, it lists them. To uninstall: `rm -rf ~/.local/specweave.app ~/.local/bin/specweave ~/.local/share/applications/io.github.ilmuratore.SpecWeave.desktop`.

**Requirements:**
- a distribution with glibc 2.31 or later: Debian 11+ (Debian 11 has been out of support since 2026), Ubuntu 20.04+, Fedora 32+, RHEL/Rocky/Alma 9, openSUSE Leap 15, Arch;
- a graphics card with a **Vulkan** driver: SpecWeave's interface uses it to draw. On Debian and Ubuntu the `mesa-vulkan-drivers` package covers AMD and Intel cards; NVIDIA needs the proprietary driver;
- the **local models** (section 6) need Ubuntu 22.04, Debian 12 or a newer distribution: llama.cpp for Linux does not run on older ones. The rest of SpecWeave does.

**Updates:** with the `.tar.gz` SpecWeave updates itself, as on Windows. With `.deb` and `.rpm` the files belong to the system: to update, download the new package and install it with the same command (section 14).

### From source

See "Building from source" in the [README](../../README.md#building-from-source). Mind the memory: release builds use a lot of it.
- On machines with many cores, limit the parallel compilers, for example with `CARGO_BUILD_JOBS=4`.
- On Windows, also keep the page file enabled, even with plenty of RAM.

## 3. First run in five minutes

This is the shortest way to see SpecWeave at work. The details are in the following sections.

1. **Prepare the library folder:** put a few PDFs in it, plus a `catalog.json` file that lists them (the format is in [section 4](#4-the-library)).
2. **Open the Docs panel:** from its button in the status bar, or from the **View → Documentation Panel** menu. Press **Choose the documentation library…** and pick the folder.
3. **Wait for the indexing.** The panel shows `Indexing 3/12 · document-name`. The first time, with large manuals, it takes a few minutes. After that, only changed documents are redone.
4. **Try a search** in the "Search the documentation…" field and open a result: the PDF opens in the built-in reader, at the right page.
5. **(Optional) Download the local models** with the `docs: download models` command, to search by meaning too.
6. **Open an agent.** In the agent panel, choose Claude Agent or Codex, sign in with your account and ask something about your documents. For example: *"What does the manual say about bit 0 of the control register? Quote the paragraph."*

All commands are in the **command palette**: press `Ctrl+Shift+P` and type part of the name, for example `docs`.

## 4. The library

The library is an ordinary folder on disk. SpecWeave reads it, builds an index and offers it to the agents. Your files are never changed.

### Layout

```text
library/
├── catalog.json            list of the PDFs (required)
├── intel/sdm/manual.pdf    the PDFs, in any subfolders
├── uefi/spec.pdf
├── project/                mirror of the project documentation (optional)
│   ├── SOURCE.json
│   └── docs/…/*.md
└── skills/                 agent skills (optional, section 9)
    └── review/SKILL.md
```

Only `catalog.json` and the PDFs are required. Add the other two parts when you need them.

### The catalog: `catalog.json`

The catalog tells SpecWeave which PDFs belong to the library and what to call them in citations. PDFs that are not in the catalog are ignored.

```json
{
  "schema": 1,
  "documents": [
    {
      "id": "intel-sdm-vol3a",
      "title": "Intel 64 and IA-32 Architectures Software Developer's Manual, Volume 3A",
      "revision": "093",
      "path": "intel/sdm/253668-093-sdm-vol-3a.pdf",
      "sha256": "3f5c…",
      "vendor": "Intel",
      "set": "sdm",
      "kind": "architecture-manual",
      "relevance": "core"
    }
  ]
}
```

| Field | Required | What it is for |
|---|---|---|
| `schema` | yes | Format version, always `1` today |
| `id` | yes | Short, unique name of the document. It appears in citations, so make it readable |
| `title` | yes | Full title |
| `revision` | yes | Revision or version of the document, for example `093` or `2.10`. It appears in citations |
| `path` | yes | Path of the PDF, relative to the library folder, with `/` as separator |
| `sha256` | yes | SHA-256 fingerprint of the file: it guarantees the PDF is exactly the one declared |
| `vendor`, `set`, `kind`, `relevance` | no | Free labels the panel uses as filters: for example maker, series, document type, importance |

**Computing the SHA-256:**

- Windows (PowerShell): `Get-FileHash -Algorithm SHA256 .\intel\sdm\manual.pdf`
- Linux: `sha256sum intel/sdm/manual.pdf`

SpecWeave **does not index** a document in three cases:
- the file is missing;
- its SHA-256 differs from the catalog;
- it is only a Git LFS "pointer", without the real content.

The panel then shows the line "N documents not indexed": click it to see the reason for each document.

### The mirror of the project documentation

Besides PDFs, the library can hold **one** copy of the project's Markdown documentation: architecture decisions, internal specifications, rules. This lets the agents cite those documents too, with the exact revision.

The mirror is a folder with a `SOURCE.json` file and the Markdown documents under `docs/`:

```json
{ "repository": "owner/project", "commit": "b751f918c5aa…", "date": "2026-12-24" }
```

- **Project name:** taken from `repository`, that is the part after `/`. If it is missing, the folder name is used.
- **Revision:** the commit, shortened in citations. For example `` `docs/adr/ADR-9101.md` §Decision (project b751f91) ``.
- **Filters:** in the panel these documents have the project name as vendor and `project-doc` as kind, so you can filter them.
- **Updating:** copy the files again and change `commit` in `SOURCE.json`. At the next indexing SpecWeave redoes only what changed.

### Choosing the library

- the first time, from the Docs panel with **Choose the documentation library…**;
- to change it, with the `docs: set library` command;
- or by writing the path in the settings file, which opens with the `zed: open settings file` command:

```json
{
  "specweave": {
    "docs": {
      "library": "D:\\docs-library"
    }
  }
}
```

The same group has three more settings:
- `button`: shows or hides the panel button in the status bar;
- `dock`: where the panel sits, `"left"`, `"right"` or `"bottom"`;
- `default_width`: width of the panel, in pixels.

### Indexing

- **When it starts:** by itself, when you choose the library and every time SpecWeave starts.
- **It is incremental:** documents already indexed and unchanged are not redone.
- **It does not block the editor:** it works in the background, on a separate thread, and meanwhile you can keep using the editor.
- **How to stop it:** with the **×** next to the progress, or with `docs: cancel indexing`. The index stays partial, and next time the work resumes from there.
- **How to run it by hand:** with `docs: reindex` or the **Update index** button, for example after adding PDFs to the catalog.

## 5. The Docs panel and the PDF reader

### The panel

The Docs panel opens from its button in the status bar, from the **View → Documentation Panel** menu or with the `docs: toggle focus` command. At the top it shows the state of the library: number of documents and pages, indexing progress, any problems.

- **Search:** type in the "Search the documentation…" field. It is a full-text search, by words, across all documents.
- **Filters:** four menus (Vendor, Set, Kind, Relevance) narrow the results using the catalog labels. "Any …" removes the filter.
- **Results:** each one shows document, page and an excerpt. One click opens the document at the right spot. The button next to it copies the citation.

### The PDF reader

PDFs open in an editor tab, like code files. The bar at the top has:

- **Bookmarks**: the PDF's outline, to jump to a chapter;
- **previous and next page**, and **zoom** in and out;
- **Copy Citation**: copies the citation of the page, for example `intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400), ready to paste into a comment or a message;
- **Translate**: asks an agent to translate the page (section 13). The same menu is also on the right click on the page.

The Markdown documents of the mirror, instead, open as ordinary Markdown files.

## 6. Local models: search by meaning

Without models, SpecWeave finds paragraphs **by words**: it works well when you use the same terms as the manual. With the local models it also finds them **by meaning**. You can ask in Italian about manuals in English, or use words different from the text.

### Downloading them

Run `docs: download models`. SpecWeave downloads about **1.3 GB**:

- **llama.cpp**, the engine that runs the models on the graphics card through Vulkan;
- **Qwen3-Embedding-0.6B**, which turns each paragraph into a vector of numbers for search by meaning;
- **Qwen3-Reranker-0.6B**, which reorders the paragraphs found, from most to least relevant.

Each file is checked against its SHA-256 before use. The download happens once.

### What happens next

SpecWeave computes, in the background, the vectors of all paragraphs of the library. The panel shows "Preparing the search by meaning: N of M paragraphs". On a recent graphics card it does about 500 paragraphs per second. You can stop it with the **×**: it resumes from there at the next indexing.

From then on the agents' `docs_extract` tool searches in two ways, by words and by meaning, and hands the candidates to the reranker. You do not have to do anything different: the agents' answers just become more precise.

**Remember:** the local models never write text. They pick and order paragraphs, which stay copied 1:1 from the documents.

## 7. The agents

### Opening an agent

Open the agent panel, from its button in the status bar or with the `agent: toggle focus` command, and start a new conversation with **Claude Agent** or **Codex**. The first time, each agent asks you to sign in with your account: follow the instructions on screen. SpecWeave does not see or store your credentials.

### How the agents use the library

SpecWeave registers by itself, for both agents, the `specweave-docs` server. It is an MCP server, a standard way to give tools to an agent. There are three tools:

| Tool | What it returns | When the agent uses it |
|---|---|---|
| `docs_extract` | The paragraphs that answer a question, copied 1:1, with whole tables and a citation for each | Almost always: it is the main tool |
| `docs_search` | A list of pages that contain some words | To get oriented or look up a precise term |
| `docs_read_page` | The text of a whole page | When the context around a paragraph is needed |

The server also offers the **rules for using the library**, as an MCP prompt named `library`. In agents that support MCP prompts it shows up as a slash command. For the others, `docs: copy agent prompt` copies the same rules to the clipboard: paste them at the start of the conversation.

### Asking good questions

- Ask for the citation explicitly: *"Quote the paragraph of the manual"*.
- If you know which document it is, name it: *"In the UEFI specification, what is the field called…"*.
- For numeric values (addresses, bits, timings), ask for the table: `docs_extract` returns it whole.
- If the answer does not convince you, open the citation in the reader and check the page. That is exactly what citations are for.

### Handing work from one agent to the other

It often pays to have the two agents work together: one writes the code, the other reviews it. SpecWeave makes the hand-off one click.

- **Under every response** there is the **Send This Response to Another Agent** button. A small "Send to…" window opens: choose the agent, and the text goes to its **latest conversation**, reopened if it was closed.
- **From an editor**, the `project: send to agent` command sends the selected text. If nothing is selected, it sends the clipboard.
- The message **is not sent by itself**: it lands in the input field, so you can add a line before sending it.
- `project: new agent conversation` instead opens a **new conversation** with an agent, with the project context (section 8).

## 8. Project file: agent roles

A project can tell SpecWeave which agent does what, with which model and which reasoning level. This takes the `.specweave/project.md` file at the root of the repository.

```markdown
---
schema: 1
name: Project
library: library-name
roles:
  reviewer:
    agent: claude-acp
    model: opus-5.5
    effort: medium
  implementer:
    agent: codex-acp
    model: 6.2-sol
    effort: high
---

The project rules are in `docs/RULES.md`; the state of the work in `docs/STATE.md`.
Read the rules first, then the state.
```

The file has two parts: at the top a YAML header between two `---` lines, below it free Markdown text.

| Field | What it is for |
|---|---|
| `schema` | Format version: `1`, or `2` for code libraries and plugins (sections 10 and 12) |
| `name` | Project name, shown to the agents |
| `library` | Name of the project's documentation library, passed on to the agents (optional) |
| `roles` | The roles. Each role name is free: `reviewer`, `implementer`, `tester`… |
| `agent` | `claude-acp` for Claude Agent, `codex-acp` for Codex |
| `model`, `effort` | Model and reasoning level, among those the agent offers (optional) |

**Rule:** each agent can have only one role. If the file has an error, for example the header is missing, a role has no agent or an agent has two roles, SpecWeave reports it with a notification that explains the problem.

**What the file is for:** the first conversation with an agent gets a summary of the project as an attachment. The summary tells the agent who it is ("you are the reviewer of this project"), who it works with and which library to use, and then carries the free text of the file. So every agent starts out knowing where the rules are and what to read first.

SpecWeave reads the file, not the agents: there is no need for files meant for one specific agent, such as `AGENTS.md` or `CLAUDE.md`.

## 9. Skills

**Skills** are reusable instructions for the agents: a review checklist, the commit rules, how to verify a source. They follow the open *Agent Skills* standard: each skill is a folder with a `SKILL.md` file.

### Where they go

Skills go in the `skills/` folder of the library. This way they travel with the project's documentation and are the same for everyone.

```markdown
---
name: review
description: Review checklist for a change. Use it when asked to review code.
metadata:
  roles: [reviewer]
---

1. Read the description of the change.
2. Check that every value taken from the manuals has its citation.
3. …
```

- `name` and `description` are required by the standard. The agent reads the description to decide when to use the skill, so say *when* to use it.
- `metadata.roles` is SpecWeave's addition: the list of roles from the project file that the skill is meant for. A skill without roles is not installed.

### How they reach the agents

SpecWeave copies each skill into the folder that the agent of that role reads:

- Claude Agent: `~/.claude/skills` (on Windows `%USERPROFILE%\.claude\skills`);
- Codex: `~/.agents/skills` (on Windows `%USERPROFILE%\.agents\skills`).

The copy happens by itself when you open the agent list, or by hand with `project: sync skills`. A notification says which skills were updated or removed.

**The skills you already have stay safe.**
- Each copy SpecWeave makes is marked by a small `.specweave` file, with the project name and the fingerprint of the content.
- SpecWeave updates or removes only the folders with that mark: skills you put there by hand stay untouched.
- If a skill disappears from the library, or is no longer meant for that role, its copy is removed.

## 10. Reference code

Manuals say how hardware *should* work; other projects' code shows how it *really* works, with its special cases. A **code library** collects the sources of other projects, each pinned to a commit and with its license, and the agents consult it with three tools: `refs_search`, `refs_read` and `refs_compare`.

### The catalog

A code library is a repository with a `catalog.json` of kind `code`:

```json
{
  "schema": 1,
  "kind": "code",
  "name": "refs",
  "entries": [
    {
      "id": "edk2-xhci",
      "project": "EDK2",
      "url": "https://github.com/tianocore/edk2",
      "commit": "<40 hex digits>",
      "paths": ["MdeModulePkg/Bus/Pci/XhciDxe"],
      "license": "BSD-2-Clause-Patent",
      "class": "permissive"
    }
  ]
}
```

| Field | What it is for |
|---|---|
| `name` | The name the project file uses for the library |
| `id` | The entry's name in citations: lowercase letters, digits, `-`, `_` and `.`, unique across all libraries |
| `url`, `commit` | The repository and the 40-digit commit: citations stay valid when the library is updated |
| `paths` | The folders or files to download: only those, not the whole project |
| `license` | The SPDX license expression, for example `GPL-2.0-only` or `MIT OR Apache-2.0` |
| `class` | `permissive` or `copyleft`: what the roles use |

SpecWeave also checks the license file by file: a file with a copyleft `SPDX-License-Identifier` header inside a permissive entry counts as copyleft. An entry with a license SpecWeave does not know is not indexed.

### Downloading the sources

The sources are not in the library's repository: the `sync-refs` script downloads them into the `sources/` folder, which the repository must ignore. It needs Git and Python 3.

```bash
script/sync-refs /path/to/the/library
```

On Windows, from the SpecWeave source folder:

```powershell
py script\sync-refs E:\code-library
```

- For each entry the script downloads only the files of `paths` and the licenses at the root of the project, at the catalog's commit.
- Run again, it updates only the entries that changed and removes those that left the catalog.
- It does not touch a copy with local changes, nor a folder it did not create.
- With `--check` it changes nothing and reports the state of each entry: it should be `ok` for all of them.

### Adding it to SpecWeave

Run `docs: add code library` and choose the folder: SpecWeave adds it to the `specweave.docs.code_libraries` setting and indexes it. The panel shows a row `Code · name: N entries, M files`. C and Rust code is split into functions, types and macros, assembly into labels and macros; other files into runs of lines. After `sync-refs`, run `docs: reindex`.

### How the agents use the code

- `refs_search` searches by name (`XhcCreateUsbHc`, also with `create usb`) or by text. Pieces with all the words come first; when none has them all, those with some of them, the best first.
- `refs_read` reads a piece or a range of lines.
- Citations have the form `id@commit:path:lines`.
- The code shows how others did it; the authority on the hardware remains the manuals.

In the editor, `docs: look up` searches the documents and the reference code for the selection, or the word under the cursor; clicking a result opens the file of the copy at the right line. **The panel shows permissive code only**: the editor is also where the code is written.

### Who reads what

The project file (section 8), with `schema: 2`, says which libraries each role reads:

```yaml
schema: 2
libraries: [docs, refs]
roles:
  analyst:
    agent: claude-acp
    libraries: [docs, refs]
  implementer:
    agent: codex-acp
    libraries: [docs, refs:permissive]
```

- `libraries` at the top lists the project's libraries, by the `name` of their catalog.
- A role's `libraries` says what that role reads; `:permissive` limits it to permissive code.
- A role without `libraries` reads no code library. Without a project file, or for an agent without a role, permissive code only. A project file with an error gives code to nobody.
- SpecWeave enforces the limit inside the tools, not with an instruction in the prompt: a limited agent does not find, read or see named the entries left out.
- "Send to…" does not pass the answer of a role to a role that reads less code: a reviewed specification is passed instead (section 11).

**Limit:** SpecWeave does not stop an agent from reading files on disk with its own system tools. Keep the library folder out of the folders the implementer opens, and say so in the project rules.

## 11. Clean room

Copyleft code can be studied, but not copied into a project under another license. A **clean room** separates who reads from who writes:

1. **Analyst:** reads manuals and reference code, copyleft too, and writes a **specification** in Markdown: behavior, sequences, states, errors. No copied code, internal names or comments.
2. **Review of the specification**, by another role.
3. **Implementer:** writes the code from the specification, the manuals and permissive code only.
4. **Check:** `refs_compare` compares the code written, or the specification, with the reference entries.

A specification has a header like this:

```markdown
---
kind: specification
sources: [linux-xhci@<commit>, edk2-xhci@<commit>]
review: approved
---
```

`refs_compare` reports three kinds of similarity, each with the lines and the citation of the source, never its text:

- `verbatim`: the same code, names included;
- `renamed`: the same structure with names, numbers and strings changed;
- `comment`: the same sentences in comments or in the specification.

The result lists first the entries with the most fingerprints in common, then the strongest regions. Tables of constants and repetitive lists do not count. For a specification it also checks `sources`, `review` and that it has no code blocks.

A clean result does not prove that nothing was copied, and a person judges each similarity: names taken from a manual are alike too. A clean room reduces the risk; it is not legal advice.

The templates of the `clean-room` skill and of the specification are in [`docs/specweave/modelli/clean-room`](../specweave/modelli/clean-room/SKILL.md): copy them into the library's `skills/` folder.

## 12. Plugins

A plugin adds what a project or a kind of work needs, without touching SpecWeave. It is a folder with a `plugin.json`:

```json
{
  "schema": 1,
  "name": "example-driver",
  "version": "0.1.0",
  "skills": "skills",
  "tasks": "tasks.json",
  "mcp_servers": [
    {
      "name": "example-tools",
      "command": "python3",
      "args": ["${plugin}/server.py"],
      "libraries": true
    }
  ],
  "code_libraries": ["refs"]
}
```

| Field | What it is for |
|---|---|
| `skills` | A folder of skills, like those of the library (section 9) |
| `tasks` | A file in the format of Zed's `tasks.json`, for example to start an emulator |
| `mcp_servers` | MCP servers with their own tools, started by the agents. `${plugin}` is the plugin folder; with `"libraries": true` the server receives the same code libraries as the role, and no others |
| `code_libraries` | Plugin folders with a `catalog.json` of kind `code` |

The project file lists the plugins, with paths relative to the repository or absolute, also in a private repository next to it:

```yaml
schema: 2
plugins: [../private-plugins/driver]
```

- The plugins' skills are installed with `project: sync skills`, like the others.
- Tasks and code libraries are added when you open the project, or with `project: reload plugins`.
- The MCP servers reach the external agents (Claude Agent and Codex) in new conversations.

A test plugin, with a skill, a task and a server that shows which libraries it is started with, is in [`docs/specweave/modelli/plugin-esempio`](../specweave/modelli/plugin-esempio/plugin.json).

## 13. Translation next to the original

Many manuals exist only in English. SpecWeave can ask an agent to translate a page, **without ever replacing the original**.

**How to use it:** in the PDF reader press **Translate** (or right-click the page) and choose the language: English, German, French, Spanish or Italian. The request goes to the agent you choose, with the translation rules already included.

**The rules the agent follows:**

- the translation sits **next to** the original text, paragraph by paragraph;
- in tables it adds a translated column, without touching the original columns;
- it **does not translate** names of registers, fields, bits, values, units and identifiers;
- the normative words **MUST, SHOULD, MAY** and **reserved** stay in English, with the translation in brackets;
- for code, the original always prevails.

In ordinary conversations in another language too, the agents quote the original text and put the translation next to it.

## 14. Updates

SpecWeave updates itself from the releases published on GitHub ([ilmuratore/specweave](https://github.com/ilmuratore/specweave/releases)), never from Zed's servers.

- Automatic updates are **on** by default: from time to time SpecWeave checks for a new version and downloads it in the background.
- The `auto update: check` command checks right away.
- The new version is installed **when SpecWeave restarts**.
- To turn it off, write `"auto_update": false` in the settings.
- **Linux with `.deb` or `.rpm`:** automatic updates are off, because the files belong to the system. `auto update: check` says where to get the new version: download the package from the release and install it with the same command as the first time.

The notes of each version are on its release page.

## 15. Folders, logs and privacy

| What | Windows | Linux |
|---|---|---|
| Settings | `%APPDATA%\SpecWeave` | `~/.config/specweave` |
| Library index, models, data | `%LOCALAPPDATA%\SpecWeave` | `~/.local/share/specweave` |
| Log | `%LOCALAPPDATA%\SpecWeave\logs\SpecWeave.log` | `~/.local/share/specweave/logs/SpecWeave.log` |

The index can be deleted safely: SpecWeave rebuilds it at the next indexing. The models, instead, would have to be downloaded again.

**Privacy.** Telemetry is off and Zed's cloud services are disabled. The library, the index and the local models stay on your computer. Only this leaves your computer:

- what you exchange with the agents you choose to use (Claude Agent, Codex), including the paragraphs they quote;
- the update check on GitHub;
- the downloads you ask for (models, extensions, language servers).

## 16. Common problems

**The panel says "No documentation library is configured".**
You have not chosen the library yet: press **Choose the documentation library…** or use `docs: set library`.

**A document does not show up in the results.**
First check that it is in `catalog.json`, because PDFs outside the catalog are ignored. If it is there, look at the "N documents not indexed" line in the panel. There are three possible reasons:
- the file is missing;
- the SHA-256 differs, because the PDF was replaced: compute the fingerprint again;
- it is a Git LFS file that was not downloaded: run `git lfs pull`.

**"PDFium is not available" appears.**
With the installer it should not happen. If you build from source, download PDFium once with `script/download-pdfium` (Linux) or `script\download-pdfium.ps1` (Windows).

**The agent does not use the library and answers from memory.**
Ask it explicitly to use the `docs_` tools and to cite. If it happens again, give it the rules at the start of the conversation, with the `library` prompt or with `docs: copy agent prompt`.

**The agent says the local models are not downloaded.**
Run `docs: download models`. Meanwhile, search works by words.

**The skills do not show up in the agent.**
Three things are needed:
- a `.specweave/project.md` with the roles;
- the library chosen;
- skills with `metadata.roles` that name those roles.

Then run `project: sync skills` and read the notification. Some agents read skills only at the start of a conversation: open a new one.

**An agent has no `refs_` tools.**
Check in the panel that the code library is indexed and that the project file gives it to that agent's role (section 10). The tools are decided when the conversation starts: after changing the project file or adding a library, open a new one.

**`sync-refs` reports "local changes" or an error on an entry.**
If you did not change those files yourself, delete the entry's `sources/<id>` folder and run the script again: it downloads it from scratch.

**Something is wrong and you do not know why.**
Look at the log (section 15). If it is a SpecWeave bug, open an [issue](https://github.com/ilmuratore/specweave/issues) and attach the log lines. For vulnerabilities, use the [private report](https://github.com/ilmuratore/specweave/security) instead.

## 17. Command summary

All of them are in the command palette (`Ctrl+Shift+P`).

| Command | What it does |
|---|---|
| `docs: toggle focus` | Opens or closes the library panel |
| `docs: set library` | Chooses the library folder |
| `docs: add code library` | Adds a reference code library |
| `docs: look up` | Searches the documents and the code for the selection, or the word under the cursor |
| `docs: reindex` | Updates the index by hand |
| `docs: cancel indexing` | Stops the indexing, which resumes from there next time |
| `docs: download models` | Downloads the local models (about 1.3 GB) |
| `docs: copy agent prompt` | Copies the rules for using the library, for the agents |
| `docs: copy citation` | Copies the citation of the page open in the reader |
| `project: send to agent` | Sends the selected text, or the clipboard, to an agent |
| `project: new agent conversation` | Opens a new conversation with the project context |
| `project: sync skills` | Updates the skills in the agents' folders |
| `project: reload plugins` | Reads the plugins of the project file again |
| `auto update: check` | Checks right away for a new version |
| `zed: open settings file` | Opens the settings file |

## 18. License

SpecWeave is a fork of [Zed](https://github.com/zed-industries/zed) and is distributed under GPL-3.0-or-later. Code you write with SpecWeave does not inherit the editor's license. Third-party components and licenses: [README](../../README.md#third-party-components).
