# SpecWeave — architettura e concetto

## Obiettivo

Un IDE completo, sulla base di Zed, che aggiunge ciò che serve allo sviluppo di Torven:

1. **Motore documenti:** indicizza la biblioteca `torven-docs` (catalogo, revisioni, impronte), il codice di riferimento open source e la documentazione del repository `torven`; ricerca unica e citazioni nel formato di GOVERNANCE di Torven (id del catalogo, revisione, sezione).
2. **Motore AI integrato:** inferenza locale dentro l'applicazione, senza Ollama né server separati, con modelli GGUF; i modelli cloud (Anthropic, OpenAI, Google) restano disponibili su richiesta esplicita e con consenso per ogni invio.
3. **Strumenti Torven:** tracciabilità di decisioni, contratti, codice e prove; lancio dei controlli e lettura dei log seriali e dei marker; più avanti SDK delle applicazioni e strumenti per i driver, compresa la conversione assistita di driver con il flusso "clean room" per il codice GPL.

## Principi di fork

- I crate di Zed si toccano il meno possibile: le modifiche di SpecWeave stanno in crate nuovi (`specweave_*`) e in pochi punti di configurazione, così i merge da `upstream` restano semplici.
- I nomi interni dei crate di Zed (`zed`, `zed_actions`, …) non si rinominano.
- I servizi di Zed si disattivano dalle impostazioni predefinite; rimuovere crate cloud si valuta solo se un servizio non si può disattivare.
- Niente codice morto, file enormi o funzioni non usate nel codice di SpecWeave; test per ogni crate nuovo.

## Motore AI locale

Hardware di riferimento: AMD Ryzen 9 7950X, 64 GB DDR5, AMD Radeon RX 9070 XT da 16 GB (RDNA 4), Windows.

- Motore candidato: **llama.cpp** con backend **Vulkan**, collegato da Rust: accelera le GPU AMD anche su Windows senza ROCm. candle e mistral.rs accelerano solo CUDA e Metal, quindi su questa macchina userebbero la sola CPU.
- Modelli: fino a circa 14B interamente in GPU (quantizzati a 4–6 bit); 24–32B con parte del modello in RAM, più lenti; un modello di embedding locale per l'indice.
- Integrazione: un nuovo fornitore di modelli per il pannello agente di Zed, più il motore documenti esposto anche come server MCP.

## Riuso dal vecchio SpecWeave

Dal ramo `legacy-codex` si portano, con nuovi test: indicizzazione con SHA-256 incrementale, parser, database SQLite con FTS5 e ricerca, validatore dei manifest (da adattare a `catalog.json` di `torven-docs`). L'interfaccia egui, l'editor, il terminale e il client Git propri non si portano: li sostituisce Zed.
