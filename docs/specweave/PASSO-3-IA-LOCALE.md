# Passo 3 — IA locale estrattiva

Stato: **approvato** il 2026-12-24, con le decisioni D-3.1–D-3.7.

## Obiettivo

Gli agenti (Claude, ChatGPT e l'agente integrato) chiedono alla biblioteca "dammi i passi che servono per X" e ricevono **paragrafi copiati 1:1 dai manuali**, ognuno con la sua citazione, scelti sulla RX 9070 XT da modelli locali. Il testo non viene mai generato né riassunto da un modello: un modello locale sceglie e ordina, il testo viene dall'indice. Così un offset, un bit o il nome di un registro non possono cambiare, e il risultato non dipende da quanto l'agente approfondisce.

## Misure che guidano le scelte

Sulla biblioteca reale (78.050 pagine, 141,9 milioni di caratteri, circa 35 milioni di token):

- Il testo di PDFium non separa i paragrafi e appiattisce le tabelle: nella tabella 12-7 dell'SDM una riga ("Processor Signature 12 4 …") continua su più righe di testo.
- Le posizioni del testo (segmenti di PDFium, circa 1 ms a pagina) bastano a ricostruirli: le righe di tabella cominciano alla colonna di sinistra (x ≈ 50) e continuano in quella della descrizione (x ≈ 290); i paragrafi della prosa sono separati da uno spazio verticale di circa 25 punti contro 11 fra le righe; intestazioni e piè di pagina stanno in fasce fisse e si ripetono a ogni pagina.

## Tre lotti

Ogni lotto è utilizzabile da solo, con la sua PR e la sua prova su Windows.

### 3a — Indice per paragrafo e `docs_extract`, senza modelli

- Estrazione con le posizioni: righe dai caratteri, blocchi dagli spazi verticali e dai rientri; righe di tabella intere (prima colonna più continuazioni), con la didascalia della tabella ("Table 12-7. …") collegata alle sue righe; intestazioni e piè di pagina ripetuti esclusi.
- Ogni paragrafo: documento, pagina, posizione, sezione, tipo (prosa, riga di tabella, titolo, nota), testo esatto, e se prosegue sulla pagina successiva.
- Markdown di Torven: un paragrafo per blocco (paragrafo, elemento di elenco, riga di tabella, blocco di codice).
- Strumento `docs_extract(question, limit)`: ricerca FTS5 sui paragrafi, poi per ogni paragrafo scelto aggiunge la didascalia della sua tabella e la continuazione sulla pagina seguente. Restituisce i paragrafi raggruppati per documento e pagina, ognuno con la citazione.
- Stima: circa 1,2 milioni di paragrafi; la reindicizzazione completa sale da 131 s a qualche minuto.

#### 3a come realizzato

Fatto su Linux, misurato sulla biblioteca reale (287 documenti, 78.050 pagine): 1.025.000 paragrafi circa, reindicizzazione completa in 210 s (131 s prima), indice da 254 a 714 MB, risposte di `docs_extract` fra 12 e 211 ms.

Scelte di realizzazione, entro il progetto approvato:

- **Righe dai caratteri, non dai segmenti.** Il testo dei segmenti di PDFium ripete un carattere al bordo fra due segmenti ("model, l, and stepping" invece di "model, and stepping") e costa quattro volte il testo della pagina. Le righe si costruiscono dai singoli caratteri (codice Unicode e riquadro), fra le interruzioni di riga di PDFium e nel suo ordine di lettura: il testo coincide con quello di `docs_read_page`, e le pagine su due colonne non si mescolano.
- **Parola spezzata a fine riga.** PDFium restituisce `U+0002` al posto di un trattino seguito da a capo. Nei paragrafi la parola si ricompone ("microcode"); nel testo delle pagine diventa trattino e a capo, come stampato. Così sparisce anche un difetto precedente: lo stesso carattere evidenziava i termini negli estratti di `docs_search`, che su 11.122 pagine mostravano `**` spuri.
- **Interlinea.** È il passo più piccolo, fra righe distanti almeno un'altezza di riga: una pagina di righe di tabella su una riga sola ha pochi passi di riga, e un passo tipico sarebbe lo spazio fra le righe.
- **Celle con più paragrafi.** Un paragrafo che inizia nella colonna dove proseguono le righe sopra, a destra di dove iniziano, è il paragrafo successivo della stessa cella e resta con la sua riga di tabella, separato da un a capo.
- **Intestazioni e piè di pagina:** righe dei margini ripetute, cifre a parte, su almeno 3 pagine; le intestazioni di capitolo si ripetono solo nel loro capitolo.
- **Indici e sommari esclusi:** le voci con i puntini di guida ("Figure 17-9. CPPC_ENABLE . . . 704") non entrano fra i paragrafi.
- **Titoli:** numero puntato ("12.11.1", "A.1"), maiuscola dopo il numero, spazio sopra; così "63 1 0" (bit di una figura) e "1.5 V supply" restano testo.
- **Contesto nella ricerca:** ogni paragrafo si cerca insieme al titolo della sua sezione e alla didascalia della sua tabella, con peso 0,5 contro 1 per il suo testo; il testo restituito resta solo il suo. Senza, una riga come "Header Version 0 4" non contiene le parole della domanda.
- **Citazione per sezione:** i passi si dividono per pagina e per sezione e citano il titolo sotto cui stanno; prima la citazione era l'ultimo segnalibro che inizia sulla pagina, quindi §17.6.4 per un paragrafo di §17.6.3.1.
- **Domanda:** basta una qualsiasi delle parole, senza le parole vuote (articoli, preposizioni) in inglese e in italiano, ordinate per pertinenza BM25.

**Approvata dal maintainer il 2026-12-25 (oltre il progetto):** quando la domanda trova la didascalia di una tabella, o almeno due sue righe, `docs_extract` restituisce la tabella intera, fino al titolo o alla tabella successiva, con le continuazioni "(Contd.)" sulle pagine seguenti, al massimo 80 paragrafi. È la regola che porta tutti i dieci campi della tabella 12-7 dell'SDM in una sola risposta.

Limiti noti: le etichette delle figure ("CPU", "BIOS") restano paragrafi; la prosa che segue una tabella senza un nuovo titolo o una nuova didascalia rientra nella tabella intera; una domanda in italiano trova i manuali in inglese solo con le parole tecniche comuni, come i nomi dei registri, ed è il compito del lotto 3c.

### 3b — Reranker locale con llama.cpp

- Un **reranker** dà a ogni paragrafo candidato un punteggio di pertinenza rispetto alla domanda; `docs_extract` prende i 60 migliori della ricerca FTS5 e restituisce i migliori secondo il reranker.
- Non serve indicizzare niente con il modello: lavora solo sui candidati di ogni domanda (qualche decina di millisecondi sulla GPU).

#### 3b come realizzato

Fatto su Linux; il reranker reale è provato qui sulla CPU, perché il container non ha GPU.

- **`llama-server` come processo figlio** (D-3.4 emendata dal maintainer il 2026-12-25): SpecWeave e il server MCP lo avviano alla prima `docs_extract`, su `127.0.0.1` con una porta libera e una chiave d'accesso casuale passata nell'ambiente, e lo tengono per la sessione. Lo legano a sé con `util::process::Child`: su Windows un job object lo chiude anche se SpecWeave termina in modo anomalo; su Linux si chiude con il processo che lo ha avviato, ma non se questo viene ucciso con `SIGKILL`. Un `llama-server` che termina o non risponde non si riavvia: `docs_extract` torna alla sola FTS5 e lo dichiara.
- **File fissati** in `specweave_docs::rerank`: llama.cpp b13712 (Vulkan, Windows e Linux) dalla release ufficiale e `ggml-org/Qwen3-Reranker-0.6B-Q8_0-GGUF`, la conversione del modello ufficiale Qwen fatta dai manutentori di llama.cpp (Qwen non pubblica un GGUF del reranker). Ognuno con URL e SHA-256.
- **`docs: download models`** scarica i due file nella cartella `models` accanto all'indice, verifica lo SHA-256 prima di rinominarli, e scompatta llama.cpp in una cartella temporanea spostata al suo posto solo alla fine: nessun reranker parte da una release scompattata a metà. Le cartelle dei modelli si controllano a ogni richiesta, quindi un download vale subito, anche per i server MCP già aperti.
- **Contesto per il reranker:** ogni candidato si legge con il titolo della sezione e la didascalia della tabella in cui sta. Senza, la riga "Loader Revision 20 4 …" prende 0,02; con il contesto le righe della tabella 12-7 prendono 0,99 e l'intestazione IPv6 0,12.
- **Intestazione del risultato:** "ordered by the local reranker" oppure "ordered by word matches only (motivo)".

Misure sulla biblioteca reale, con e senza reranker:

| Domanda | Senza reranker | Con reranker |
|---|---|---|
| how is CPPC enabled on AMD processors | §17.6.4 dell'APM e tre bollettini di sicurezza AMD | §17.6.3 "Enabling CPPC", §17.6.3.1, §17.6.4, §17.6.5 |
| x2APIC interrupt command register format | elenchi di MSR dell'SDM vol. 4 | capitoli APIC: AMD §16.11, SDM §13.12.9–13.12.10.1 |
| ACPI MADT local APIC structure flags | senza §5.2.12.2 | §5.2.12 MADT e §5.2.12.2 Local APIC |

Sulla CPU del container 60 candidati richiedono 20–38 s; la misura sulla RX 9070 XT si fa nella prova su Windows.

Non fatto in 3b: la sostituzione dei modelli dalle impostazioni (D-3.5), rinviata finché non serve un modello diverso.

### 3c — Ricerca semantica con embedding

- Un modello di **embedding** trova i paragrafi per significato, anche con parole diverse da quelle del manuale e con domande in italiano su manuali in inglese.
- I candidati di `docs_extract` diventano l'unione di FTS5 e vettori, poi il reranker sceglie.
- Calcolo una tantum in background su circa 35 milioni di token, poi incrementale; la durata va misurata sulla RX 9070 XT. Vettori ridotti a 256 dimensioni e quantizzati a 8 bit: circa 300 MB per 1,2 milioni di paragrafi, ricerca per scansione in poche decine di millisecondi.

#### 3c come approvato (2026-12-25)

Misura sulla RX 9070 XT (`llama-bench`, Qwen3-Embedding-0.6B Q8_0, Vulkan): 13.300 token/s su testi da 128 token, 19.300 da 256, 29.600 da 512. Con titolo e didascalia la biblioteca fa circa 55 milioni di token: 30–50 minuti la prima volta, poi solo i documenti nuovi o cambiati.

- Elaborazione in sottofondo dopo l'indicizzazione, un documento alla volta, interrompibile e ripresa da dove era arrivata, con l'avanzamento nel pannello; nel frattempo `docs_extract` funziona come nel 3b.
- Vettori di 256 dimensioni a 8 bit nell'indice (circa 270 MB), caricati in memoria alla prima domanda da ogni processo che usa `docs_extract` e confrontati tutti con la domanda.
- Candidati del reranker: i 60 migliori per parole e i 60 migliori per significato.
- Un secondo `llama-server` con il modello di embedding per processo; `llama-server` usa solo la prima scheda Vulkan (la RX 9070 XT; la grafica integrata del Ryzen è la seconda), anche per il reranker.
- `docs: download models` scarica anche Qwen3-Embedding-0.6B Q8_0 ufficiale di Qwen, controllato con lo SHA-256.

#### 3c come realizzato

Fatto su Linux; il modello reale è provato qui sulla CPU.

- `specweave_docs::llm` (prima `rerank`): `LocalModels` tiene due `llama-server`, uno con il reranker e uno con Qwen3-Embedding-0.6B (`--embeddings --pooling last`), entrambi con `--split-mode none --main-gpu 0`. `LocalModels::help` prepara ogni `docs_extract`: il reranker e la domanda come vettore, o il motivo per cui mancano.
- Indice, migrazione 4: tabella `vectors` (un BLOB di 256 byte per paragrafo, cancellato con il suo paragrafo) e `vector_model` con lo SHA-256 del modello; se cambia modello, i vettori vecchi si cancellano prima di ricalcolarli.
- `Index::embed_paragraphs` elabora 128 paragrafi per volta, ciascun gruppo salvato da solo, con un cursore sull'id: interrotta, riprende da dove era arrivata. Il testo elaborato è quello che legge il reranker: titolo, didascalia e paragrafo. SpecWeave la avvia dopo ogni indicizzazione solo se mancano vettori, e dopo `docs: download models`; il pannello mostra l'avanzamento e il pulsante per fermarla.
- La ricerca per significato si attiva quando tutti i paragrafi hanno il vettore: prima, `docs_extract` funziona come nel 3b e dice quanti paragrafi sono pronti. Ogni processo carica i vettori alla prima domanda e li rilegge solo se cambiano.
- Candidati: i migliori per parole e i più vicini per significato, fino a 60 ciascuno; li ordina il reranker, o senza reranker la fusione delle due classifiche (1 / (60 + posizione) in ciascuna).
- Prima riga del risultato: come i paragrafi sono stati trovati (per parole e per significato, o solo per parole e perché) e ordinati.
- Prova su Windows: con 4 posti in `llama-server` l'elaborazione andava a circa 180 paragrafi al secondo (9.000–10.000 token/s), perché ogni passaggio conteneva solo 4 paragrafi corti. `llama-batched-bench` sulla RX 9070 XT, 32 testi da 64 token insieme: 14.100 token/s. I due `llama-server` usano 32 posti con un solo contesto condiviso di 8.192 token (`--kv-unified`): la memoria video resta quella di prima, e le richieste che non ci stanno aspettano il loro turno. Nell'uso reale sulla RX 9070 XT l'elaborazione è passata da circa 180 a circa 500 paragrafi al secondo: tutta la biblioteca (1.136.000 paragrafi) richiede circa 40 minuti la prima volta. Con la domanda in italiano sul microcodice, Claude Agent ha ricevuto da `docs_extract` la tabella 12-7 completa.

### 3d — Valutazione (archiviato il 2026-12-26)

Archiviato (SW-D26): la ricerca funziona nelle prove reali e la misura servirebbe solo per cambiarla. La proposta resta qui per quando servirà.


Banco di prova dalle citazioni verificate di Torven (argomento → sezione esatta del manuale), per misurare quante volte `docs_extract` porta la sezione giusta fra i primi risultati, con sola ricerca per parole, con il reranker e con gli embedding. Solo se i numeri mostrano lacune, addestramento di reranker ed embedding su coppie domanda–paragrafo della biblioteca, con una parte del banco mai usata nell'addestramento per scoprire se il modello impara a memoria.

## Motore e modelli

- **llama.cpp** con backend Vulkan, che accelera la RX 9070 XT su Windows senza ROCm. Licenza MIT.
- **Distribuzione:** binari ufficiali precompilati di llama.cpp (Vulkan per Windows e Linux) con versione e SHA-256 fissati, scaricati da `docs: download models`; `llama-server` gira come processo figlio e si usa con la sua API HTTP documentata (`/v1/rerank`, e `/v1/embeddings` per 3c). Chiamare la API C da Rust richiederebbe di ricopiare a mano strutture che cambiano spesso fra le versioni, con il rischio di corrompere la memoria in silenzio. Compilare llama.cpp dal sorgente richiederebbe il Vulkan SDK sulla macchina di build e diversi minuti in più per ogni build.
- **Modelli** in formato GGUF, Apache-2.0, multilingue: Qwen3-Reranker-0.6B (3b) e Qwen3-Embedding-0.6B (3c), circa 0,6 GB ciascuno in Q8. Si scaricano con il comando `docs: download models`, con SHA-256 fissati, nella cartella dati di SpecWeave; si possono sostituire dalle impostazioni.
- **Memoria video:** circa 1,5 GB per i due modelli, sui 16 GB della scheda.

## Chi carica i modelli

- SpecWeave carica i modelli per l'agente integrato e per l'indicizzazione con embedding.
- Il server MCP `specweave-docs-mcp`, avviato da ogni sessione di Claude Agent e Codex, avvia il suo `llama-server` con il reranker (e in 3c il modello di embedding) alla prima chiamata di `docs_extract` e lo tiene per la sessione: con due agenti aperti la memoria video raddoppia, restando sotto i 3 GB.
- Senza modelli o senza GPU, `docs_extract` funziona con la sola ricerca FTS5 (3a) e lo dice nel risultato.

## Strumenti per gli agenti

- `docs_extract` si aggiunge a `docs_search` e `docs_read_page`, nell'agente integrato e nel server MCP, con lo stesso testo prodotto in `specweave_docs::tools`.
- Il prompt `torven` e le descrizioni degli strumenti indicano `docs_extract` come primo strumento per i dettagli tecnici; `docs_read_page` resta per leggere una pagina intera.

## Test

- Paragrafi: fixture PDF generate con prosa su più righe, tabella con righe su più linee, intestazioni ripetute, paragrafo che prosegue alla pagina dopo; confronto con il risultato atteso esatto. Prova sulle pagine 400 e 401 dell'SDM vol. 3A: le dieci righe della tabella 12-7 come dieci paragrafi.
- `docs_extract`: didascalie e continuazioni aggiunte, testo identico all'indice.
- Motore: funzioni di `specweave_llm` sui modelli reali, in test che richiedono i modelli scaricati (come PDFium richiede `script/download-pdfium`), e test senza modelli per il ripiego su FTS5.
- Prova su Windows per ogni lotto, con la domanda sull'header del microcode e una domanda in italiano.

## Decisioni

| ID | Questione | Proposta |
|---|---|---|
| D-3.1 | Natura dell'IA locale | Solo estrattiva: sceglie e ordina paragrafi, non genera testo |
| D-3.2 | Ordine | Tre lotti 3a → 3b → 3c, ognuno con PR e prova su Windows |
| D-3.3 | Paragrafi | Ricostruiti dalle posizioni di PDFium, con righe di tabella intere |
| D-3.4 | Motore | llama.cpp con Vulkan, binari ufficiali con SHA-256 fissati; emendata il 2026-12-25: `llama-server` come processo figlio con la sua API HTTP, al posto della API C caricata nel processo |
| D-3.5 | Modelli | Qwen3-Reranker-0.6B e Qwen3-Embedding-0.6B in GGUF, scaricati da `docs: download models` |
| D-3.6 | Server MCP | Carica i modelli alla prima `docs_extract` e li tiene per la sessione |
| D-3.7 | Senza modelli | `docs_extract` ripiega sulla sola FTS5 e lo dichiara |
