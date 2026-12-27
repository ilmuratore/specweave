# SpecWeave guide

SpecWeave is a local development environment: a full code editor (Git, terminal, LSP) with a library of technical documentation and the Claude Agent and Codex AI agents in the same window. The agents search and cite the manuals of the library instead of searching the web.

Versione italiana: [it.md](it.md).

## 1. Installation

**Windows:** download `SpecWeave-x86_64.exe` from the releases and run it. The installer is not signed: Windows may show "unknown publisher"; choose "More info → Run anyway".

**Linux:** download `specweave-linux-x86_64.tar.gz`, extract it and run `specweave.app/bin/specweave`.

**From source:** see "Building from source" in the [README](../../README.md#building-from-source). On machines with many cores, limit the parallel compilers (`cargo build -j 8`), or memory can run out.

## 2. The library

The library is a folder with the documents of the project. SpecWeave indexes it and offers it to the agents.

```text
library/
├── catalog.json        list of the PDFs (required)
├── vendor/manual.pdf   the PDFs, in any folders
├── project/            mirror of the project's documentation (optional)
│   ├── SOURCE.json
│   └── docs/…/*.md
└── skills/             agent skills (optional)
    └── name/SKILL.md
```

**`catalog.json`:**

```json
{
  "schema": 1,
  "documents": [
    {
      "id": "intel-sdm-vol3a",
      "title": "Intel 64 and IA-32 Architectures Software Developer's Manual, Volume 3A",
      "revision": "093",
      "path": "intel/sdm/253668-093-sdm-vol-3a.pdf",
      "sha256": "…",
      "vendor": "Intel",
      "set": "sdm",
      "kind": "architecture-manual",
      "relevance": "core"
    }
  ]
}
```

- Required: `id` (unique, used in citations), `title`, `revision`, `path` (relative to the library), `sha256` of the file.
- Optional, used as filters in the panel: `vendor`, `set`, `kind`, `relevance`.

**Mirror of the project's documentation:** a folder with `SOURCE.json` and the Markdown documents under `docs/`. There can be only one.

```json
{ "repository": "owner/project", "commit": "b751f918c5aa…", "date": "2026-12-24" }
```

Citations of mirrored documents name the project and the commit, for example `` `docs/adr/ADR-9101.md` §Decision (project b751f91) ``.

**Commands** (palette with `Ctrl+Shift+P`):

| Command | What it does |
|---|---|
| `docs: set library` | Chooses the library folder (or the `specweave.docs.library` setting) |
| `docs: reindex` | Updates the index; it normally starts by itself and only takes up changed documents |
| `docs: cancel indexing` | Stops indexing; it resumes where it left off |
| `docs: toggle focus` | Opens the library panel (also from the View menu) |
| `docs: download models` | Downloads the local models (section 3) |
| `docs: copy agent prompt` | Copies the rules for using the library, for agents that do not read MCP prompts |

In the panel: search with filters, PDFs opened in the built-in reader, a button to copy the citation. In the reader: "Copy Citation" and "Translate" (section 6).

## 3. Local models

`docs: download models` downloads about 1.3 GB: llama.cpp (engine with Vulkan) and the Qwen3-Reranker-0.6B and Qwen3-Embedding-0.6B models, checked with SHA-256. SpecWeave then computes the vectors of the paragraphs in the background (about 500 paragraphs per second on a recent graphics card), with the progress in the panel.

With the models, `docs_extract` also finds paragraphs by meaning (for example questions in Italian about manuals in English) and orders them with the reranker. Without them it uses the word search. The local AI writes no text: it chooses and orders paragraphs copied 1:1 from the documents.

## 4. Agents

Open the agent panel and choose Claude Agent or Codex; on first use they ask you to sign in with your account. The `specweave-docs` MCP server is registered by itself and gives the agents three tools:

- `docs_extract`: the paragraphs that answer a question, with whole tables and citations;
- `docs_search`: search for pages by words;
- `docs_read_page`: a whole page.

**Handing work from one agent to another:** the button under each response ("Send This Response to Another Agent") or the `project: send to agent` command sends the text to the latest conversation of the chosen agent, reopening it if it is closed. The message is not sent by itself. `project: new agent conversation` opens a new conversation with the project context.

## 5. Project file and skills

A project can declare the roles of its agents in `.specweave/project.md`, at the root of the repository:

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

Text for the agents: where the rules and the status are, what to read first.
```

- `agent`: `claude-acp` (Claude Agent) or `codex-acp` (Codex). `model` and `effort` are chosen among those the agent offers; an agent can have only one role.
- The first conversation with an agent receives the file as an attachment, with its role and the others'.

**Skills:** folders with a `SKILL.md` (Agent Skills standard) in the `skills/` folder of the library. Each skill names the roles it is for:

```markdown
---
name: review
description: Checklist for reviewing a change. Use it when asked to review.
metadata:
  roles: [reviewer]
---
```

SpecWeave copies the skills into the folders the agents read (`~/.claude/skills` for Claude Agent, `~/.agents/skills` for Codex) when the agent list opens, or with `project: sync skills`. It only touches the copies it made, marked by a `.specweave` file: skills already there stay as they are.

## 6. Translation next to the original

In the PDF reader, "Translate" offers the page to an agent in English, German, French, Spanish or Italian. The agent puts the translation next to the original; in tables it adds a translated column; names of registers, fields, bits, values and units are not translated; MUST, SHOULD, MAY and reserved stay in English with the translation in parentheses. In conversations in another language, too, the agent quotes the original and translates next to it. For code, the original is always authoritative.

## 7. Updates

SpecWeave updates from the releases published on GitHub (`ilmuratore/specweave`). Automatic updates are turned on with the `"auto_update": true` setting; the `auto update: check` command checks at once. The new version is installed on restart.

## 8. Folders and logs

| What | Windows | Linux |
|---|---|---|
| Settings | `%APPDATA%\SpecWeave` | `~/.config/specweave` |
| Index, models, logs | `%LOCALAPPDATA%\SpecWeave` | `~/.local/share/specweave` |
| Log | `%LOCALAPPDATA%\SpecWeave\logs\SpecWeave.log` | `~/.local/share/specweave/logs/SpecWeave.log` |

Telemetry is off: no data leaves the computer, except what is exchanged with the agents you choose.

## 9. License

SpecWeave is a fork of [Zed](https://github.com/zed-industries/zed) and is distributed under GPL-3.0-or-later. Third-party components and licenses: [README](../../README.md#third-party-components).
