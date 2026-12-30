# Passo 6 — Codice di riferimento e plugin

Stato: **approvato** il 2026-12-29 (decisioni D-6.1–D-6.10). Sostituisce la prima stesura dello stesso giorno, che mescolava SpecWeave con un progetto che lo usa. Cinque lotti: 6a–6e, tutti realizzati; 6b diviso in 6b-1 (motore), 6b-2 (più biblioteche, interfaccia e strumenti per gli agenti), e 6b-3 (rimandi dall'editor), tutti realizzati. Le prove su Windows con una biblioteca vera si fanno alla fine del passo.

## Obiettivo

SpecWeave resta uno strumento generico. Questo passo gli dà quattro capacità che ogni progetto può usare:

1. **biblioteche di codice di riferimento**, accanto a quelle di documenti: codice sorgente di altri progetti, cercato e citato come oggi si citano i manuali;
2. **classi di licenza** per ogni voce di una biblioteca;
3. **biblioteche consentite per ruolo**: il file di progetto dice cosa può leggere ciascun ruolo, e SpecWeave lo applica;
4. un **flusso clean room** generico: chi legge codice con licenza copyleft ne scrive una specifica, chi implementa lavora solo da quella.

Il resto, cioè quello che serve a un progetto o a un tipo di lavoro particolare (per esempio lo sviluppo di driver), arriva come **plugin** (lotto 6e). Un progetto può così avere la sua versione di SpecWeave: lo stesso programma, con i plugin del progetto installati. Nel repository di SpecWeave restano solo il programma e il meccanismo dei plugin; i plugin di un progetto stanno con il progetto.

## Lotto 6a — biblioteche di codice di riferimento

Una biblioteca di codice è un repository con un `catalog.json`, come le biblioteche di documenti, e i sorgenti fissati a un commit. Ogni voce dichiara:

```json
{
  "id": "edk2-xhci",
  "project": "EDK2",
  "url": "https://github.com/tianocore/edk2",
  "commit": "<40 cifre>",
  "paths": ["MdeModulePkg/Bus/Pci/XhciDxe"],
  "license": "BSD-2-Clause-Patent",
  "class": "permissive"
}
```

- `class` vale `permissive` o `copyleft` ed è il dato che usano i ruoli (6c). Una voce senza `class`, o con una licenza che SpecWeave non riconosce, non si indicizza. La licenza si verifica per file, non solo per progetto.
- Si scaricano solo i percorsi elencati in `paths` (sparse checkout), per non indicizzare interi progetti.
- Uno script aggiorna la copia al commit del catalogo e rifiuta modifiche locali. Ogni voce porta il suo `LICENSE`.
- Il contenuto di una biblioteca lo decide il progetto che la usa, non SpecWeave.

**6a come realizzato:**

- Il catalogo ha `"schema": 1`, `"kind": "code"`, `"name"` (il nome con cui il file di progetto lo cita) e la lista `entries`. Il catalogo di una biblioteca di documenti resta com'è: ciascuno dei due motori rifiuta il catalogo dell'altro con un messaggio chiaro.
- `specweave_docs::refs` legge il catalogo (`CodeLibrary::load`). Un catalogo malformato (schema, `kind`, nome, id doppi) è un errore. Una voce non valida non blocca le altre: resta fuori dall'indice con il motivo (`rejected`). Sono controllati id (minuscole, cifre, `-`, `_`, `.`), url (`https://`, oppure `file://` per le copie locali), commit di 40 cifre esadecimali minuscole, percorsi relativi, non vuoti, senza `..` e senza doppioni, licenza e classe.
- La classe si ricava dall'espressione SPDX (`license_class`): `A OR B` è permissiva se lo è uno dei due lati, `A AND B` è copyleft se lo è uno dei due, `WITH` non cambia la classe. Le liste delle licenze sono chiuse: una licenza che non conoscono rende la voce non indicizzabile. Le licenze copyleft deboli (LGPL, MPL, EPL) contano come copyleft. Una voce può dichiararsi copyleft anche con una licenza permissiva (è più restrittivo), mai il contrario.
- `script/sync-refs BIBLIOTECA` (su Windows `python script\sync-refs BIBLIOTECA`) scarica ogni voce valida in `sources/<id>` con un clone parziale, al commit del catalogo. Si scaricano solo i file dei percorsi della voce e i file di licenza alla radice del progetto (`LICENSE*`, `LICENCE*`, `COPYING*`, `NOTICE*`, `LICENSES/`): lo script costruisce un indice git con quei soli file e lo porta sul disco, mentre `HEAD` resta al commit. Git non elenca mai il resto del progetto, così non danno problemi su Windows né i nomi che non ammette (per esempio con `:`), né quelli che differiscono solo per maiuscole e minuscole. Le «modifiche locali» si cercano solo nei percorsi della voce, confrontando i file con l'indice. Le copie fatte da versioni precedenti dello script, con un checkout sparse, si convertono senza riscaricarle; i download si riprovano fino a tre volte e una copia parziale si cancella anche con i file in sola lettura che git lascia su Windows. Non tocca una copia con modifiche locali né una cartella che non ha creato lui (segno in `.git/specweave-refs.json`); toglie le copie delle voci uscite dal catalogo, solo se le ha create lui. Con `--check` non cambia niente e dice lo stato di ogni voce. Avvisa se `sources/` non è ignorata dal repository della biblioteca.
- `CodeLibrary::check` verifica la copia di una voce: scaricata, al commit giusto, con tutti i percorsi; in una voce permissiva, ogni file che dichiara nell'intestazione (`SPDX-License-Identifier`) una licenza copyleft o sconosciuta è un problema. Un file senza dichiarazione prende la licenza della voce. I collegamenti simbolici non si seguono. È quello che userà l'indice del lotto 6b prima di indicizzare.
- Test: classi delle espressioni, voci valide e scartate con il motivo, cataloghi malformati, controllo delle copie (`refs/tests.rs`); per lo script, nove casi con repository git locali come progetti (`script/test-sync-refs`): download parziale, nuova esecuzione, nuovo commit, modifiche locali, voci tolte, cartelle estranee, percorso mancante, voci non valide, catalogo malformato.

## Lotto 6b — indice e ricerca del codice

- **Più biblioteche** (emenda D-2.4): le impostazioni elencano più biblioteche per nome; il file di progetto dice quali usa il progetto. Ogni biblioteca ha il suo indice.
- **Codice sorgente** come nuovo tipo di documento, accanto a PDF e Markdown: C, header, Rust e assembly. Il codice si divide per funzione, struttura e macro con tree-sitter, che Zed ha già. FTS5 indicizza gli identificatori (spezzati su `_` e sulle maiuscole) e il testo; gli embedding del passo 3c restano facoltativi per il codice.
- **Strumenti** per l'agente e per il server MCP: `refs_search` (per testo o identificatore) e `refs_read` (un intervallo di righe con il contesto della funzione). Le citazioni hanno la forma `id@commit:percorso:righe`, con il commit di 40 cifre, così restano valide quando la biblioteca si aggiorna.
- **Rimandi**: da un identificatore nel codice aperto, alle sezioni dei documenti e alle funzioni delle biblioteche di codice che il ruolo può leggere.

**6b-1 come realizzato** (il motore, senza interfaccia):

- `CodeIndex` è l'indice di una biblioteca di codice, in un file SQLite suo (dominio di migrazione `specweave_refs`), separato da quello dei documenti. Tabelle: voci, file (con il testo intero, così la lettura non dipende dalla copia scaricata), pezzi e FTS5 sui pezzi con tre colonne: nome, parole degli identificatori e testo.
- I pezzi (`refs/chunks.rs`): per C (`.c`, `.h`) funzioni, `struct`, `union`, `enum`, `typedef`, macro e dichiarazioni, anche dentro `#ifdef` ed `extern "C"`; per Rust funzioni, tipi, `trait`, `const`, `static` e `macro_rules!`, con i metodi chiamati `Tipo::metodo` e gli elementi dei moduli `modulo::nome`. I commenti e gli attributi subito prima di un elemento ne fanno parte. Il resto del file, e i file di altri linguaggi, vanno in pezzi di al massimo 60 righe senza righe vuote ai bordi: ogni riga con del testo sta in un solo pezzo.
- Le parole degli identificatori in camel case si indicizzano anche spezzate (`XhcCreateUsbHc` si trova con `create usb`); quelli con `_` li spezza già il tokenizer.
- Aggiornamento voce per voce: una voce non scaricata, a un altro commit o senza un suo percorso esce dall'indice con il motivo, così nessuna citazione nomina un commit da cui il codice non viene; le voci scartate dal catalogo compaiono fra i problemi; una voce invariata (commit, licenza, classe, percorsi e versione dell'indicizzatore) non si rilegge. Restano fuori i file binari, quelli non UTF-8 e quelli sopra 1 MiB.
- **Classe per file:** un file prende la classe della sua voce, oppure copyleft se nell'intestazione dichiara una licenza copyleft o sconosciuta. Il filtro del lotto 6c lavorerà quindi file per file: un file GPL dentro una voce BSD non lo vede chi è limitato al codice permissivo.
- Ricerca (`CodeIndex::search`): prima il pezzo con il nome identico alla domanda, poi bm25 con peso 10 sul nome, 2 sulle parole, 1 sul testo; filtro per voce e per classe. Lettura (`CodeIndex::read`): righe chieste, oppure con la sola riga iniziale il pezzo che la contiene; al massimo 400 righe.
- Strumenti in `tools.rs`, condivisi da agente integrato e server MCP come gli altri: `refs_search` e `refs_read`, con citazioni `id@commit:percorso:righe`. Un file che il lettore non può vedere ha la stessa risposta di un file che non esiste, e una ricerca non lo nomina. La registrazione per gli agenti è nel 6b-2.
- Test: divisione in pezzi di C, Rust e altri file, ogni riga in un solo pezzo, parole dei nomi (`refs/chunks/tests.rs`); indicizzazione, ricerca per nome, parole e testo, voce invariata, classe per file e filtro, lettura di un pezzo e limite di lunghezza, voce a un altro commit, voci tolte, file esclusi, aggiornamento interrotto (`refs/index/tests.rs`).

**6b-2 come realizzato:**

- Impostazione `specweave.docs.code_libraries`: l'elenco delle cartelle delle biblioteche di codice, accanto a `library` (la biblioteca di documenti, che resta una). Il comando `docs: add code library` aggiunge una cartella; `docs: reindex` e l'interruzione valgono per i documenti e per il codice.
- `RefsStore` (`specweave_docs_ui`): un indice per biblioteca in `docs/refs/` nella cartella dei dati di SpecWeave, con il nome ricavato dal percorso della cartella, così si conosce dalle sole impostazioni. Aggiorna gli indici in un thread suo quando cambiano le impostazioni o con `docs: reindex`. Gli id delle voci sono unici fra tutte le biblioteche, perché le citazioni nominano le voci per id: una biblioteca che ripete un id di una precedente resta non consultabile, con il motivo.
- Il pannello della documentazione ha una riga per biblioteca di codice (voci e file indicizzati, oppure il motivo per cui non è consultabile), l'avanzamento e, a richiesta, le voci non indicizzate; senza biblioteche, il pulsante per aggiungerne una.
- Agente integrato: `refs_search` e `refs_read` ci sono quando è configurata almeno una biblioteca di codice. Server MCP `specweave-docs`: SpecWeave lo avvia con `--refs <indice>` per ogni biblioteca, letti al momento dell'avvio; senza biblioteche gli strumenti `refs_` non sono offerti. I profili predefiniti dell'agente integrato accendono gli strumenti nativi e spengono le copie MCP, come per `docs_`. `refs_search` cerca in tutte le biblioteche insieme: prima i nomi identici alla domanda, poi l'ordine di bm25; `refs_read` legge dalla biblioteca che ha la voce.
- **Finché non c'è il lotto 6c, tutti gli agenti vedono solo il codice permissivo**, sia l'agente integrato sia quelli esterni: il codice copyleft arriva solo con le biblioteche per ruolo, così non può raggiungere per errore chi implementa.
- Le istruzioni per gli agenti (prompt `library` e istruzioni del server MCP) spiegano gli strumenti `refs_` e la citazione del codice; il codice mostra come hanno fatto altri, l'autorità sull'hardware resta nei manuali.
- Test: argomenti del server MCP, strumenti `refs_` elencati e serviti solo con biblioteche, codice copyleft nascosto (`specweave_docs_mcp`); due biblioteche indicizzate e lette insieme, id ripetuto, nessuna biblioteca (`refs_store/tests.rs`); comando del server con gli indici e profili predefiniti (`specweave_docs_agent`); ricerca e lettura su più indici (`refs/index/tests.rs`).

**6b-3 come realizzato:**

- Comando `docs: look up`: prende il testo selezionato nell'editor attivo, o la parola sotto il cursore, apre il pannello della documentazione e lo cerca. Il pannello mostra, dopo i documenti, i pezzi delle biblioteche di codice (tipo, nome, voce, file e riga, frammento), con il pulsante per copiare la citazione; un clic apre il file della copia scaricata (`sources/<id>/…`) alla prima riga del pezzo.
- **Il pannello mostra solo codice permissivo**, delle biblioteche che il file di progetto lascia leggere a chi non ha un ruolo: l'editor del maintainer è anche quello in cui si scrive il codice, e il codice copyleft resta ai ruoli che lo leggono, attraverso i loro agenti. Un file di progetto non valido non dà biblioteche di codice, come per gli agenti.
- La ricerca nel codice segue le regole di `refs_search` (nome identico per primo, poi bm25); la ricerca nei documenti resta quella di prima, e un errore delle biblioteche di codice non la blocca.

## Lotto 6c — biblioteche consentite per ruolo

Il file di progetto dice cosa può leggere ogni ruolo:

```yaml
libraries: [docs, refs]
roles:
  analyst:
    agent: claude-acp
    libraries: [docs, refs]
  implementer:
    agent: codex-acp
    libraries: [docs, refs:permissive]
```

- `refs:permissive` limita la biblioteca alle voci con `class: permissive`. Un ruolo senza `libraries` vede solo la biblioteca principale, come oggi: nessun ruolo riceve codice copyleft senza una scelta esplicita.
- SpecWeave applica il limite dentro il motore: il server MCP avviato per un ruolo apre solo gli indici consentiti, e `refs_search` non restituisce né nomina le voci escluse. Non basta un'istruzione nel prompt, perché un agente può ignorarla.
- La conversazione di un ruolo non si inoltra con «Invia a…» a un ruolo con meno biblioteche: passa solo un documento rivisto (6d).
- Limite: SpecWeave non impedisce a un agente di leggere file fuori dalla biblioteca con i suoi strumenti di sistema. Il clone di una biblioteca copyleft va tenuto fuori dalle cartelle che apre chi implementa, e il progetto deve scriverlo nelle sue regole.

**6c come realizzato:**

- File di progetto, schema 2 (lo schema 1 resta valido e non ha biblioteche): `libraries` in cima elenca le biblioteche del progetto per il nome del loro catalogo; `libraries` di un ruolo elenca quelle che il ruolo legge, ciascuna con `:permissive` se ne legge solo il codice permissivo. Sono errori: `libraries` con lo schema 1, nomi ripetuti, un suffisso diverso da `:permissive`, una biblioteca di un ruolo che `libraries` in cima non elenca.
- La regola (`specweave_project::code_access`): un ruolo senza `libraries` non legge biblioteche di codice; una biblioteca che il progetto non elenca non la legge nessuno; senza file di progetto, o per un agente senza ruolo, solo il codice permissivo. Il codice copyleft richiede quindi sempre una scelta esplicita in un ruolo. Un file di progetto non valido non dà biblioteche di codice a nessuno, perché un errore di battitura non deve allargare l'accesso.
- Ogni agente riceve solo le sue biblioteche, ciascuna con il suo limite: l'agente integrato (id `Zed Agent`) le riceve negli strumenti quando inizia la conversazione; un agente esterno riceve il server MCP con `--refs <indice>` (solo codice permissivo) o `--refs-all <indice>` (tutto) per le sole biblioteche che il ruolo legge. Per questo `agent_servers` ha un aggancio di poche righe, `register_mcp_command_adjuster`, con cui SpecWeave adatta il comando del proprio server all'agente che apre la sessione; il comando registrato non ha biblioteche di codice.
- Il testo di progetto dato a un agente dice quali biblioteche di codice legge.
- «Invia a…» dal pulsante sotto una risposta sa quale agente l'ha scritta: se quell'agente legge, in una biblioteca, più codice di quello scelto, la risposta non passa e SpecWeave chiede di passare una specifica rivista (6d). Il testo selezionato o copiato non ha un autore noto e passa come prima: è il limite di questo controllo.
- Test: regola di accesso, errori del file, passaggio fra agenti e testo di progetto (`specweave_project`); argomenti del server per biblioteca e classe (`specweave_docs_agent/src/access.rs`); `--refs-all` e codice copyleft servito solo così (`specweave_docs_mcp`); limiti diversi per biblioteca con lo stesso lettore (`refs/index/tests.rs`); lettura solo delle biblioteche consentite (`refs_store/tests.rs`).

## Lotto 6d — flusso clean room

1. **Analista**: legge documenti e codice di riferimento, anche copyleft, e scrive una **specifica funzionale** nella biblioteca dei documenti: comportamento, sequenze, stati, errori, casi particolari. Cita i documenti dove possibile; dove un comportamento viene solo dal codice di riferimento, lo descrive senza codice, nomi interni, commenti o struttura delle funzioni.
2. **Revisione della specifica**, da un ruolo diverso dall'analista: nessun frammento di codice e nessuna espressione copiata dal codice copyleft.
3. **Implementer**: scrive il codice dalla specifica, dai documenti e dal solo codice permissivo.
4. **Controllo di contaminazione**: un confronto fra il codice scritto e le voci copyleft lette dall'analista (sequenze di token normalizzate, identificatori rari, commenti), con un rapporto per chi rivede. Un risultato pulito non prova l'assenza di copia; un risultato sospetto si guarda a mano.
5. **Provenienza**: la specifica e il rapporto riportano gli id e i commit delle voci lette.

Il clean room riduce il rischio, non lo elimina, e non è un parere legale. Le regole sul riuso del codice di terzi le decide ogni progetto.

**6d come realizzato:**

- **Controllo di contaminazione** (`specweave_docs::refs::contamination`): confronto per *winnowing* (Schleimer, Wilkerson e Aiken, 2003, il metodo di MOSS) di sequenze di 24 token per il codice e di 10 parole per commenti e testo, con un'impronta tenuta ogni 8 sequenze. Tre tipi di corrispondenza: `verbatim` (stessi token, nomi compresi), `renamed` (stessi token dopo aver sostituito nomi, numeri e stringhe, come in una copia con i nomi cambiati; non si ripete dove c'è già `verbatim`), `comment` (stesse parole in commenti o nel testo di un documento). In più i nomi lunghi più di 12 caratteri che compaiono in al massimo due file di riferimento. Le parole chiave di C e Rust restano nella forma del codice, perché ne sono la struttura.
- **Strumento `refs_compare`**, per l'agente integrato e per il server MCP, con le biblioteche che il ruolo legge e i loro limiti: confronta file del progetto (codice, oppure una specifica in Markdown) con le voci indicate o con tutte. Il rapporto dà, per ogni file, le regioni con le righe e la citazione della fonte (`id@commit:percorso:righe`), mai il testo della fonte: non porta codice copyleft a chi lo legge. I percorsi relativi partono dalla prima cartella del progetto (agente integrato) o dalla cartella di lavoro del server (agenti esterni, che lo avviano nel progetto); al massimo 50 file, di al massimo 1 MiB.
- **Specifiche:** un documento Markdown con `kind: specification` nell'intestazione YAML. `refs_compare` controlla che l'intestazione abbia `sources` non vuoto e `review: approved` (altrimenti lo dice), e segnala i blocchi di codice, che una specifica non deve avere.
- **Modelli** in [`modelli/clean-room`](modelli/clean-room/SKILL.md): la skill `clean-room` (ruoli `analyst`, `reviewer`, `implementer`, in `metadata.roles`) e il modello di specifica. Un progetto li copia nella cartella `skills/` della sua biblioteca, e SpecWeave dà la skill agli agenti dei tre ruoli come le altre (passo 4b).
- Limiti dichiarati: un rapporto pulito non prova che non ci sia copia; una corrispondenza la giudica una persona, perché anche nomi e strutture presi da un manuale corrispondono; lo strumento non legge file fuori da quelli indicati.
- Test: copia diretta, copia con i nomi cambiati, implementazione indipendente (nessun risultato), specifica che ripete un commento e specifica con parole proprie, testo strano e file corti (`refs/contamination/tests.rs`); rapporto con citazione senza testo della fonte, controlli della specifica, lettore limitato al codice permissivo, lettura dei file (`refs/index/tests.rs`); strumento nel server MCP e nei profili predefiniti.

## Lotto 6e — plugin

Un plugin aggiunge a SpecWeave quello che serve a un progetto o a un tipo di lavoro, senza toccare il codice di SpecWeave. È una cartella con un manifesto, `plugin.json`, che può portare:

- **skills** per i ruoli, nel formato già usato dal passo 4b;
- **server MCP** con strumenti propri, come processi separati: è il modo in cui un plugin aggiunge funzioni (lettura di log, controlli, generatori), senza codice dentro SpecWeave;
- **task** di Zed (per esempio avvio di un emulatore con una certa configurazione) e modelli di file;
- **cataloghi** da aggiungere alle biblioteche e **regole di rimando** (6b) per il proprio dominio.

```json
{
  "name": "esempio-driver",
  "version": "0.1.0",
  "skills": ["skills/"],
  "mcp_servers": [{ "name": "esempio-tools", "command": "bin/esempio-tools" }],
  "tasks": "tasks.json",
  "catalogs": ["catalogs/refs.json"]
}
```

- I plugin si dichiarano nel file di progetto (`plugins:`) con il percorso, e stanno dove li tiene il progetto, anche in un repository privato. SpecWeave li installa come le skills: copia segnata, aggiornamento per impronta, rimozione solo di ciò che ha installato lui.
- Un plugin non vede più biblioteche di quelle del ruolo che lo usa (6c).
- Le estensioni di Zed restano disponibili (SW-D19) e sono un'altra cosa: servono all'editor (linguaggi, temi), non ai ruoli e alle biblioteche.

**6e come realizzato:**

- `plugin.json` (schema 1): `name` (minuscole, cifre, `-` e `_`), `version`, `skills` (la cartella delle skills, ciascuna nella sua cartella con `SKILL.md`), `tasks` (un file nel formato di `tasks.json` di Zed) e `mcp_servers`, ciascuno con `name`, `command`, `args`, `env` e `libraries`. Un `command` con `/` è un file del plugin, altrimenti un programma cercato nel `PATH`; `${plugin}` in `args` ed `env` è la cartella del plugin, perché gli agenti avviano i server nella propria. Percorsi fuori dal plugin, file mancanti, server con lo stesso nome o con il nome del server di SpecWeave sono errori.
- File di progetto, schema 2: `plugins` elenca le cartelle dei plugin, relative al repository o assolute (anche in un repository privato accanto). Due plugin con lo stesso nome, o con server MCP con lo stesso nome, tengono il primo; i problemi si segnalano.
- **Skills:** `project: sync skills` (e l'apertura dell'elenco degli agenti) copia le skills della biblioteca e poi quelle dei plugin, con le stesse regole del passo 4b; una skill con lo stesso nome in due fonti tiene la prima e lo segnala.
- **Server MCP:** arrivano agli agenti esterni attraverso un secondo aggancio in `agent_servers`, `register_mcp_server_provider`, solo per i progetti locali. Un server con `"libraries": true` riceve per ogni agente gli stessi `--refs` e `--refs-all` che il ruolo consente (6c), e nessun altro: un plugin non vede più biblioteche dell'agente che lo usa.
- **Task:** si aggiungono ai task del progetto quando si apre la cartella con il file di progetto e con `project: reload plugins`, ciascun file come una fonte sua, senza toccare i file dell'utente.
- **Plugin di prova** in [`modelli/plugin-esempio`](modelli/plugin-esempio/plugin.json): una skill, un task e un server MCP in Python (`plugin_arguments`) che restituisce gli argomenti con cui è stato avviato, così si vede quali biblioteche riceve ogni ruolo. Su Windows il programma può chiamarsi `python` o `py` invece di `python3`: va cambiato in `command`.
- **Biblioteche di codice dei plugin** (aggiunte con il 6b-3): `code_libraries` elenca cartelle del plugin con un `catalog.json` di tipo `code`. Si aggiungono a quelle delle impostazioni quando si apre la cartella con il file di progetto e con `project: reload plugins`, e si indicizzano come le altre; le copie si scaricano con `script/sync-refs` nella cartella della biblioteca.
- Limiti: i server MCP dei plugin non arrivano all'agente integrato, che è secondario (SW-D18); i task e le biblioteche di codice di un plugin tolto restano fino al riavvio di SpecWeave.
- Test: lettura del manifesto, errori, plugin di un progetto con percorsi relativi e assoluti, nomi ripetuti, plugin di prova valido (`specweave_project/src/plugins/tests.rs`); skills da più fonti (`skills.rs`); argomenti dei server con e senza biblioteche (`specweave_docs_agent/src/plugins.rs`). La registrazione dei task e l'arrivo dei server a un agente vero sono da provare su Windows.

## Dopo la prova su Windows (0.2.0)

La prova su Windows con una biblioteca di 122 voci e una revisione vera con Claude Agent ha portato queste modifiche:

- **`script/sync-refs`:** il checkout sparse non basta su Windows. Ora lo script scarica solo i file dei percorsi e le licenze, con l'indice descritto nel 6a, e converte le copie fatte con un checkout sparse svuotandole e ricostruendole dagli oggetti già scaricati, senza leggere il loro indice. `--check` riporta un errore su una voce senza fermarsi.
- **Avvio:** `RefsStore` apre subito gli indici dell'ultimo aggiornamento, che servono agli agenti finché il nuovo non finisce. Prima, un agente avviato durante l'indicizzazione non riceveva gli strumenti `refs_`.
- **`refs_search`:** se nessun pezzo ha tutte le parole, la ricerca riprova con una qualsiasi, i pezzi migliori prima, e lo dice. Lo stesso nel pannello.
- **Assembly:** i file `.s`, `.S`, `.asm` e `asm_*` si dividono per etichette globali e macro (GNU, NASM, MASM), con commenti e dichiarazioni (`.globl`, `.type`, `align`) subito prima; le etichette locali restano dentro. La versione dell'indicizzatore sale a 2, così gli indici si ricostruiscono.
- **`refs_compare`:** una sequenza con meno di 8 token diversi (5 parole nei commenti) non dà impronte, perché tabelle di costanti ed elenchi corrispondono a ogni altra tabella; una regione `renamed` vale con almeno 6 impronte. Per ogni file il rapporto elenca prima le voci con più impronte in comune (al massimo 5), poi le 12 regioni più forti, con quante ne restano.

## Test

- 6a: catalogo valido e invalido (licenza mancante o sconosciuta, commit non di 40 cifre, percorso fuori dalla voce); aggiornamento a un nuovo commit.
- 6b: divisione per funzione su fixture C e Rust piccole nel repository; ricerca di identificatori spezzati; citazione con commit e righe.
- 6c: un ruolo con `refs:permissive` non trova, non legge e non vede nominata una voce copyleft, né con `refs_search` né con `refs_read` né dal server MCP; un ruolo senza `libraries` vede solo la biblioteca principale.
- 6d: il controllo di contaminazione segnala una copia diretta e una copia con nomi cambiati di una fixture, e non segnala un'implementazione indipendente della stessa fixture.
- 6e: un plugin di prova con una skill, un server MCP e un task si installa, si aggiorna e si toglie; un manifesto invalido si segnala; un plugin non apre biblioteche negate al ruolo.
- Prova su Windows e Linux con una biblioteca di codice di prova.

## Decisioni

| ID | Questione | Proposta |
|---|---|---|
| D-6.1 | Biblioteche di codice | Repository con catalogo e sorgenti fissati al commit, come le biblioteche di documenti; il contenuto lo decide il progetto |
| D-6.2 | Classi di licenza | Due classi, `permissive` e `copyleft`, per voce; licenza verificata per file; voce senza classe non indicizzata |
| D-6.3 | Più biblioteche | Emenda D-2.4: più biblioteche per nome nelle impostazioni, il file di progetto elenca quelle del progetto |
| D-6.4 | Codice nell'indice | Nuovo tipo di documento, diviso per funzione con tree-sitter; embedding facoltativi |
| D-6.5 | Strumenti | `refs_search` e `refs_read`; citazione `id@commit:percorso:righe` |
| D-6.6 | Accesso per ruolo | Campo `libraries` per ruolo nel file di progetto (schema 2, lo schema 1 resta valido); limite applicato dal motore e dal server MCP, non dal prompt |
| D-6.7 | Clean room | Ruolo `analyst` distinto da chi implementa; specifica rivista da un terzo ruolo; controllo di contaminazione come rapporto, mai come via libera automatico |
| D-6.8 | Plugin | Cartella con `plugin.json`: skills, server MCP, task, cataloghi e rimandi; nessun codice caricato dentro SpecWeave |
| D-6.9 | Sede dei plugin | Con il progetto che li usa, anche privati; dichiarati nel file di progetto; nel repository di SpecWeave solo il meccanismo e un plugin di prova |
| D-6.10 | Ordine dei lotti | 6a, 6b e 6c insieme, poi 6d, poi 6e; 6e si può anticipare se un progetto ne ha bisogno prima |
