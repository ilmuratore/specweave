# SpecWeave

Ambiente di sviluppo locale per **Torven**: editor di codice completo con Git, terminale e LSP, più un motore di documentazione e un motore AI integrati per cercare, citare e usare la documentazione tecnica durante lo sviluppo del sistema operativo, delle sue applicazioni e dei suoi driver.

> Stato: base importata da Zed e rinominata. Il motore documenti e il motore AI non sono ancora integrati.

## Base

SpecWeave è un fork di [Zed](https://github.com/zed-industries/zed), importato con tutta la storia Git il 2026-12-23 dal commit `7fc0876`. Zed resta configurato come remoto `upstream` e i suoi aggiornamenti si integrano con un merge periodico ([procedura](docs/specweave/UPSTREAM.md)).

"Zed" è un marchio di Zed Industries: SpecWeave non lo usa come nome del prodotto e non è approvato da Zed Industries.

## Licenza

- Il codice di Zed mantiene le sue licenze: GPL-3.0-or-later per l'applicazione e la maggior parte dei crate, Apache-2.0 per alcuni crate (`LICENSE-GPL`, `LICENSE-APACHE` e il campo `license` di ogni `Cargo.toml`).
- Le modifiche di SpecWeave sono distribuite sotto GPL-3.0-or-later. Copyright delle modifiche: Simone Iengo.
- Il codice di Torven sviluppato con SpecWeave non eredita la licenza dell'editor.

## Cosa cambia rispetto a Zed

Passi 1 e 1b (questa base):

- nome dell'applicazione, eseguibile `specweave`, identificatori, icone e cartelle di dati e configurazione propri, così SpecWeave non tocca un'eventuale installazione di Zed;
- servizi di Zed disattivati nelle impostazioni predefinite: telemetria, aggiornamento automatico, pulsante di accesso, pannello di collaborazione, previsioni di modifica ospitate;
- aggiornamenti di Zed bloccati: SpecWeave non scarica mai versioni di Zed;
- pacchetti per Windows e Linux; il server per i workspace remoti (SSH, WSL) è incluso nel pacchetto e non viene scaricato da zed.dev.

Passi 2 e 2b (motore documenti):

- pannello **Docs** (menu View → Documentation Panel): ricerca a testo pieno nella biblioteca `torven-docs`, PDF dei vendor e specchio della documentazione di Torven, con filtri per vendor, insieme, tipo e rilevanza;
- lettore PDF integrato e citazione in un clic nel formato di GOVERNANCE di Torven, per esempio `intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400);
- file di progetto `.specweave/project.md` (ruoli degli agenti, modello e livello, biblioteca, rimandi a regole e stato) e pulsante "Invia a…" sotto ogni risposta per passare il lavoro da un agente all'altro nella conversazione già aperta; skills del progetto (dalla cartella `skills/` della biblioteca) copiate nelle cartelle che ogni agente legge; traduzione di una pagina della biblioteca in inglese, tedesco, francese, spagnolo o italiano, fatta dall'agente con l'originale accanto;
- strumenti `docs_extract`, `docs_search` e `docs_read_page` per l'agente integrato e, tramite il server MCP `specweave-docs`, per Claude Agent e Codex, che così cercano e citano la biblioteca invece di cercare su internet. `docs_extract` risponde a una domanda con i paragrafi dei manuali copiati 1:1, ricostruiti dalle posizioni del testo, con le tabelle intere e le citazioni. Con il comando `docs: download models` (llama.cpp, il reranker e il modello di embedding Qwen3, circa 1,3 GB) i paragrafi si trovano anche per significato, con domande in italiano sui manuali in inglese, e sono ordinati da un reranker locale sulla scheda video.

Le regole di lavoro su Torven per gli agenti (fonti, citazioni, ruoli, regole del progetto e Git) sono nel prompt `torven`: comando con la barra negli agenti che supportano i prompt MCP, oppure `docs: copy agent prompt` per incollarlo.

Per usarlo: comando `docs: set library` (o impostazione `specweave.docs.library`) con il percorso del clone di `torven-docs`; la prima indicizzazione richiede circa due minuti, poi è incrementale.

Il piano completo e le decisioni sono in [ARCHITETTURA](docs/specweave/ARCHITETTURA.md) e [TRACKER](docs/specweave/TRACKER.md).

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

## Ecosistema Torven

| Repository | Ruolo |
|---|---|
| `ilmuratore/torven` | Sistema operativo |
| `ilmuratore/torven-docs` | Biblioteca documentale: PDF, catalogo, copertura |
| `ilmuratore/specweave` | Questo ambiente di sviluppo |

Il README originale di Zed è in [docs/specweave/README-ZED.md](docs/specweave/README-ZED.md).
