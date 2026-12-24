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

- Estrazione con le posizioni: righe dai segmenti, blocchi dagli spazi verticali e dai rientri; righe di tabella intere (prima colonna più continuazioni), con la didascalia della tabella ("Table 12-7. …") collegata alle sue righe; intestazioni e piè di pagina ripetuti esclusi.
- Ogni paragrafo: documento, pagina, posizione, sezione, tipo (prosa, riga di tabella, titolo, nota), testo esatto, e se prosegue sulla pagina successiva.
- Markdown di Torven: un paragrafo per blocco (paragrafo, elemento di elenco, riga di tabella, blocco di codice).
- Strumento `docs_extract(question, limit)`: ricerca FTS5 sui paragrafi, poi per ogni paragrafo scelto aggiunge la didascalia della sua tabella e la continuazione sulla pagina seguente. Restituisce i paragrafi raggruppati per documento e pagina, ognuno con la citazione.
- Stima: circa 1,2 milioni di paragrafi; la reindicizzazione completa sale da 131 s a qualche minuto.

### 3b — Reranker locale con llama.cpp

- Un **reranker** dà a ogni paragrafo candidato un punteggio di pertinenza rispetto alla domanda; `docs_extract` prende i 60 migliori della ricerca FTS5 e restituisce i migliori secondo il reranker.
- Non serve indicizzare niente con il modello: lavora solo sui candidati di ogni domanda (qualche decina di millisecondi sulla GPU).

### 3c — Ricerca semantica con embedding

- Un modello di **embedding** trova i paragrafi per significato, anche con parole diverse da quelle del manuale e con domande in italiano su manuali in inglese.
- I candidati di `docs_extract` diventano l'unione di FTS5 e vettori, poi il reranker sceglie.
- Calcolo una tantum in background su circa 35 milioni di token, poi incrementale; la durata va misurata sulla RX 9070 XT. Vettori ridotti a 256 dimensioni e quantizzati a 8 bit: circa 300 MB per 1,2 milioni di paragrafi, ricerca per scansione in poche decine di millisecondi.

## Motore e modelli

- **llama.cpp** con backend Vulkan, che accelera la RX 9070 XT su Windows senza ROCm. Licenza MIT.
- **Distribuzione:** binari ufficiali precompilati di llama.cpp (Vulkan per Windows e Linux) con versione e SHA-256 fissati, caricati a run time come PDFium; il crate `specweave_llm` contiene le sole funzioni della API C che servono (caricamento, tokenizzazione, decodifica, embedding e punteggi di rerank). Compilare llama.cpp dal sorgente richiederebbe il Vulkan SDK sulla macchina di build e diversi minuti in più per ogni build.
- **Modelli** in formato GGUF, Apache-2.0, multilingue: Qwen3-Reranker-0.6B (3b) e Qwen3-Embedding-0.6B (3c), circa 0,6 GB ciascuno in Q8. Si scaricano con il comando `docs: download models`, con SHA-256 fissati, nella cartella dati di SpecWeave; si possono sostituire dalle impostazioni.
- **Memoria video:** circa 1,5 GB per i due modelli, sui 16 GB della scheda.

## Chi carica i modelli

- SpecWeave carica i modelli per l'agente integrato e per l'indicizzazione con embedding.
- Il server MCP `specweave-docs-mcp`, avviato da ogni sessione di Claude Agent e Codex, carica il reranker (e in 3c il modello di embedding) alla prima chiamata di `docs_extract` e lo tiene per la sessione: con due agenti aperti la memoria video raddoppia, restando sotto i 3 GB.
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
| D-3.4 | Motore | llama.cpp con Vulkan, binari ufficiali con SHA-256 fissati caricati a run time |
| D-3.5 | Modelli | Qwen3-Reranker-0.6B e Qwen3-Embedding-0.6B in GGUF, scaricati da `docs: download models` |
| D-3.6 | Server MCP | Carica i modelli alla prima `docs_extract` e li tiene per la sessione |
| D-3.7 | Senza modelli | `docs_extract` ripiega sulla sola FTS5 e lo dichiara |
