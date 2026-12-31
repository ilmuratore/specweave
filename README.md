<p align="center">
  <img src="crates/zed/resources/app-icon@2x.png" alt="SpecWeave" width="128" height="128">
</p>

<h1 align="center">SpecWeave</h1>

<p align="center">
  <strong>Code, documentation and AI agents in one window.</strong><br>
  The agents read and cite your manuals instead of guessing.
</p>

<p align="center">
  <a href="https://github.com/ilmuratore/specweave/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/ilmuratore/specweave?label=release&color=2b8fb3"></a>
  <a href="LICENSE-GPL"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-3d4fc4"></a>
  <img alt="Platform: Windows and Linux" src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux-1ab0a3">
  <a href="https://github.com/zed-industries/zed"><img alt="Built on Zed" src="https://img.shields.io/badge/built%20on-Zed-555"></a>
</p>

<p align="center">
  <a href="https://github.com/ilmuratore/specweave/releases/latest"><b>Download</b></a> ·
  <a href="docs/guida/en.md"><b>User guide</b></a> ·
  <a href="README.it.md"><b>Italiano</b></a>
</p>

---

SpecWeave is a local development environment: a full code editor (Git, terminal, language servers) with a **library of technical documentation**, **libraries of reference code** and the **Claude Agent** and **Codex** AI agents side by side. Point it at your manuals and specifications, and the agents answer with the exact paragraphs, whole tables and citations, so you can check every value they give you; point it at other projects' sources, and they show how real implementations solve the same problem, with each role reading only the code its license allows.

It was born to develop the Torven operating system, and it works for any project that has documents to follow.

## Features

| | |
|---|---|
| 📚 **Documentation library** | Index your PDFs and your project's Markdown documentation. Full-text search with filters, a built-in PDF reader and citations in one click. |
| 🔎 **Agents that cite the manuals** | The `specweave-docs` server gives the agents `docs_extract`, `docs_search` and `docs_read_page`: paragraphs copied 1:1 from the documents, with tables and citations. |
| 🧠 **Local AI on your GPU** | Search by meaning, also across languages, and a local reranker (llama.cpp with Vulkan, Qwen3 models). It never writes text: it only finds and orders paragraphs. |
| 💻 **Reference code** | Sources of other projects pinned to a commit, with their SPDX license, split into functions, types and macros (C, Rust, assembly). The agents get `refs_search`, `refs_read` and `refs_compare`, with citations like `id@commit:path:lines`. |
| 🤝 **Roles and hand-offs** | `.specweave/project.md` gives each agent a role, a model, a reasoning level and the libraries it may read, copyleft code only by explicit choice. One button hands a response to the other agent's conversation. |
| 🧪 **Clean room** | The analyst reads copyleft code and writes a specification; the implementer works from it and permissive code only; `refs_compare` checks the result against the references without showing their text. |
| 🧩 **Skills and plugins** | Skills from the library are installed in the folder each agent reads, only for the roles they are meant for. Plugins add skills, tasks, MCP servers and code libraries for a project, without changing SpecWeave. |
| 🌍 **Translation next to the original** | English, German, French, Spanish or Italian, with registers, values and normative words left untouched. |
| 🔄 **Automatic updates** | New versions arrive from the GitHub releases of SpecWeave. No telemetry. |

## How it works

```mermaid
flowchart LR
    subgraph SRC["Your sources"]
        direction TB
        L["📚 <b>Documentation</b><br/>PDFs · project docs · skills"]
        R["💻 <b>Reference code</b><br/>other projects at a commit"]
    end

    subgraph SW["SpecWeave"]
        direction TB
        I["🗂️ <b>Docs index</b><br/>words + meaning<br/>local GPU models"]
        CI["🧩 <b>Code index</b><br/>functions · types · macros"]
        M(["🔌 <b>specweave-docs</b><br/>MCP server"])
        P["📄 <b>project.md</b><br/>roles · libraries · plugins"]
    end

    subgraph AG["AI agents · ⇄ Send to…"]
        direction TB
        C["🤖 <b>Claude Agent</b>"]
        X["🤖 <b>Codex</b>"]
    end

    L --> I
    R --> CI
    I --> M
    CI --> M
    P -. "who reads what" .-> M
    M --> C
    M --> X

    classDef src fill:#e3f2f7,stroke:#2b8fb3,stroke-width:2px,color:#0d3b4a
    classDef core fill:#eef0fd,stroke:#3d4fc4,stroke-width:2px,color:#1b2466
    classDef hub fill:#3d4fc4,stroke:#2a389a,stroke-width:2px,color:#ffffff
    classDef rule fill:#fff7e0,stroke:#d4a017,stroke-width:2px,color:#5a4300
    classDef agent fill:#e2f6f3,stroke:#1ab0a3,stroke-width:2px,color:#0b4740
    class L,R src
    class I,CI core
    class M hub
    class P rule
    class C,X agent
    style SRC fill:transparent,stroke:#2b8fb3,stroke-dasharray:4 4,color:#2b8fb3
    style SW fill:transparent,stroke:#3d4fc4,stroke-dasharray:4 4,color:#3d4fc4
    style AG fill:transparent,stroke:#1ab0a3,stroke-dasharray:4 4,color:#1ab0a3
```

## Quick start

1. **Install** — from the [latest release](https://github.com/ilmuratore/specweave/releases/latest):
   - **Windows:** run `SpecWeave-x86_64.exe`. The installer is not signed: if Windows shows "unknown publisher", choose *More info → Run anyway*.
   - **Debian, Ubuntu:** `sudo apt install ./specweave_<version>-1_amd64.deb`.
   - **Fedora, RHEL, openSUSE:** `sudo dnf install ./specweave-<version>-1.x86_64.rpm` (or `zypper`).
   - **Other Linux distributions:** the `.tar.gz` ([how](docs/guida/en.md#linux-x86_64)).
2. **Choose your library** — open the Docs panel and pick the folder with your `catalog.json` and PDFs ([format](docs/guida/en.md#4-the-library)). Indexing starts by itself.
3. **Add the local models** (optional) — run `docs: download models` (about 1.3 GB) for search by meaning and the reranker.
4. **Ask an agent** — open Claude Agent or Codex, sign in, and ask: the answers quote the library.
5. **Add reference code** (optional) — download a code library with `script/sync-refs <folder>` and add it with `docs: add code library`; give it to the roles in `.specweave/project.md` ([how](docs/guida/en.md#10-reference-code)).

Everything else is in the [user guide](docs/guida/en.md).

## Building from source

The prerequisites are those of Zed ([`docs/src/development/`](docs/src/development/)). PDFium is downloaded once with `script/download-pdfium` (Linux) or `script\download-pdfium.ps1` (Windows).

```bash
cargo run --release
```

- **Windows installer:** `script/bundle-windows.ps1` (Visual Studio with C++ tools, CMake, Inno Setup 6 or 7) creates `target\SpecWeave-x86_64.exe`.
- **Linux packages:** `script/bundle-linux-packages` builds the `.tar.gz`, `.deb` and `.rpm` in an Ubuntu 20.04 container (Docker), so they run on glibc 2.31 and later; `script/bundle-linux` builds just the `.tar.gz` on the current system.
- On machines with many cores, limit the parallel compilers (`CARGO_BUILD_JOBS=4`) or enable a page file on Windows: release builds need a lot of memory.

## Built on Zed

SpecWeave is a fork of [Zed](https://github.com/zed-industries/zed) and merges its updates. The features of SpecWeave live in the `specweave_*` crates, and changes to Zed's code are kept small. "Zed" is a trademark of Zed Industries: SpecWeave is not affiliated with or endorsed by Zed Industries. The original Zed README is in [docs/specweave/README-ZED.md](docs/specweave/README-ZED.md).

## License

SpecWeave is distributed under **GPL-3.0-or-later**; some crates inherited from Zed are under Apache-2.0 (`LICENSE-GPL`, `LICENSE-APACHE` and the `license` field of each `Cargo.toml`). Code written with SpecWeave does not inherit the editor's license.

### Third-party components

| Component | License | How it arrives |
|---|---|---|
| [Zed](https://github.com/zed-industries/zed) | GPL-3.0-or-later, Apache-2.0 for some crates | Code base |
| Rust crates | Various (MIT, Apache-2.0, BSD…) | Listed by `script/generate-licenses`, checked by `script/check-licenses` |
| [PDFium](https://pdfium.googlesource.com/pdfium/) ([bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries)) | BSD-3-Clause, Apache-2.0 | In the package, with its licenses in `licenses/pdfium` |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | MIT | Downloaded by the user with `docs: download models` |
| Qwen3-Reranker-0.6B, Qwen3-Embedding-0.6B | Apache-2.0 | Downloaded by the user with `docs: download models` |

## Contributing

Issues and pull requests are welcome, in English or Italian: see [CONTRIBUTING](CONTRIBUTING.md), the [Code of Conduct](CODE_OF_CONDUCT.md) and, for vulnerabilities, the [security policy](SECURITY.md). The design and the decisions of the project are in [docs/specweave](docs/specweave/TRACKER.md).
