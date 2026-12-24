# Passo 2 — Motore documenti

Stato: **approvato** il 2026-12-24, con le decisioni D-2.1–D-2.6; **implementato** e provato su Linux, da provare su Windows.

## Obiettivo

Dentro SpecWeave, cercare nella biblioteca `torven-docs`, aprire la pagina trovata e copiare la citazione nel formato di GOVERNANCE di Torven, per esempio `intel-sdm-vol3a` rev. 093 §13.5.4, senza uscire dall'editor.

`torven-docs` è l'unica fonte documentale di SpecWeave: contiene i PDF esterni del catalogo e la documentazione di Torven (vedi "Documentazione di Torven").

## Cosa vede l'utente

1. **Impostazione** `specweave.docs.library`: percorso del clone locale di `torven-docs` (per esempio `E:\torven-docs`). Senza impostazione il pannello mostra come configurarla.
2. **Pannello "Docs"** (dock, come il pannello del progetto):
   - stato della biblioteca: documenti nel catalogo, indicizzati, da indicizzare, con errori; avanzamento e annullamento dell'indicizzazione;
   - casella di ricerca con filtri per vendor, insieme (`set`), tipo (`kind`) e rilevanza;
   - risultati per pagina: titolo, revisione, pagina, sezione e un estratto con i termini evidenziati.
3. **Lettore PDF** (scheda dell'editor): si apre alla pagina del risultato; pagina precedente e successiva, vai a pagina, zoom, indice dei segnalibri del PDF.
4. **Citazione**: comando "Copy Citation" nel risultato e nel lettore, per esempio `intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400). La sezione si ricava dai segnalibri del PDF; se manca resta solo la pagina.
5. **Comandi della palette**: `docs: search`, `docs: reindex library`, `docs: open document`.

## Misure che guidano le scelte

Misure fatte il 2026-12-24 sulla biblioteca reale (232 documenti, 77.189 pagine, 604 MB):

| Estrattore | Tempo, Intel SDM vol. 3A (528 pagine) | Qualità del testo |
|---|---|---|
| `lopdf` 0.48 (vecchio SpecWeave) | 0,6 s | Parole spezzate ("encryp ted", "dete rmining") e niente a capo: la ricerca di "encrypted" non trova la pagina |
| PDFium 162 (motore PDF di Chrome) | 1,0 s | Testo corretto, a capo conservati |

Con PDFium l'intera biblioteca si estrae in 131 s su un core; 34 pagine senza testo (immagini); 141 milioni di caratteri.

## Architettura

Due crate nuovi, nessuna logica nei crate di Zed:

| Crate | Contenuto |
|---|---|
| `specweave_docs` | Motore senza interfaccia: lettura e verifica di `catalog.json`, estrazione con PDFium, indice SQLite FTS5, ricerca, citazioni |
| `specweave_docs_ui` | Pannello Docs, lettore PDF, impostazioni, azioni |

Punti di contatto con Zed (da aggiungere alla tabella del TRACKER): registrazione dei due crate in `crates/zed` (inizializzazione, pannello nel dock), dipendenze del workspace in `Cargo.toml`, predefiniti in `assets/settings/default.json`, voce di menu.

### Dati

- Indice in un database SQLite nella cartella dati di SpecWeave (`docs/index.db`), con `sqlez`, il wrapper SQLite già usato da Zed; FTS5 è già compilato nel SQLite incluso.
- Tabelle: `documents` (id, revisione, sha256, percorso, metadati del catalogo, stato dell'indice), `pages` (documento, numero, testo), `sections` (documento, pagina iniziale, livello, titolo dal segnalibro), `pages_fts` (FTS5 su testo e titolo, tokenizzatore `unicode61` senza diacritici, ordinamento BM25).
- Stima: circa 140 MB di testo più l'indice FTS.

### Indicizzazione

- Legge `catalog.json` (schema `schema` del file) e confronta ogni voce con l'indice: si reindicizza solo ciò che è nuovo o con SHA-256 cambiato; le voci tolte dal catalogo si tolgono dall'indice.
- Verifica il file prima di indicizzarlo: esistenza, puntatore Git LFS non scaricato (`git lfs pull` mancante), SHA-256 diverso dal catalogo. Ogni problema è uno stato visibile nel pannello, non un errore silenzioso.
- Gira in un thread in background con avanzamento e annullamento; un documento alla volta, con commit per documento, così un'interruzione non perde il lavoro fatto.

### Ricerca e citazione

- Parole, frasi tra virgolette e prefissi (`micro*`); la query dell'utente viene convertita in una query FTS5 sicura, senza sintassi FTS5 libera.
- Risultato: documento, pagina, sezione, estratto (`snippet` di FTS5).
- Citazione: `` `id` rev. <revision> §<sezione> (p. <pagina>) ``. Il numero di sezione si prende dal titolo del segnalibro più profondo che inizia alla pagina o prima; senza numero, o senza segnalibri, resta `(p. <pagina>)`.

### PDFium

- Libreria: `pdfium-render` (MIT o Apache-2.0) e i binari precompilati `bblanchon/pdfium-binaries` (PDFium BSD-3-Clause, pacchetto MIT), con versione e SHA-256 fissati, come ConPTY nello script Windows.
- Distribuzione: `pdfium.dll` accanto a `SpecWeave.exe` nell'installer; `lib/libpdfium.so` nel pacchetto Linux; per `cargo run`, `script/download-pdfium` la scarica in `target/`.
- Se PDFium manca, il pannello lo dice e la ricerca sull'indice esistente continua a funzionare; solo indicizzazione e lettore richiedono PDFium.

## Documentazione di Torven

Destinazione: alla prima alpha pubblica, o alla fine di K7, la documentazione si sposta dal repository `torven` a `torven-docs`, che ne diventa l'unica sede. Fino ad allora:

- La documentazione si scrive in `torven`, dove la verificano i controlli `cargo xtask docs-*` (fatti, simboli, freschezza, storia Git) e dove `docs/generated/` viene generata dal codice.
- `torven-docs/torven/` ne contiene uno **specchio** in sola lettura: copia esatta di `docs/` a un commit di `torven`, registrato in `torven/SOURCE.json` (commit, data, ramo). Lo aggiorna a mano `tools/sync_torven.py` di `torven-docs`, da un clone locale e pulito di `torven`, dopo ogni merge su `main`.
- SpecWeave legge solo `torven-docs`: indicizza i Markdown dello specchio (sezioni dai titoli) insieme ai PDF e mostra il commit di origine e la data dello specchio.
- Citazione di un documento interno: `` `docs/adr/ADR-9101.md` §<titolo> (torven <commit>) ``.

Alla migrazione, in una milestone di Torven: lo specchio diventa l'originale, gli `xtask` di Torven leggono il percorso di `torven-docs`, la GOVERNANCE di Torven si aggiorna e lo script di specchio si elimina.

## Test

- `specweave_docs`: catalogo (voce valida, campi mancanti, id duplicati), stati dei file (mancante, puntatore LFS, SHA-256 diverso), indicizzazione incrementale, conversione delle query, citazioni con e senza segnalibri, annullamento.
- Fixture: due PDF piccoli generati per il test (pochi KB, con segnalibri), nel repository. I test che usano PDFium la trovano con `script/download-pdfium`; senza, falliscono con un messaggio che lo dice.
- `sync_torven.py`: copia esatta (file nuovi, cambiati, rimossi), rifiuto di un clone con modifiche non committate, `SOURCE.json`.
- Prova su Windows: indicizzazione completa di `torven-docs`, ricerca nei PDF e nei Markdown, apertura di una pagina, citazione.

## Dal vecchio SpecWeave

Si riprendono le idee già validate: indicizzazione incrementale per SHA-256, stati espliciti dei file, annullamento e avanzamento. Il codice invece non si porta: `lopdf` è stato scartato dalla misura qui sopra; lo schema di 31 tabelle è sovradimensionato; `rusqlite` e `OperationHandle` sono sostituiti da `sqlez` e dai task di GPUI già presenti in Zed.

## Fuori dal passo 2

- Strumenti per l'agente (ricerca e lettura delle pagine con citazione): decisione D-2.1.
- Lettura strutturata della documentazione di Torven (decisioni, gate, tracciabilità) e codice di riferimento: passo 4.
- Ricerca semantica con embedding: passo 3, con il motore AI locale.
- OCR delle pagine senza testo.

## Decisioni

| ID | Questione | Proposta |
|---|---|---|
| D-2.1 | Strumenti per l'agente in questo passo | Sì: due strumenti, `docs_search` e `docs_read_page`, così l'agente di SpecWeave (anche con Claude o altri modelli cloud) cerca e cita la biblioteca. Costo contenuto, perché usano lo stesso motore |
| D-2.2 | Estrattore e lettore | PDFium per entrambi, distribuito con l'applicazione |
| D-2.3 | Lettore | Una pagina alla volta con navigazione, zoom e segnalibri; evidenziazione dei termini sulla pagina e scorrimento continuo in un passo successivo |
| D-2.4 | Biblioteche | Una sola biblioteca configurabile (`torven-docs`); più biblioteche quando servirà `torven-refs` |
| D-2.5 | Documentazione di Torven | Specchio in `torven-docs/torven/`, aggiornato a mano con `tools/sync_torven.py` fino alla migrazione |
| D-2.6 | Formato dei documenti indicizzati | PDF dal catalogo e Markdown dello specchio; gli SVG e i JSON dello specchio si copiano ma non si indicizzano |

## Note di implementazione

- **Concorrenza di PDFium:** `pdfium-render` serializza le singole chiamate, ma documenti usati da più thread mandano PDFium in crash (riprodotto da `concurrent_pdf_operations_are_safe`). Il motore tiene un lock per l'intera operazione; l'istanza è unica per processo (`OnceLock`), perché rilasciarne una chiude la libreria per tutte.
- **Strumenti dell'agente:** Zed non ha un punto d'estensione per gli strumenti integrati; `agent::register_additional_tools` è un aggancio di poche righe nel crate `agent`, e gli strumenti stanno in `specweave_docs_agent`.
- **Numeri di sezione:** si riconoscono senza regex (`12.11.1`, `A.1`): la `regex` del workspace è compilata senza le classi Unicode.
- **Schema dei profili:** i nomi degli strumenti sono elencati nello schema JSON dei profili (`additionalProperties: false`), quindi `docs_search` e `docs_read_page` sono aggiunti anche lì.
