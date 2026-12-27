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

1. Alzare la versione in `crates/zed/Cargo.toml` (oggi 1.36.0, ereditata da Zed): l'aggiornamento parte solo se il tag è più alto della versione installata.
2. Creare i pacchetti con `script/bundle-windows.ps1` e `script/bundle-linux`.
3. Creare su GitHub la release `v<versione>` (non pre-release) e allegare `SpecWeave-x86_64.exe` e `specweave-linux-x86_64.tar.gz`, con questi nomi.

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
