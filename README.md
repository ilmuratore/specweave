# SpecWeave

Ambiente di sviluppo locale: editor di codice completo con Git, terminale e LSP, più una biblioteca di documentazione tecnica e gli agenti AI (Claude Agent, Codex) in una sola finestra. Gli agenti cercano e citano i manuali della biblioteca invece di cercare su internet, lavorano con ruoli e skills del progetto e si passano il lavoro con un clic.

È nato per sviluppare il sistema operativo Torven, ma funziona con qualsiasi progetto che abbia una biblioteca di documenti.

## Base

SpecWeave è un fork di [Zed](https://github.com/zed-industries/zed), importato con tutta la storia Git il 2026-12-23 dal commit `7fc0876`. Zed resta configurato come remoto `upstream` e i suoi aggiornamenti si integrano con un merge periodico ([procedura](docs/specweave/UPSTREAM.md)).

"Zed" è un marchio di Zed Industries: SpecWeave non lo usa come nome del prodotto e non è approvato da Zed Industries.

## Licenza

- Il codice di Zed mantiene le sue licenze: GPL-3.0-or-later per l'applicazione e la maggior parte dei crate, Apache-2.0 per alcuni crate (`LICENSE-GPL`, `LICENSE-APACHE` e il campo `license` di ogni `Cargo.toml`).
- Le modifiche di SpecWeave sono distribuite sotto GPL-3.0-or-later. Copyright delle modifiche: Simone Iengo.
- Il codice dei progetti sviluppati con SpecWeave non eredita la licenza dell'editor.

## Cosa cambia rispetto a Zed

Passi 1 e 1b (questa base):

- nome dell'applicazione, eseguibile `specweave`, identificatori, icone e cartelle di dati e configurazione propri, così SpecWeave non tocca un'eventuale installazione di Zed;
- servizi di Zed disattivati nelle impostazioni predefinite: telemetria, aggiornamento automatico, pulsante di accesso, pannello di collaborazione, previsioni di modifica ospitate;
- aggiornamenti di Zed bloccati: SpecWeave non scarica mai versioni di Zed;
- pacchetti per Windows e Linux; il server per i workspace remoti (SSH, WSL) è incluso nel pacchetto e non viene scaricato da zed.dev.

Passi 2 e 2b (motore documenti):

- pannello **Docs** (menu View → Documentation Panel): ricerca a testo pieno nella biblioteca: PDF del catalogo (`catalog.json`) e, se c'è, lo specchio della documentazione del progetto (una cartella con `SOURCE.json` e `docs/`), con filtri per vendor, insieme, tipo e rilevanza;
- lettore PDF integrato e citazione in un clic, per esempio `intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400);
- file di progetto `.specweave/project.md` (ruoli degli agenti, modello e livello, biblioteca, rimandi a regole e stato) e pulsante "Invia a…" sotto ogni risposta per passare il lavoro da un agente all'altro nella conversazione già aperta; skills del progetto (dalla cartella `skills/` della biblioteca) copiate nelle cartelle che ogni agente legge; traduzione di una pagina della biblioteca in inglese, tedesco, francese, spagnolo o italiano, fatta dall'agente con l'originale accanto;
- strumenti `docs_extract`, `docs_search` e `docs_read_page` per l'agente integrato e, tramite il server MCP `specweave-docs`, per Claude Agent e Codex, che così cercano e citano la biblioteca invece di cercare su internet. `docs_extract` risponde a una domanda con i paragrafi dei manuali copiati 1:1, ricostruiti dalle posizioni del testo, con le tabelle intere e le citazioni. Con il comando `docs: download models` (llama.cpp, il reranker e il modello di embedding Qwen3, circa 1,3 GB) i paragrafi si trovano anche per significato, con domande in italiano sui manuali in inglese, e sono ordinati da un reranker locale sulla scheda video.

Le regole per usare la biblioteca sono nel prompt `library` del server MCP (comando con la barra negli agenti che supportano i prompt MCP), oppure si copiano con `docs: copy agent prompt`; le regole del progetto stanno nel suo `.specweave/project.md`.

Per usarlo: comando `docs: set library` (o impostazione `specweave.docs.library`) con la cartella della biblioteca; la prima indicizzazione richiede qualche minuto, poi è incrementale.

Guida d'uso: [italiano](docs/guida/it.md), [English](docs/guida/en.md). Il piano completo e le decisioni sono in [ARCHITETTURA](docs/specweave/ARCHITETTURA.md) e [TRACKER](docs/specweave/TRACKER.md).

## Compilare ed eseguire

Prerequisiti e dipendenze di sistema sono quelli di Zed, descritti in `docs/src/development/` (Windows, Linux, macOS).

```text
cargo run --release
```

L'eseguibile si chiama `specweave`; per gli agenti esterni serve anche il server della documentazione: `cargo build -p specweave_docs_mcp`. Il motore documenti usa PDFium: per `cargo run` e per i test va scaricato una volta con `script/download-pdfium` (Linux) o `script\download-pdfium.ps1` (Windows), che lo mettono in `target/pdfium`; gli installer lo includono.

Pacchetti:

- Windows: `script/bundle-windows.ps1` crea l'installer `target\SpecWeave-x86_64.exe` (servono Visual Studio con gli strumenti C++, CMake e Inno Setup 6 o 7). Per i workspace remoti su Linux, compilare prima il server con `script/bundle-linux`, per esempio in WSL, e passarlo con `-LinuxRemoteServer`.
- Linux: `script/bundle-linux` crea `target/release/specweave-linux-x86_64.tar.gz`; `script/install-linux` compila e installa in `~/.local`.

Dettagli e limiti nel [TRACKER](docs/specweave/TRACKER.md#pacchetti).

## Componenti di terzi

| Componente | Licenza | Come arriva |
|---|---|---|
| [Zed](https://github.com/zed-industries/zed) | GPL-3.0-or-later, Apache-2.0 per alcuni crate | Base del codice |
| Crate Rust usati | Varie (MIT, Apache-2.0, BSD…) | Elenco generato con `script/generate-licenses`, controllato da `script/check-licenses` |
| [PDFium](https://pdfium.googlesource.com/pdfium/) (binari di [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries)) | BSD-3-Clause e Apache-2.0 | Nel pacchetto, con le licenze in `licenses/pdfium` |
| [llama.cpp](https://github.com/ggml-org/llama.cpp) | MIT | Scaricato dall'utente con `docs: download models` |
| Qwen3-Reranker-0.6B, Qwen3-Embedding-0.6B | Apache-2.0 | Scaricati dall'utente con `docs: download models` |

Il README originale di Zed è in [docs/specweave/README-ZED.md](docs/specweave/README-ZED.md).
