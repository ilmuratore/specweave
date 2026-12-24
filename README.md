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

Il piano completo e le decisioni sono in [ARCHITETTURA](docs/specweave/ARCHITETTURA.md) e [TRACKER](docs/specweave/TRACKER.md).

## Compilare ed eseguire

Prerequisiti e dipendenze di sistema sono quelli di Zed, descritti in `docs/src/development/` (Windows, Linux, macOS).

```text
cargo run --release
```

L'eseguibile si chiama `specweave`.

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
