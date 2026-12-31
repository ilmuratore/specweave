<p align="center">
  <img src="crates/zed/resources/app-icon@2x.png" alt="SpecWeave" width="128" height="128">
</p>

<h1 align="center">SpecWeave</h1>

<p align="center">
  <strong>Codice, documentazione e agenti AI in una sola finestra.</strong><br>
  Gli agenti leggono e citano i tuoi manuali, invece di tirare a indovinare.
</p>

<p align="center">
  <a href="https://github.com/ilmuratore/specweave/releases/latest"><img alt="Ultima versione" src="https://img.shields.io/github/v/release/ilmuratore/specweave?label=release&color=2b8fb3"></a>
  <a href="LICENSE-GPL"><img alt="Licenza: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-3d4fc4"></a>
  <img alt="Piattaforma: Windows e Linux" src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux-1ab0a3">
  <a href="https://github.com/zed-industries/zed"><img alt="Basato su Zed" src="https://img.shields.io/badge/built%20on-Zed-555"></a>
</p>

<p align="center">
  <a href="https://github.com/ilmuratore/specweave/releases/latest"><b>Scarica</b></a> ·
  <a href="docs/guida/it.md"><b>Guida</b></a> ·
  <a href="README.md"><b>English</b></a>
</p>

---

SpecWeave è un ambiente di sviluppo locale: un editor di codice completo (Git, terminale, language server) con una **biblioteca di documentazione tecnica**, **biblioteche di codice di riferimento** e gli agenti AI **Claude Agent** e **Codex** fianco a fianco. Gli dai i tuoi manuali e le tue specifiche, e gli agenti rispondono con i paragrafi esatti, le tabelle intere e le citazioni, così puoi controllare ogni valore che ti danno; gli dai i sorgenti di altri progetti, e ti mostrano come le implementazioni reali risolvono lo stesso problema, con ogni ruolo che legge solo il codice che la licenza gli consente.

È nato per sviluppare il sistema operativo Torven, e funziona con qualsiasi progetto che abbia documenti da seguire.

## Funzioni

| | |
|---|---|
| 📚 **Biblioteca di documentazione** | Indicizza i tuoi PDF e la documentazione Markdown del progetto. Ricerca a testo pieno con filtri, lettore PDF integrato e citazioni in un clic. |
| 🔎 **Agenti che citano i manuali** | Il server `specweave-docs` dà agli agenti `docs_extract`, `docs_search` e `docs_read_page`: paragrafi copiati 1:1 dai documenti, con tabelle e citazioni. |
| 🧠 **IA locale sulla tua scheda video** | Ricerca per significato, anche fra lingue diverse, e riordino locale (llama.cpp con Vulkan, modelli Qwen3). Non scrive mai testo: trova e ordina paragrafi. |
| 💻 **Codice di riferimento** | Sorgenti di altri progetti fissati a un commit, con la loro licenza SPDX, divisi in funzioni, tipi e macro (C, Rust, assembly). Gli agenti hanno `refs_search`, `refs_read` e `refs_compare`, con citazioni come `id@commit:percorso:righe`. |
| 🤝 **Ruoli e passaggi di lavoro** | `.specweave/project.md` dà a ogni agente un ruolo, un modello, un livello di ragionamento e le biblioteche che può leggere, il codice copyleft solo per scelta esplicita. Un pulsante passa una risposta alla conversazione dell'altro agente. |
| 🧪 **Clean room** | L'analista legge il codice copyleft e scrive una specifica; l'implementer lavora da quella e dal solo codice permissivo; `refs_compare` confronta il risultato con i riferimenti senza mostrarne il testo. |
| 🧩 **Skills e plugin** | Le skills della biblioteca vengono installate nella cartella che ogni agente legge, solo per i ruoli a cui sono destinate. I plugin aggiungono skills, task, server MCP e biblioteche di codice per un progetto, senza modificare SpecWeave. |
| 🌍 **Traduzione accanto all'originale** | Inglese, tedesco, francese, spagnolo o italiano, con registri, valori e parole normative lasciati intatti. |
| 🔄 **Aggiornamenti automatici** | Le nuove versioni arrivano dalle release GitHub di SpecWeave. Nessuna telemetria. |

## Come funziona

```mermaid
flowchart LR
    subgraph SRC["Le tue fonti"]
        direction TB
        L["📚 <b>Documentazione</b><br/>PDF · documenti del progetto · skills"]
        R["💻 <b>Codice di riferimento</b><br/>altri progetti a un commit"]
    end

    subgraph SW["SpecWeave"]
        direction TB
        I["🗂️ <b>Indice dei documenti</b><br/>parole + significato<br/>modelli locali su GPU"]
        CI["🧩 <b>Indice del codice</b><br/>funzioni · tipi · macro"]
        M(["🔌 <b>specweave-docs</b><br/>server MCP"])
        P["📄 <b>project.md</b><br/>ruoli · biblioteche · plugin"]
    end

    subgraph AG["Agenti AI · ⇄ Invia a…"]
        direction TB
        C["🤖 <b>Claude Agent</b>"]
        X["🤖 <b>Codex</b>"]
    end

    L --> I
    R --> CI
    I --> M
    CI --> M
    P -. "chi legge cosa" .-> M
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

## Avvio rapido

1. **Installa** — dall'[ultima release](https://github.com/ilmuratore/specweave/releases/latest):
   - **Windows:** avvia `SpecWeave-x86_64.exe`. L'installer non è firmato: se Windows mostra «editore sconosciuto», scegli *Ulteriori informazioni → Esegui comunque*.
   - **Debian, Ubuntu:** `sudo apt install ./specweave_<versione>-1_amd64.deb`.
   - **Fedora, RHEL, openSUSE:** `sudo dnf install ./specweave-<versione>-1.x86_64.rpm` (oppure `zypper`).
   - **Altre distribuzioni Linux:** il `.tar.gz` ([come](docs/guida/it.md#linux-x86_64)).
2. **Scegli la biblioteca** — apri il pannello Docs e indica la cartella con `catalog.json` e i PDF ([formato](docs/guida/it.md#4-la-biblioteca)). L'indicizzazione parte da sola.
3. **Aggiungi i modelli locali** (facoltativo) — lancia `docs: download models` (circa 1,3 GB) per la ricerca per significato e il riordino.
4. **Chiedi a un agente** — apri Claude Agent o Codex, accedi e fai la tua domanda: le risposte citano la biblioteca.
5. **Aggiungi codice di riferimento** (facoltativo) — scarica una biblioteca di codice con `script/sync-refs <cartella>` e aggiungila con `docs: add code library`; assegnala ai ruoli in `.specweave/project.md` ([come](docs/guida/it.md#10-codice-di-riferimento)).

Tutto il resto è nella [guida](docs/guida/it.md).

## Compilare dal sorgente

I prerequisiti sono quelli di Zed ([`docs/src/development/`](docs/src/development/)). PDFium si scarica una volta con `script/download-pdfium` (Linux) o `script\download-pdfium.ps1` (Windows).

```bash
cargo run --release
```

- **Installer Windows:** `script/bundle-windows.ps1` (Visual Studio con gli strumenti C++, CMake, Inno Setup 6 o 7) crea `target\SpecWeave-x86_64.exe`.
- **Pacchetti Linux:** `script/bundle-linux-packages` crea `.tar.gz`, `.deb` e `.rpm` dentro un container Ubuntu 20.04 (Docker), così funzionano con glibc 2.31 e successive; `script/bundle-linux` crea solo il `.tar.gz` sul sistema in uso.
- Su macchine con molti core conviene limitare i compilatori in parallelo (`CARGO_BUILD_JOBS=4`) o attivare il file di paging su Windows: le build di rilascio usano molta memoria.

## Basato su Zed

SpecWeave è un fork di [Zed](https://github.com/zed-industries/zed) e ne integra gli aggiornamenti. Le funzioni di SpecWeave stanno nei crate `specweave_*`, e le modifiche al codice di Zed sono tenute al minimo. «Zed» è un marchio di Zed Industries: SpecWeave non è affiliato né approvato da Zed Industries. Il README originale di Zed è in [docs/specweave/README-ZED.md](docs/specweave/README-ZED.md).

## Licenza

SpecWeave è distribuito sotto **GPL-3.0-or-later**; alcuni crate ereditati da Zed sono sotto Apache-2.0 (`LICENSE-GPL`, `LICENSE-APACHE` e il campo `license` di ogni `Cargo.toml`). Il codice scritto con SpecWeave non eredita la licenza dell'editor.

### Componenti di terzi

| Componente | Licenza | Come arriva |
|---|---|---|
| [Zed](https://github.com/zed-industries/zed) | GPL-3.0-or-later, Apache-2.0 per alcuni crate | Base del codice |
| Crate Rust | Varie (MIT, Apache-2.0, BSD…) | Elenco generato con `script/generate-licenses`, controllato da `script/check-licenses` |
| [PDFium](https://pdfium.googlesource.com/pdfium/) ([bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries)) | BSD-3-Clause, Apache-2.0 | Nel pacchetto, con le licenze in `licenses/pdfium` |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | MIT | Scaricato dall'utente con `docs: download models` |
| Qwen3-Reranker-0.6B, Qwen3-Embedding-0.6B | Apache-2.0 | Scaricati dall'utente con `docs: download models` |

## Contribuire

Issue e pull request sono benvenute, in italiano o in inglese: vedi [CONTRIBUTING](CONTRIBUTING.md), il [codice di condotta](CODE_OF_CONDUCT.md) e, per le vulnerabilità, la [politica di sicurezza](SECURITY.md). Il progetto e le decisioni sono in [docs/specweave](docs/specweave/TRACKER.md).
