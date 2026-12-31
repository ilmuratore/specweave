# TRACKER — SpecWeave

## Stato

| Campo | Valore |
|---|---|
| Base Zed | `653d9b9fb1201edc55902db5996e190e260f720c` (2026-12-25), integrato nella 0.1.1 (SW-D33); importazione iniziale da `7fc0876349576444bde0d3f09c4a342e5f3832b8` (2026-12-23) |
| Passo attivo | Nessuno: versione 0.2.0 pubblicata il 2026-12-31 (SW-D38); la prossima versione è da decidere |
| Vecchio SpecWeave | ramo `legacy-codex` eliminato il 2026-12-26 (SW-D21); era all'ultimo commit `5214cab3094f54f6430c8cf375c03999ba9f9be3` |

## Passi

| Passo | Contenuto | Stato |
|---|---|---|
| 1 | Nome, eseguibile, identificatori e cartelle propri; servizi di Zed spenti nelle impostazioni predefinite; documenti | Fatto, provato su Windows (PR #16) |
| 1b | Pacchetti e installer per Windows e Linux, icone proprie, server remoto incluso nel pacchetto, aggiornamenti di Zed bloccati | Fatto, installer provato su Windows (PR #16) |
| 2 | Motore documenti: `catalog.json` e specchio della documentazione di Torven in `torven-docs`, indice FTS5, ricerca, lettore PDF, citazioni, strumenti per l'agente | Fatto (PR #17); ricerca e citazione provate su Windows |
| 2b | Server MCP `specweave-docs` per gli agenti esterni (Claude Agent, Codex) | Fatto (PR #18); provato su Windows con Claude Agent e Codex |
| 2c | Istruzioni per gli agenti: regole di lettura nelle descrizioni degli strumenti e nelle istruzioni MCP; prompt `torven` come prompt MCP e comando `docs: copy agent prompt` | Fatto (PR #19); provato su Windows con Claude Agent e Codex |
| 3 | IA locale estrattiva ([progetto](PASSO-3-IA-LOCALE.md), approvato): 3a indice per paragrafo e `docs_extract`; 3b reranker con llama.cpp e Vulkan; 3c embedding | 3a fatto (PR #20), provato su Windows con Claude Agent e Codex; 3b fatto (PR #21), provato su Windows con Claude Agent e Codex; 3c fatto (PR #22), provato su Windows: elaborazione di tutta la biblioteca in circa 40 minuti, domanda in italiano con Claude Agent; 3d da approvare |
| 4 | Progetto e ruoli ([progetto](PASSO-4-PROGETTO-RUOLI.md), approvato): file `.specweave/project.md`, ruoli con modello e livello, "Invia a…" sull'ultima conversazione, skills (4b) | 4a fatto (PR #23 e #24) e provato su Windows: "Invia a…" dal comando e dal pulsante sotto le risposte, conversazione nuova con `project.md`, modello e livello, agente integrato dopo gli esterni; file di progetto e regole operative uniti in Torven (PR #494, `c9f933bb`); 4b chiuso: skills da `torven-docs/skills` nelle cartelle degli agenti, provato su Windows |
| 5 | Strumenti Torven: citazioni, tracciabilità, gate e log | Da fare |
| 6 | Codice di riferimento e plugin ([progetto](PASSO-6-RIFERIMENTI-PLUGIN.md), approvato): 6a biblioteche di codice con classi di licenza; 6b indice del codice e `refs_search`/`refs_read`; 6c biblioteche consentite per ruolo; 6d flusso clean room; 6e plugin (skills, server MCP, task e cataloghi di un progetto) | 6a fatto: catalogo, classi di licenza, `script/sync-refs` e controllo delle copie; 6b-1 fatto: indice del codice, pezzi con tree-sitter per C e Rust, classe per file, `refs_search` e `refs_read`; 6b-2 fatto: `specweave.docs.code_libraries`, indici nel pannello, `refs_search` e `refs_read` per l'agente integrato e il server MCP, solo codice permissivo fino al 6c; 6c fatto: file di progetto schema 2 con `libraries` del progetto e dei ruoli, ogni agente riceve solo le sue biblioteche (strumenti dell'agente integrato, `--refs`/`--refs-all` per gli agenti esterni), «Invia a…» non passa una risposta a chi legge meno codice; 6d fatto: controllo di contaminazione per winnowing (`verbatim`, `renamed`, `comment`, nomi rari), strumento `refs_compare` che cita le fonti senza riportarne il testo, controllo delle specifiche, skill `clean-room` e modello di specifica in `modelli/`; 6e fatto: `plugin.json` con skills, server MCP (con le biblioteche del ruolo) e task, `plugins` nel file di progetto, plugin di prova in `modelli/`; 6b-3 fatto: `docs: look up` e codice nel pannello (solo permissivo), biblioteche di codice portate dai plugin; chiuso con la 0.2.0 (SW-D37): provato su Windows con una biblioteca di 122 voci e una revisione vera con Claude Agent, guida d'uso in `docs/guida` |

## Pacchetti

| Piattaforma | Comando | Risultato |
|---|---|---|
| Windows | `script/bundle-windows.ps1 [-Channel <canale>] [-LinuxRemoteServer <file>]` | `target\SpecWeave-<arch>.exe` (Inno Setup, non firmato) |
| Linux | `script/bundle-linux` | `target/release/specweave-linux-<arch>.tar.gz` e `target/specweave-remote-server-linux-<arch>.gz` |
| Linux, pacchetti di rilascio | `script/bundle-linux-packages` (Docker, Ubuntu 20.04, glibc 2.31) e `script/package-linux` | In `target/linux-packages/`: `.tar.gz`, `.deb`, `.rpm` e server remoto; su GitHub con il workflow `release-linux.yml` |
| Linux, installazione locale | `script/install-linux` | `~/.local/specweave.app`, comando `~/.local/bin/specweave`; rimozione con `script/uninstall.sh` |

Il canale è compilato nell'eseguibile: gli script usano `stable` per default (`-Channel` su Windows, `SPECWEAVE_CHANNEL` su Linux). Il canale `dev` resta per `cargo run`: con una build dev senza debug, i workspace SSH e Docker non trovano il server remoto, perché Zed in quel caso richiede `ZED_BUILD_REMOTE_SERVER`.

Struttura installata:

| | Windows | Linux |
|---|---|---|
| Applicazione | `SpecWeave.exe` | `libexec/specweave-editor` |
| CLI | `bin\specweave.exe`, `bin\specweave` (WSL) | `bin/specweave` |
| Server remoti | `remote_servers\specweave-remote-server-<os>-<arch>.{zip,gz}` | `libexec/remote_servers/` |

Icone: sorgente `crates/zed/resources/app-icon.svg.in`; `script/generate-app-icons` rigenera PNG e ICO dei quattro canali (richiede `rsvg-convert` e ImageMagick).

## Server remoto

- Sull'host remoto il server si chiama `specweave-remote-server-<canale>-<versione>` e sta in `~/.specweave_server`: non si confonde con quello di Zed (`~/.zed_server`), anche a parità di versione.
- Non si scarica nulla: `AutoUpdater::download_remote_server_release` restituisce l'archivio incluso nel pacchetto, accanto all'eseguibile in `remote_servers/`, compilato dallo stesso commit. Se manca, la connessione fallisce con un messaggio che indica il file atteso.
- L'installer Windows include il server per Windows; quello per Linux (SSH e WSL verso Linux) va compilato con `script/bundle-linux`, per esempio in WSL, e passato con `-LinuxRemoteServer`.
- Canale dev (`cargo run`): Zed compila il server dal sorgente (`ZED_BUILD_REMOTE_SERVER`, attivo per default nelle build di debug).

## Motore documenti

| Crate | Contenuto |
|---|---|
| `specweave_docs` | Biblioteca (`catalog.json`, specchio `torven/`), verifica dei file, PDFium, Markdown, indice SQLite FTS5 per pagine e paragrafi, ricostruzione dei paragrafi dalle posizioni del testo, ricerca, estrazione, citazioni; modelli locali (`llama-server` come processo figlio per reranker ed embedding, file fissati con SHA-256), vettori dei paragrafi e ricerca per significato |
| `specweave_docs_ui` | `DocsStore` globale, pannello Docs, lettore PDF, impostazioni `specweave.docs`, azioni `docs: …` |
| `specweave_project` | Lettura di `.specweave/project.md`, contesto di ogni agente, sincronizzazione delle skills nelle cartelle degli agenti |
| `specweave_agents` | Comandi `project: send to agent`, `project: new agent conversation` e `project: sync skills`; pulsante "Invia a…" |
| `specweave_docs_agent` | Strumenti `docs_extract`, `docs_search` e `docs_read_page` dell'agente integrato; registrazione del server MCP `specweave-docs` |
| `specweave_docs_mcp` | Eseguibile `specweave-docs-mcp`: server MCP su stdio con gli stessi strumenti, per gli agenti esterni |

- Indice: `docs/index.db` nella cartella dati di SpecWeave. Misura su `torven-docs` (287 documenti, 78.050 pagine): prima indicizzazione 131 s, aggiornamento senza modifiche 0,4 s, ricerca circa 1 ms, 254 MB.
- PDFium: `pdfium-render` 0.8.37 e binari `bblanchon/pdfium-binaries` chromium/7543 con SHA-256 fissati in `script/download-pdfium(.ps1)`. Una sola istanza per processo, e ogni operazione (aprire, leggere o disegnare, chiudere) è serializzata: PDFium va in crash con documenti usati da più thread, come ha mostrato un test.

Prompt per gli agenti: `crates/specweave_docs/src/agent_prompt.md`, approvato dal maintainer il 2026-12-24; nel passo 3a indica `docs_extract` come primo strumento per i dettagli tecnici, come previsto dal progetto approvato. Contiene regole stabili (fonti, citazioni, ruoli, regole del progetto e Git) e rimanda a TRACKER, STATUS, ADR-9101 e GOVERNANCE per lo stato corrente, così non invecchia. Si modifica solo con approvazione del maintainer.

Server MCP: `specweave-docs-mcp --index <indice>` accanto all'eseguibile di SpecWeave (Windows `SpecWeave.exe`, Linux `libexec/`, sviluppo `target/<profilo>/` dopo `cargo build -p specweave_docs_mcp`).

## Limiti noti

- **Lettore durante l'indicizzazione:** mentre un PDF viene estratto, il lettore aspetta la fine di quel documento (pochi secondi per i più grandi, come Vulkan).
- **Aggiornamento automatico e PDFium:** l'helper di aggiornamento non conosce `pdfium.dll`; non conta finché gli aggiornamenti sono spenti.

- **Firma:** installer ed eseguibili Windows non sono firmati; Windows SmartScreen li segnala alla prima esecuzione. Per lo stesso motivo il comando di Esplora file di Windows 11 (pacchetto Appx) non è incluso; restano le voci classiche del menu contestuale.
- **Aggiornamenti:** `ZED_UPDATE_EXPLANATION` in `.cargo/config.toml` blocca i controlli automatici e manuali, che altrimenti scaricherebbero Zed da zed.dev. Le nuove versioni si installano a mano. Il codice di aggiornamento è rinominato e resta spento finché non esisterà un canale di release di SpecWeave.
- **Protocollo `zed://`:** non è registrato nel sistema operativo, per non contendere i link a Zed; gli URI `zed://` interni all'applicazione restano invariati.
- **Testi dell'interfaccia:** menu, finestra "About" e marchio nella pagina di benvenuto sono di SpecWeave; segnalazioni di bug e richieste di funzionalità aprono le issue di SpecWeave. Altri testi di Zed restano quelli originali: descrizioni delle impostazioni, glifi dell'agente e delle previsioni, l'agente integrato "Zed Agent" (il nome è anche il suo identificatore) e le pagine dei piani Zed AI/Pro.
- **Versione:** `crates/zed` ha la versione di SpecWeave (oggi 0.2.0), non quella di Zed.
- **Modello predefinito dell'agente:** resta il fornitore `zed.dev`, inutilizzabile senza account: il codice di Zed richiede che sia definito. Il motore locale del passo 3 lo sostituirà.
- **Estensioni:** il catalogo delle estensioni passa ancora da `server_url` (zed.dev); scelta da decidere.
- **CI e altri pacchetti di Zed:** i workflow di Zed sono stati tolti (lotto C): in un merge da upstream le loro modifiche si scartano. `nix/`, `corgi.toml`, gli script di rilascio di Zed che SpecWeave non usa e i documenti in `docs/src/` restano quelli di Zed, allineati a ogni merge ma non mantenuti per SpecWeave.

## File di Zed modificati

| File | Modifica |
|---|---|
| `README.md` | README di SpecWeave; l'originale è in `docs/specweave/README-ZED.md` |
| `.gitignore` | Rimossa la voce di Flatpak |
| `assets/settings/default.json` | Telemetria, accesso, collaborazione e previsioni ospitate disattivati; predefiniti di `specweave.docs` |
| `assets/images/zed_logo.svg`, `assets/icons/ai_zed.svg` | Marchio di SpecWeave al posto di quello di Zed |
| `crates/auto_update/src/auto_update.rs` | Server remoto dal pacchetto, nessun download; nomi dell'asset e della cartella Linux; titolo del messaggio sugli aggiornamenti; test del predefinito. `test_auto_update_downloads` sostituito da `test_auto_update_never_checks_for_releases` (con `auto_update` attivo nessuna richiesta al server delle release) e rimosso l'aggancio di test `InstallOverride`, che serviva solo al test sostituito |
| `crates/auto_update_helper/src/*.rs` | Nomi dei file installati e dei pacchetti Appx |
| `crates/feedback/src/feedback.rs` | Bug report e richieste di funzionalità verso le issue di SpecWeave; azione "Email Zed" non registrata |
| `crates/cli/src/main.rs` | Nome del comando, help, `--version` e percorsi dell'applicazione |
| `crates/paths/src/paths.rs` | `APP_NAME = "SpecWeave"`; cartelle e prefisso del server remoto; rimosso `remote_servers_dir` |
| `crates/release_channel/src/lib.rs` | Nomi visualizzati e identificatori per canale |
| `crates/remote/src/transport/{ssh,wsl,docker}.rs` | Prefisso del server remoto |
| `crates/remote_server/src/server.rs` | Prefisso del server remoto (crash report e pulizia delle vecchie versioni) |
| `crates/settings/src/settings_file.rs` | `test_settings()`: provider delle edit prediction `"zed"` solo nei test, perché le suite di Zed sono scritte per quel predefinito (con `"none"` i test di `edit_prediction` restano in attesa senza fine) |
| `crates/workspace/src/welcome.rs`, `crates/onboarding/src/{onboarding,basics_page}.rs` | Titolo e sottotitolo di benvenuto e onboarding; le opzioni di telemetria e crash report dicono che i dati vanno a Zed Industries |
| `Cargo.toml` | Crate `specweave_docs` e `specweave_docs_ui`, dipendenza `pdfium-render` |
| `crates/settings_content/src/settings_content.rs`, `crates/settings/src/vscode_import.rs` | Sezione `specweave` delle impostazioni (`specweave.docs`) |
| `crates/zed/src/main.rs`, `crates/zed/src/zed.rs` | Inizializzazione di `specweave_docs_ui`, `specweave_docs_agent` e `specweave_agents`, pannello Docs nel dock; namespace `docs` e `project` nel test delle azioni |
| `crates/agent/src/thread.rs` | `register_additional_tools`: aggancio con cui crate esterni aggiungono strumenti all'agente |
| `crates/agent_ui/src/send_to_agent.rs` (nuovo), `crates/agent_ui/src/agent_ui.rs`, `crates/agent_ui/src/agent_panel.rs`, `crates/agent_ui/src/conversation_view/thread_view.rs` | Invio di testo all'ultima conversazione di un agente e apertura con contesto, modello e livello; azione `project::SendResponseToAgent` e pulsante "Invia a…" sotto ogni risposta; campi `workspace` e `project` e `external_thread` visibili nel crate; nel menu "nuova conversazione" l'agente integrato dopo gli esterni; test del caso che chiudeva SpecWeave |
| `crates/settings_content/src/agent.rs`, `assets/settings/default.json` | Strumenti `docs_extract`, `docs_search` e `docs_read_page` nello schema e nei profili "write" e "ask"; server MCP `specweave-docs` in `context_servers`, con i suoi strumenti esclusi dal profilo "write" |
| `crates/util/src/util.rs` | Percorso della CLI installata; messaggio sull'esecuzione come root |
| `crates/windows_resources/src/windows_resources.rs` | Nome del prodotto e copyright nelle risorse Windows |
| `crates/zed/Cargo.toml` | Eseguibile `specweave`; rimossi i metadati di `cargo bundle` (macOS) |
| `crates/zed/src/main.rs` | Nome del comando e del binario per i crash report |
| `crates/zed/src/zed.rs`, `crates/zed/src/zed/app_menus.rs` | Menu e finestra "About"; nel menu Help i collegamenti a Zed sostituiti dal repository di SpecWeave; voce "Documentation Panel" nel menu View |
| `crates/zed/resources/` | Icone, file `.desktop`, installer `zed.iss`, `zed.sh`, `license.txt`; rimossi i file di macOS, Flatpak e Snap |
| `script/bundle-linux`, `script/bundle-windows.ps1`, `script/install.sh`, `script/install-linux`, `script/uninstall.sh` | Riscritti per SpecWeave: in un merge da upstream si tiene la versione di SpecWeave |
| `script/` | Rimossi `bundle-mac`, `bundle-freebsd`, `flatpak/`, `snap-*`, `verify-macos-document-icon`, `generate-terms-rtf`, `terms/`; aggiunto `generate-app-icons` |

## Decisioni

| ID | Data | Decisione |
|---|---|---|
| SW-D01 | 2026-12-23 | Base: fork di Zed con storia completa in un repository privato; Zed come `upstream`, integrazione con merge |
| SW-D02 | 2026-12-23 | Licenza delle modifiche: GPL-3.0-or-later, come l'applicazione Zed |
| SW-D03 | 2026-12-23 | Servizi di Zed disattivati dalle impostazioni predefinite, senza rimuovere crate |
| SW-D04 | 2026-12-23 | Motore AI locale candidato: llama.cpp con Vulkan, integrato nell'applicazione |
| SW-D05 | 2026-12-23 | Pacchetti solo per Windows e Linux; script e risorse di macOS, FreeBSD, Flatpak e Snap rimossi |
| SW-D06 | 2026-12-23 | Server remoto incluso nel pacchetto e caricato sull'host, con nome e cartella propri; nessun download da zed.dev |
| SW-D07 | 2026-12-23 | Aggiornamento automatico rinominato e bloccato con `ZED_UPDATE_EXPLANATION` fino a un canale di release di SpecWeave |
| SW-D08 | 2026-12-23 | Icona provvisoria: S con due fili di trama, colori diversi per canale, generata da un unico SVG |
| SW-D38 | 2026-12-31 | Versione 0.2.0 pubblicata: tag `v0.2.0` su `74bfd6e2abe37c36768e2fbef3516627063b50ca` (merge della PR #55). Il workflow `release-linux.yml` (esecuzione 52843506478) è rimasto in coda per più di mezz'ora senza un runner ed è stato annullato: i pacchetti Linux sono stati compilati in locale con Docker Desktop su Windows, con gli stessi passi di `script/bundle-linux-packages` in un container Ubuntu 20.04, dal clone del tag dentro un volume Docker. La prova sulle distro (`script/test-linux-packages`) non è stata fatta: il modo di creare i pacchetti è quello della 0.1.1, provata su tutte. Installer Windows con il server remoto della stessa compilazione. Allegati: `SpecWeave-x86_64.exe`, `.deb`, `.rpm`, `.tar.gz` e `specweave-remote-server-linux-x86_64.gz`; `releases/latest` porta alla 0.2.0 |
| SW-D37 | 2026-12-30 | Passo 6 chiuso, versione 0.2.0. Prova su Windows con una biblioteca di codice di 122 voci (`script/sync-refs` e indicizzazione) e una revisione con Claude Agent che usa `refs_search`, `refs_read` e `refs_compare`. Corretti dopo la prova: `sync-refs` scarica solo i file della voce e le licenze, con un indice git costruito apposta (nomi con `:`, file che differiscono per maiuscole, file in sola lettura, rete lenta, conversione delle copie vecchie: PR #51–#53); gli indici di codice esistenti si aprono all'avvio, così un agente avviato durante l'aggiornamento li riceve (PR #54). Dal giudizio del revisore: `refs_search` riprova con una qualsiasi delle parole quando nessun pezzo le ha tutte; l'assembly (GNU, NASM, MASM) si divide per etichette e macro (indicizzatore versione 2); `refs_compare` ignora le sequenze ripetitive, chiede almeno 6 impronte per una regione `renamed` e riassume per voce, con al massimo 12 regioni per file. Guida d'uso aggiornata (sezioni 10–12) |
| SW-D36 | 2026-12-29 | Passo 6 approvato (D-6.1–D-6.10), in forma generica: biblioteche di codice di riferimento, classi di licenza, biblioteche per ruolo, clean room e plugin; quello che serve a un progetto particolare sta nei suoi plugin, con il progetto e non nel repository di SpecWeave. Lotto 6a realizzato: catalogo `kind: code`, classi da espressioni SPDX con liste chiuse, `script/sync-refs` (clone parziale al commit, copie con modifiche locali mai toccate) e `CodeLibrary::check` (commit, percorsi, licenza dichiarata nei file) |
| SW-D35 | 2026-12-29 | Versione 0.1.1 pubblicata: tag `v0.1.1` su `410beab5a8333a4c97339207dedc2c2de4ed5b32` (merge della PR #39); workflow `release-linux.yml` riuscito su quel commit (esecuzione 52426342648), con prove su Debian 12, Ubuntu 20.04, 22.04 e 24.04, Fedora 45, Rocky 9, openSUSE Leap 16.1, Arch e server remoto; installer Windows con il server remoto per Linux (`-LinuxRemoteServer`). Allegati: `SpecWeave-x86_64.exe`, `.deb`, `.rpm`, `.tar.gz` e `specweave-remote-server-linux-x86_64.gz`; `releases/latest` porta alla 0.1.1 e i cinque file si scaricano |
| SW-D34 | 2026-12-28 | Pacchetti Linux: `.tar.gz` (aggiornamento automatico), `.deb` e `.rpm` creati con nfpm 2.49.2 (MIT) dallo stesso archivio, in `/opt/specweave` con il comando `/usr/bin/specweave` che imposta `ZED_UPDATE_EXPLANATION` e quindi spegne l'aggiornamento automatico; compilati in un container Ubuntu 20.04 (glibc 2.31) con LLVM 18 e CMake 3.31; workflow `release-linux.yml` avviato a mano con il tag, che prova i pacchetti (`script/test-linux-packages`) e li allega alla release con il server remoto. Prova del 2026-12-28 con la 0.1.1: `.deb` installato con le dipendenze su Debian 11 e 12, Ubuntu 20.04, 22.04 e 24.04, nessuna libreria mancante, `specweave --version` 0.1.1 e server della documentazione che risponde; `.rpm` installato su Fedora 41, Rocky 9 e openSUSE Leap 15.6 (senza i repository, irraggiungibili dalla rete della prova: le dipendenze dichiarate coprono le librerie mancanti); `.tar.gz` con `script/install.sh` su Arch; server remoto statico. Debian 11 esce dalle prove automatiche (fuori supporto da agosto 2026, i suoi aggiornamenti di sicurezza sono in archive.debian.org e `apt-get` non li trova più: il primo workflow della 0.1.1 si è fermato lì); il pacchetto ci funziona. Anche Fedora 41 e openSUSE Leap 15.6 sono fuori supporto: le prove automatiche usano l'ultima versione di ciascuna (`fedora:latest`, `opensuse/leap:latest`), provate il 2026-12-29 con Fedora 45 e Leap 16.1, dove il pacchetto si installa e parte. Il `.rpm` non è firmato: su Fedora 45 `rpm -i` da solo lo rifiuta, `dnf install` (il comando della guida) lo installa con un avviso sui controlli OpenPGP. Trovati e corretti: dipendenze GIO e GObject per openSUSE, `install.sh` senza `~/.local`. SpecWeave rifiuta di partire come root, come Zed: le prove usano `ZED_ALLOW_ROOT` |
| SW-D33 | 2026-12-28 | Aggiornamenti da Zed fino a `653d9b9fb1` (2026-12-25), versione 0.1.1: presi ACP SDK 5.10, SSH `-L` in «Connect New Server», Helix `space-w`, test delle keymap; dei quattro commit della catena di rilascio Windows di Zed (firma Azure, Sentry, Corgi) restano solo i file che SpecWeave non usa, il nostro `bundle-windows.ps1` resta com'è e i workflow restano tolti. Corretto anche `test_settings_store_basic`, rimasto invertito dal passo 1 dopo che il lotto C ha riacceso l'aggiornamento automatico: ora è identico a quello di Zed |
| SW-D32 | 2026-12-27 | Pubblicazione: repository `ilmuratore/specweave` pubblico, segnalazioni private delle vulnerabilità attive, release `v0.1.0` con `SpecWeave-x86_64.exe` (117 MB); l'API delle release risponde senza autenticazione, quindi l'aggiornamento automatico la trova |
| SW-D31 | 2026-12-27 | Lotto C (pubblicazione) approvato e realizzato: file della comunità e workflow di Zed tolti, `AGENTS.md` di Zed tolti, CONTRIBUTING, codice di condotta e SECURITY per SpecWeave; versione propria dalla 0.1.0; prima release solo Windows; aggiornamenti accesi (tolto il blocco `ZED_UPDATE_EXPLANATION`) |
| SW-D30 | 2026-12-26 | Rilascio pubblico approvato (RILASCIO.md): repository pubblicato con la sua storia; lotto A (licenze, testi e specchio generici) e lotto B (installer, aggiornamenti dalle release GitHub, guida nel repository di SpecWeave, Linux; firma facoltativa) |
| SW-D29 | 2026-12-26 | Versione chiusa dopo la traduzione; traduzione dell'interfaccia rimandata: Zed non ha un sistema di traduzione e tradurre i suoi testi andrebbe contro SW-D17 |
| SW-D28 | 2026-12-26 | Traduzione accanto all'originale (D-T.1–D-T.4): la fa l'agente scelto, con l'originale 1:1 accanto; regola nel prompt della biblioteca e pulsante «Translate» nel lettore, in inglese, tedesco, francese, spagnolo e italiano |
| SW-D27 | 2026-12-26 | Pulizia, lotto 1 (approvato): indicizzazione ed elaborazione dei vettori su un thread suo (`docs-indexer`) invece di occupare per decine di minuti un thread condiviso di gpui, che produceva l'avviso «Background hang detected»; `index.rs` diviso in `index.rs`, `index/extract.rs` e `index/vectors.rs`. I testi «Zed» nelle parti di Zed restano dove sono, per non complicare gli aggiornamenti da Zed (SW-D17); codice morto: nessuno trovato; telemetria già spenta |
| SW-D26 | 2026-12-26 | 3d archiviato: la ricerca funziona nelle prove reali, la misura servirebbe solo per cambiarla; si riapre se un giorno serve |
| SW-D25 | 2026-12-26 | Passo 4b approvato (D-4.11–D-4.15): skills nella cartella `skills/` della biblioteca, assegnate per ruolo dal loro campo `metadata.roles` (nessuna modifica a `torven` durante K5-MP), copiate da SpecWeave nelle cartelle degli agenti |
| SW-D24 | 2026-12-26 | Torven adotta SpecWeave dalla revisione di consolidamento dopo l'acceptance di K5-MP (decisione del revisore di Torven, da registrare nel TRACKER di K5-MP); fino ad allora K5-MP prosegue con il flusso attuale. Prima: prova dei nomi dei modelli, eventuale riscrittura della sezione «Ruoli» della GOVERNANCE, ritiro del vecchio `AGENTS.md` di Codex |
| SW-D23 | 2026-12-26 | Ordine: lotto 4a, poi 3d; Gemini in una versione futura |
| SW-D22 | 2026-12-26 | Guida d'uso: una guida generale di SpecWeave nel suo repository e una guida passo per passo dello sviluppo di Torven con SpecWeave in `torven-docs` |
| SW-D21 | 2026-12-26 | Il ramo `legacy-codex` (prototipo precedente) si elimina; ultimo commit registrato nello stato |
| SW-D20 | 2026-12-26 | Versioni di SpecWeave preparate dal maintainer e pubblicate come release su GitHub; l'aggiornamento automatico punta a quelle release. Il repository di SpecWeave diventerà pubblico (niente repository a parte per le release); prima, un controllo che non contenga informazioni riservate. Finché è privato l'aggiornamento automatico resta spento |
| SW-D19 | 2026-12-26 | Catalogo delle estensioni di Zed acceso; si installano solo le estensioni che servono |
| SW-D18 | 2026-12-26 | L'agente integrato di Zed resta come voce secondaria: prima gli agenti esterni (Claude, Codex, Gemini e altri); nel lotto 4a |
| SW-D17 | 2026-12-26 | SpecWeave continua a ricevere gli aggiornamenti di Zed, ciascuno adattato e provato prima di entrare in una versione; per questo si tocca il codice di Zed il meno possibile e la pulizia toglie solo ciò che non è codice in uso |
| SW-D16 | 2026-12-26 | Passo 4 approvato (D-4.1–D-4.10): SpecWeave resta generico, ogni progetto si descrive con `.specweave/project.md`; gli strumenti Torven diventano il passo 5 |
| SW-D15 | 2026-12-25 | Passo 3c approvato con la misura sulla RX 9070 XT: elaborazione in sottofondo ripresa da dove era arrivata, vettori di 256 dimensioni a 8 bit in memoria, candidati per parole e per significato, solo la prima scheda Vulkan; 3d (valutazione, poi eventuale addestramento) da approvare dopo |
| SW-D14 | 2026-12-25 | D-3.4 emendata: `llama-server` della release ufficiale come processo figlio, con la sua API HTTP, al posto della API C di llama.cpp chiamata dal processo |
| SW-D13 | 2026-12-25 | Passo 3a: `docs_extract` restituisce la tabella intera quando la domanda ne trova la didascalia o almeno due righe (al massimo 80 paragrafi, con le continuazioni "(Contd.)") |
| SW-D12 | 2026-12-24 | Passo 3 approvato (D-3.1–D-3.7): IA locale solo estrattiva in tre lotti; 3a senza modelli |
| SW-D11 | 2026-12-24 | Passo 2c: niente file per gli agenti nel repository `torven`; le istruzioni arrivano da SpecWeave (descrizioni degli strumenti, istruzioni MCP, prompt `torven`) |
| SW-D10 | 2026-12-24 | Passo 2b: server MCP su stdio per gli agenti esterni, registrato nel registro dei server MCP di Zed, senza modifiche al codice ACP (decisioni D-2b.1–D-2b.5 in [PASSO-2B-MCP](PASSO-2B-MCP.md)) |
| SW-D09 | 2026-12-24 | Passo 2: PDFium per estrazione e lettore; `torven-docs` unica fonte, con lo specchio della documentazione di Torven (decisioni D-2.1–D-2.6 in [PASSO-2-DOCUMENTI](PASSO-2-DOCUMENTI.md)) |

## Dopo questa versione

| Voce | Stato | Quando |
|---|---|---|
| Passo 5, strumenti di Torven in SpecWeave (verifiche, build, audit con esito in un pannello) | In attesa: per ora basta il terminale integrato | Su richiesta |
| Allineamento della documentazione ufficiale di Torven e delle skills | Da fare | Dopo K5-MP |
| Traduzione dell'interfaccia delle parti di SpecWeave (biblioteca, agenti, notifiche) | Rimandata (SW-D29) | Su richiesta; il resto di Zed solo se Zed introduce un sistema di traduzione |
| Valutazione della ricerca (3d) | Archiviata (SW-D26) | Solo se si vuole cambiare la ricerca |
| Guida d'uso nel repository di SpecWeave, italiano e inglese | Fatta (`docs/guida`) | — |
| Linux (pacchetto, prova su desktop, server remoto per SSH e WSL) | `.tar.gz`, `.deb`, `.rpm` pubblicati nella 0.1.1 (SW-D34, SW-D35) | Prova su desktop da fare |
| Altri pacchetti Linux: AUR (Arch), AppImage, Flatpak | Da valutare | Su richiesta; l'AUR può partire dal `.tar.gz` |
| Aggiornamenti da Zed (8 commit al 2026-12-27, fra cui ACP 5.10) | Fatti nella 0.1.1 (SW-D33) | — |
| Controllo che il repository non contenga informazioni riservate | Fatto (lotto A): nessun segreto | — |
| Specchio dei documenti di Torven nella biblioteca (`sync_torven.py`); il codice dello specchio è già generico (lotto A) | Da riallineare quando cambiano i documenti | Da togliere dopo K7, quando i documenti passano in `torven-docs` |
| Biblioteche di codice di riferimento e plugin | Fatto nella 0.2.0 (SW-D37) | Da provare su Windows: ruoli con `refs:permissive`, plugin con server MCP, «Invia a…» bloccato |

