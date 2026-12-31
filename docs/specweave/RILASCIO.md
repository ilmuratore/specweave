# Rilascio pubblico di SpecWeave

Stato: **approvato** il 2026-12-26 (D-A.1–D-B.4, SW-D30); lotto A realizzato; lotto B in corso.

Oggi SpecWeave è pronto per l'uso del maintainer (provato su Windows). Per pubblicarlo come prodotto che altri scaricano e installano servono due lotti: prima quello che non si può sbagliare (A), poi il rilascio vero (B). Nessuno dei due dipende da K5-MP o da K7.

## Analisi (2026-12-26)

- **Segreti:** nessuno. Nelle modifiche di SpecWeave rispetto a Zed (139 file) non ci sono chiavi, token o password; i commit sono tutti di Simone Iengo con l'indirizzo noreply di GitHub, senza righe `Co-Authored-By`.
- **Dati personali o del progetto Torven:** il nome del maintainer (voluto), percorsi d'esempio come `E:\torven-docs`, e i documenti di sviluppo in `docs/specweave/` che descrivono il flusso di Torven, il repository privato `torven-docs`, l'hardware di prova. Niente di riservato in senso stretto, ma da decidere se pubblicare così (D-A.1).
- **Licenze:** SpecWeave eredita GPL-3.0-or-later da Zed; i crate nuovi la dichiarano. `script/check-licenses` fallisce: `specweave_agents` e `specweave_project` non hanno il collegamento `LICENSE-GPL`. PDFium entra negli installer con le sue licenze (`licenses/pdfium`). llama.cpp (MIT) e i modelli Qwen (Apache-2.0) non sono nel pacchetto: li scarica l'utente con `docs: download models`.
- **Parti specifiche di Torven nel codice:**
  - testi: «The development environment for Torven» (benvenuto e onboarding), «Choose the torven-docs folder…» (pannello e finestra di scelta), commenti dell'impostazione `library`, descrizione del crate `specweave_docs`;
  - specchio dei documenti: cartella fissa `torven/`, produttore «Torven», tipo `torven-doc`, citazione `(torven <commit>)`.
- **Aggiornamento automatico:** spento (`auto_update: false`); il codice di Zed punta ancora ai server e alle pagine GitHub di Zed.

## Lotto A — pronto per essere pubblico

1. **Licenze:** collegamenti `LICENSE-GPL` nei due crate; `script/check-licenses` e `script/generate-licenses` puliti; nel README la licenza (GPL-3.0-or-later), il fatto che SpecWeave è un fork di Zed, e i componenti di terzi (PDFium nel pacchetto; llama.cpp e modelli Qwen scaricati dall'utente, con le loro licenze).
2. **Testi generici:** «The development environment for Torven» diventa una frase generica su SpecWeave; «torven-docs» diventa «documentation library» nei testi, nei commenti e negli esempi (`E:\torven-docs` diventa un percorso d'esempio neutro).
3. **Specchio generico:** uno specchio è qualsiasi cartella di primo livello della biblioteca con un `SOURCE.json` (campo `repository`, `commit`, `date`) e una sottocartella `docs/`; il nome del progetto è l'ultima parte di `repository` (per Torven: `torven`). Produttore e citazione vengono da lì (`(torven <commit>)` resta identica), il tipo diventa `project-doc`. `torven-docs` funziona senza modifiche; serve una reindicizzazione dei soli documenti Markdown dello specchio.
4. **Documenti di sviluppo:** secondo la decisione D-A.1.

**Prove:** test della biblioteca con uno specchio di un altro progetto e con quello di Torven (citazione invariata); `script/check-licenses`; su Windows, reindicizzazione e una domanda su un ADR di Torven.

### Lotto A come realizzato

- Licenze: collegamenti `LICENSE-GPL` in `specweave_agents` e `specweave_project`; `script/check-licenses` passa e `script/generate-licenses` genera l'elenco senza errori.
- README generico: cosa è SpecWeave per qualsiasi progetto (nato per Torven), licenza, origine da Zed e tabella dei componenti di terzi (Zed, crate Rust, PDFium nel pacchetto, llama.cpp e modelli Qwen scaricati dall'utente).
- Testi: «Code, documentation and AI agents in one window» nel benvenuto e nell'onboarding; «Choose the documentation library…» nel pannello e nella finestra di scelta; impostazione `library` e descrizione di `specweave_docs` senza Torven; esempio di percorso neutro.
- Specchio: la cartella di primo livello con un `SOURCE.json` (più di una è un errore chiaro); il nome del progetto è l'ultima parte di `repository`, o il nome della cartella. La revisione dei documenti dello specchio diventa `<progetto> <commit>` (per Torven `torven b751f91`), così la citazione resta `(torven b751f91)` e l'aggiornamento dell'indice riprende da solo i documenti Markdown; produttore `torven` (prima «Torven»), tipo `project-doc` (prima `torven-doc`).
- `docs/specweave/` resta come diario dello sviluppo (D-A.1).

## Lotto B — rilascio

1. **Build di rilascio e installer Windows** con `script/bundle-windows.ps1`: `SpecWeave-Setup.exe`, provato da zero su un utente Windows pulito (installazione, prima apertura, scelta della biblioteca, `docs: download models`, indicizzazione, agenti, disinstallazione).
2. **Aggiornamento automatico** dalle release GitHub di `ilmuratore/specweave`, al posto dei server di Zed; resta spento finché non c'è la prima release pubblicata.
3. **Guida d'uso** nel repository di SpecWeave (`docs/guida/`), in italiano e in inglese: installazione, biblioteca (formato di `catalog.json`, specchio, skills), modelli, agenti e file di progetto. Correzione rispetto al piano precedente: la guida di un prodotto pubblico non può stare in `torven-docs`, che è privato.
4. **Linux:** pacchetto con `script/bundle-linux`, provato su un desktop Linux.
5. **Firma dell'installer:** facoltativa, richiede un certificato a pagamento; senza, Windows mostra «editore sconosciuto».

### Lotto B, avanzamento

- **Installer Windows:** `script/bundle-windows.ps1` provato il 2026-12-27 (circa 16 minuti la prima volta); installazione da zero, prima apertura, biblioteca, modelli, ricerca e PDF, agenti e disinstallazione tutti a posto. L'installer è ora in inglese, italiano, tedesco, francese e spagnolo, con i messaggi ufficiali di Inno Setup e i nostri in `crates/zed/resources/windows/messages/` (al posto del cinese ereditato da Zed, i cui file davano avvisi con Inno Setup 7). Inno Setup 7 è gratuito per uso non commerciale; per uso commerciale servirebbe la sua licenza o la versione 6.
- **Guida:** `docs/guida/it.md` e `docs/guida/en.md`.
- **Aggiornamento automatico** (PR #31): `auto_update` legge l'ultima release stabile di `ilmuratore/specweave` dall'API di GitHub (non pre-release, con file allegati), sceglie `SpecWeave-<arch>.exe` su Windows o `specweave-linux-<arch>.tar.gz` su Linux, confronta il tag (senza la `v`) con la versione installata e scarica il pacchetto; download e installazione restano quelli di Zed. Le note di versione aprono la pagina della release. Solo il canale stabile; l'impostazione `auto_update` resta spenta finché non c'è la prima release.
- **Da fare:** Linux (pacchetto e server remoto per i progetti via SSH e WSL).

### Pubblicare una release

Procedura aggiornata con la 0.1.1, che aggiunge i pacchetti Linux.

1. **Versione.** Alzarla in `crates/zed/Cargo.toml`: l'aggiornamento automatico parte solo se il tag della release è più alto della versione installata.
2. **Tag e bozza.** Prima il tag, perché una bozza non lo crea finché non viene pubblicata:
   ```text
   git switch main && git pull --ff-only
   git tag v<versione>
   git push origin v<versione>
   ```
   Poi su GitHub, *Releases → Draft a new release*: scegliere il tag `v<versione>`, titolo `SpecWeave <versione>`, note di versione, e salvare come bozza (*Save draft*), senza pubblicare.
3. **Pacchetti Linux.** *Actions → Release Linux packages → Run workflow*, con il tag `v<versione>`. Il workflow compila in un container Ubuntu 20.04 (`script/bundle-linux-packages`) e allega alla bozza quattro file:
   - `specweave-linux-x86_64.tar.gz`;
   - `specweave_<versione>-1_amd64.deb`;
   - `specweave-<versione>-1.x86_64.rpm`;
   - `specweave-remote-server-linux-x86_64.gz`.
   In alternativa lo stesso script gira in locale, con Docker (anche in WSL), e i file si allegano a mano. Se il workflow resta in coda senza runner, va annullato prima di allegare i file a mano, perché li sovrascriverebbe.

   **Con Docker Desktop su Windows** (usato per la 0.2.0): lo script è bash, ma gli stessi passi girano da PowerShell in un container `ubuntu:20.04` che clona il tag dentro un volume Docker, così non si passa dal disco di Windows (lento, e con fine riga CRLF). Le variabili sono `CARGO_TARGET_DIR`, `CARGO_HOME` e `RUSTUP_HOME` nel volume; i file finiscono in `target/release/` e `target/` del volume e si copiano fuori con un secondo container. Docker Desktop usa il backend WSL 2, quindi la memoria si imposta in `%USERPROFILE%\.wslconfig` (`[wsl2]`, `memory=48GB` su un PC con 64 GB) e si applica con `wsl --shutdown`; con la metà della RAM predefinita e tutti i core, la compilazione ha bloccato la macchina virtuale senza errori. Con 48 GB e `CARGO_BUILD_JOBS=8` richiede circa un quarto d'ora.
4. **Installer Windows.** Scaricare dalla bozza `specweave-remote-server-linux-x86_64.gz`, poi `script/bundle-windows.ps1 -LinuxRemoteServer <file>`, così l'installer contiene il server per SSH e WSL verso Linux. Allegare `SpecWeave-x86_64.exe`.
5. **Pubblicazione.** Controllare che i cinque file ci siano, con questi nomi esatti, e pubblicare la release, non come pre-release.

I nomi contano: l'aggiornamento automatico cerca `SpecWeave-x86_64.exe` su Windows e `specweave-linux-x86_64.tar.gz` su Linux.

## Decisioni da approvare

| ID | Questione | Proposta |
|---|---|---|
| D-A.1 | Storia e documenti di sviluppo | Si pubblica il repository così com'è, con la sua storia (nessun segreto trovato) e con `docs/specweave/` come diario dello sviluppo; niente riscrittura della storia, che romperebbe i collegamenti alle PR. Alternativa: repository pubblico nuovo con la storia compressa |
| D-A.2 | Licenze | Collegamenti mancanti, `check-licenses` pulito, README con licenza, origine da Zed e componenti di terzi |
| D-A.3 | Testi | Torven e `torven-docs` tolti da testi, commenti ed esempi |
| D-A.4 | Specchio | Qualsiasi cartella con `SOURCE.json` e `docs/`; nome dal repository; citazione di Torven invariata |
| D-B.1 | Installer | `bundle-windows.ps1`, prova da zero su un utente pulito |
| D-B.2 | Aggiornamenti | Dalle release GitHub di SpecWeave, attivi dopo la prima release |
| D-B.3 | Guida | Nel repository di SpecWeave, italiano e inglese |
| D-B.4 | Linux e firma | Linux provato prima della release; firma facoltativa |

## Lotto C — pubblicazione

Stato: **approvato** il 2026-12-27 (D-C.1–D-C.7, SW-D31) e realizzato.

Il repository contiene ancora file pensati per la comunità e l'organizzazione di Zed, che in un repository pubblico di SpecWeave sarebbero sbagliati o fuorvianti. Il lotto è quasi tutto testo e cancellazioni.

### Inventario (2026-12-27)

| File | Cosa fa oggi | Proposta |
|---|---|---|
| `.github/FUNDING.yml` | Pulsante «Sponsor» verso `zed-industries` | Tolto |
| `.github/CODEOWNERS` | Revisori obbligatori `@zed-industries/…` | Tolto |
| `.github/DISCUSSION_TEMPLATE/`, `.github/ISSUE_TEMPLATE/` | Modelli di Zed (staff, triage, crash di Zed) | Un modello di segnalazione di problema per SpecWeave (versione, sistema, passi, log) e `config.yml` senza i collegamenti di Zed; discussioni senza modello |
| `.github/pull_request_template.md` | Regole delle PR di Zed | Modello breve: riepilogo, prove |
| `.github/renovate.json`, `.github/actionlint.yml`, `.github/zizmor.yml` | Aggiornamento automatico delle dipendenze e controlli dei workflow di Zed | Tolti |
| `.github/workflows/` (48 workflow) | Automazioni, release e deploy di Zed: partiti 316 volte qui, tutti «skipped» perché girano solo nel repository di Zed | Tolti; un workflow di SpecWeave (build e test a ogni PR) si valuta dopo la pubblicazione, quando i minuti di GitHub Actions sono gratuiti |
| `AGENTS.md`, `docs/AGENTS.md` | Istruzioni di Zed per gli agenti; quella nella radice contiene una «HARD RULE» che fa aggiungere a ogni agente un avviso in testa al README | Tolti: contrari alla regola di SpecWeave di non avere file per agenti, e la regola del README è di Zed |
| `CONTRIBUTING.md` | Come contribuire a Zed (staff, CLA, discussioni di Zed) | Riscritto per SpecWeave, breve, in inglese con rimando all'italiano: prima una issue, una PR per cosa, test, licenza GPL dei contributi |
| `CODE_OF_CONDUCT.md` | Rimanda a zed.dev | Contributor Covenant 2.1 con contatto tramite GitHub (nessun indirizzo personale) |
| `SECURITY.md` | Assente | Nuovo: segnalazioni private con «Report a vulnerability» di GitHub (da attivare dopo la pubblicazione) |
| `assets/settings/default.json` | `"auto_update": false` | `true` dalla prima release pubblica, come previsto da D-B.2 |

Restano di proposito: la documentazione di Zed in `docs/src/` (descrive l'editor, che è quello di Zed) e gli strumenti in `tooling/`, per non complicare gli aggiornamenti da Zed (SW-D17).

### Passi del maintainer, dopo l'unione

1. Decidere la versione della prima release (D-C.5) e, se serve, alzarla in `crates/zed/Cargo.toml`.
2. Su GitHub: **Settings → General → Change visibility → Public**; poi **Settings → Code security → Private vulnerability reporting → Enable**.
3. Creare l'installer con `script/bundle-windows.ps1` e la release `v<versione>` con `SpecWeave-x86_64.exe` allegato.

### Decisioni da approvare

| ID | Questione | Proposta |
|---|---|---|
| D-C.1 | File della comunità di Zed | Come nella tabella: tolti FUNDING, CODEOWNERS, renovate, actionlint, zizmor e i modelli delle discussioni; modelli di issue e PR, CONTRIBUTING e CODE_OF_CONDUCT riscritti per SpecWeave |
| D-C.2 | Workflow di Zed | Tolti tutti; CI di SpecWeave valutata dopo la pubblicazione |
| D-C.3 | `AGENTS.md` di Zed | Tolti entrambi |
| D-C.4 | Sicurezza | `SECURITY.md` con le segnalazioni private di GitHub |
| D-C.5 | Versione | Numerazione propria dalla **0.1.0**: SpecWeave è un prodotto nuovo e la 1.36 è quella di Zed. Unico costo: a ogni aggiornamento da Zed la riga della versione in `crates/zed/Cargo.toml` va tenuta nostra. Alternativa: seguire Zed (prima release 1.36.1) |
| D-C.6 | Linux | Prima release solo per Windows; Linux nella versione successiva, dopo una prova su un desktop Linux |
| D-C.7 | Aggiornamenti | `auto_update` acceso dalla prima release pubblica |

### Lotto C come realizzato

- Tolti: `FUNDING.yml`, `CODEOWNERS`, `renovate.json`, `actionlint.yml`, `zizmor.yml`, i modelli delle discussioni, i 48 workflow, il modello di crash di Zed, `AGENTS.md` e `docs/AGENTS.md`.
- Nuovi o riscritti: modello di segnalazione di problema e `config.yml` (collegamento alle segnalazioni private), modello delle PR, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md` (Contributor Covenant 2.1), `SECURITY.md`.
- Versione **0.1.0** in `crates/zed/Cargo.toml`; `auto_update` acceso.
- Trovato durante il lotto: gli aggiornamenti erano ancora bloccati da `ZED_UPDATE_EXPLANATION` in `.cargo/config.toml` (passo 1b, quando sarebbero arrivati da Zed), quindi la modifica della PR #31 non sarebbe mai partita. Tolta la variabile; il test che verificava il blocco è sostituito da uno che verifica che il controllo chieda le release di `ilmuratore/specweave` all'API di GitHub e che i canali non stabili non abbiano release.
- La versione dell'applicazione arriva agli agenti nel protocollo ACP: con 0.1.0 va provato che Claude Agent e Codex funzionino come prima.

## Pubblicazione (2026-12-27)

- Repository pubblico; segnalazioni private delle vulnerabilità attive.
- Release [`v0.1.0`](https://github.com/ilmuratore/specweave/releases/tag/v0.1.0) con `SpecWeave-x86_64.exe` (117 MB), creato con `script/bundle-windows.ps1` da `main` in circa 23 minuti con 4 compilatori.
- Nota per le build: senza file di paging su Windows il limite delle prenotazioni di memoria è uguale alla RAM, e 8 compilatori in modalità rilascio lo superano anche con 64 GB; con il file di paging attivo, o con `CARGO_BUILD_JOBS=4`, la build va a buon fine.

