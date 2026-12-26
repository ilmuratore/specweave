# Passo 4 — Progetto e ruoli

Stato: **approvato** il 2026-12-26, con le richieste del maintainer su modelli, conversazioni lunghe e skills. Due lotti: 4a e 4b.

## Obiettivo

SpecWeave sostituisce le finestre del browser in cui oggi si lavora su Torven: in una sola applicazione l'agente che **rivede** (oggi Claude) e quello che **implementa** (oggi ChatGPT/Codex) ricevono il contesto del progetto e il loro ruolo, consultano la biblioteca e si passano il lavoro; il maintainer resta chi decide ogni passaggio.

SpecWeave resta generico: nel suo codice non c'è niente di Torven. Ogni progetto si descrive con un file proprio, che SpecWeave legge e consegna a qualsiasi agente nello stesso modo.

## Il file di progetto

`.specweave/project.md` nella radice del repository aperto (per Torven: il repository `torven`). Non è un file di un agente: non lo leggono Claude o Codex da soli, lo legge SpecWeave.

Due parti:

1. **Intestazione YAML**, letta da SpecWeave:

   ```yaml
   ---
   schema: 1
   name: Torven
   library: torven-docs          # nome della biblioteca (campo "name" di catalog.json)
   roles:
     reviewer:
       agent: claude-acp         # Claude Agent
       model: opus-5.5           # valori offerti dall'agente
       effort: medium
       skills: [graphify]
     implementer:
       agent: codex-acp          # Codex
       model: 6.2-sol
       effort: high
       skills: [graphify]
   ---
   ```

   Il percorso della biblioteca su ogni computer resta nelle impostazioni di SpecWeave (`specweave.docs.library`): nel repository va solo il nome, e SpecWeave avvisa se la biblioteca aperta ha un nome diverso.

2. **Testo**, consegnato agli agenti: che cos'è il progetto e **dove** stanno regole, stato e lavoro in corso, senza ripeterli. Per Torven, fino a K7:

   - regole: `docs/governance/GOVERNANCE.md` e, per chi implementa, il documento delle regole operative (vedi sotto);
   - stato: `docs/STATUS.md`; passo attivo: il `TRACKER.md` in `docs/development/active/`;
   - sequenza delle milestone: ADR-9101.

   Dopo K7, quando i documenti del kernel saranno in `torven-docs`, si aggiornano solo questi rimandi: il codice di SpecWeave non cambia.

   Una sezione per ruolo (`## Reviewer`, `## Implementer`) dice cosa fa quel ruolo e quali documenti legge.

**Nessuna doppia fonte.** Le regole operative per chi implementa (formato dei commit, `Docs-Impact`, verifiche prima del push, PR in bozza), che oggi stanno solo in `%USERPROFILE%\.codex\AGENTS.md`, diventano un documento di Torven sotto `docs/development/`, soggetto ai gate documentali come gli altri; il file di progetto vi rimanda. Prima di aggiungere `.specweave/project.md` si verifica che `docs-audit` e i gate di coverage lo accettino.

## Modello e livello di ragionamento

Ogni ruolo indica modello e livello di ragionamento fra quelli che l'agente dichiara (Zed li riceve dall'agente come opzioni della sessione e ha già i valori predefiniti per agente). SpecWeave li applica quando apre la conversazione e li scrive nel contesto, così ogni agente sa chi è e con chi lavora (per esempio: il revisore sa che i suoi prompt vanno a un modello che scrive il codice). Un valore che l'agente non offre si segnala, senza ripiegare in silenzio su un altro.

## Una conversazione lunga per agente

Claude e Codex compattano il contesto da soli e permettono di riprendere una conversazione chiusa. Per non perdere contesto, ogni agente ha **una conversazione per progetto**: "Invia a…" manda all'ultima conversazione di quell'agente nel progetto, e se è chiusa la riprende; una nuova si apre solo se non ce n'è nessuna o con il comando `agent: new conversation`. Il contesto del progetto si allega solo alla prima.

## Come il contesto arriva agli agenti

Lo stesso modo per ogni agente, senza file specifici per Claude, Codex o altri: SpecWeave apre la conversazione con un primo messaggio che porta allegato il contesto del ruolo (lo stesso meccanismo con cui Zed allega un diff da rivedere).

Il lavoro di oggi: Claude scrive un prompt in Markdown, il maintainer lo incolla a ChatGPT, e la risposta torna indietro allo stesso modo. SpecWeave toglie il copia-incolla con un comando:

| Comando | Cosa fa |
|---|---|
| `agent: send to…` ("Invia a…") | Mostra gli agenti disponibili per nome (Claude Agent, Codex; domani Gemini o altri) e manda all'agente scelto il testo selezionato nell'editor, o se non c'è selezione quello negli appunti |

- Il testo va nell'**ultima conversazione** di quell'agente nel progetto, ripresa se è chiusa; se non ce n'è nessuna se ne apre una con allegato il contesto del progetto e del ruolo (solo la prima volta).
- Il testo arriva scritto nella casella dell'agente e il maintainer preme Invio; l'invio immediato è un'impostazione, spenta di default.
- I file Markdown dei prompt si inviano aprendoli e selezionando il testo.
- Dentro SpecWeave "ChatGPT" è Codex, con l'abbonamento ChatGPT e il modello scelto dal suo menu (per esempio 6.2 Sol alto). La chat di ChatGPT nel browser, con la memoria del suo progetto, non è collegabile a programmi esterni: il suo contesto lo sostituiscono il file di progetto e i documenti di Torven.

Il passaggio resta in mano al maintainer: SpecWeave toglie solo il copia-incolla fra finestre e la ripetizione del contesto. Un passaggio automatico fra i due agenti, se servirà, sarà un passo successivo.

Il server MCP `specweave-docs` continua a dare a ogni agente gli strumenti della biblioteca e le istruzioni d'uso.

## 4a come realizzato

Fatto su Linux; i comandi con gli agenti veri si provano su Windows.

- `specweave_project`: legge `.specweave/project.md` (intestazione YAML con schema, nome, biblioteca e ruoli con agente, modello e livello; campi sconosciuti, schema diverso o un agente con due ruoli sono errori spiegati) e compone il contesto di ogni agente: il suo ruolo, chi lavora con lui, la biblioteca e il testo del file.
- `agent_ui`, file nuovo `send_to_agent.rs`: `AgentPanel::send_text_to_agent` cerca nell'archivio delle conversazioni l'ultima di quell'agente nel progetto, la riprende se è chiusa e aggiunge il testo nella casella senza inviarlo (aspetta che la conversazione ripresa sia pronta); senza conversazioni ne apre una con il contesto allegato come `project.md` e il testo sotto. `start_conversation_with_agent` apre sempre una conversazione nuova con il contesto. Modello e livello si scelgono fra le opzioni che l'agente dichiara con le categorie standard Model e ThoughtLevel, confrontando id ed etichetta senza maiuscole, spazi e punteggiatura; se un valore manca, una notifica elenca quelli offerti. Altri due ritocchi a `agent_ui`: due campi di `AgentPanel` e `external_thread` visibili nel crate.
- `specweave_agents`: comandi `project: send to agent` (testo selezionato nell'editor, o degli appunti) e `project: new agent conversation`, con l'elenco degli agenti esterni per nome e il ruolo accanto; prima quelli con un ruolo.
- Menu "nuova conversazione" del pannello degli agenti: l'agente integrato di Zed dopo gli agenti esterni.
- Prompt della biblioteca generico: il prompt MCP `torven` diventa `library` (come usare gli strumenti e citare); descrizioni degli strumenti e istruzioni MCP senza Torven. Ruoli, regole e Git di Torven passano nel file di progetto di Torven.

Correzione dopo la prima prova su Windows: "Invia a…" verso una conversazione già aperta chiudeva SpecWeave con un panic ("cannot read workspace::Workspace while it is already being updated"), perché il testo veniva scritto mentre il comando stava ancora aggiornando il workspace, che la casella deve leggere. Ora il testo si scrive subito dopo, e l'azione sul pannello degli agenti parte solo a elenco chiuso. Il test `test_send_text_to_an_open_conversation_from_a_workspace_action` riproduce il caso: senza la correzione fallisce con lo stesso panic.

Dopo la prima prova su Windows, richiesto dal maintainer: sotto ogni risposta di un agente, accanto a "copia", il pulsante **"Invia a…"** (icona a freccia) manda quella risposta a un altro agente scelto dall'elenco, senza copiare niente: è il modo principale per passare il lavoro fra Claude e Codex. Il comando `project: send to agent` usa la selezione dell'editor solo se l'editor è in primo piano, altrimenti gli appunti: dalla prova era arrivata a Claude una selezione rimasta in un documento al posto della risposta copiata.

Differenze dal progetto, da sapere:

- Il prompt MCP non viene dal file di progetto: il server MCP non sa quale progetto è aperto. Il contesto del progetto arriva con il primo messaggio della conversazione, aperta dai comandi.
- L'avviso per una biblioteca aperta con un nome diverso da quello del file non è fatto: il nome compare nel contesto degli agenti.
- L'invio immediato non è fatto: il testo resta sempre nella casella, che era il comportamento predefinito.
- Lo specchio dei documenti resta specifico di Torven (cartella `torven/`, vendor "Torven", citazioni "(torven <commit>)") finché si toglie, dopo K7.
- La scelta di modello e livello funziona con gli agenti che li dichiarano come opzioni della sessione; per gli altri SpecWeave lo dice, e il nome dei valori da scrivere nel file si legge nella notifica.

## Skills (lotto 4b)

Le skills sono istruzioni pronte che l'agente carica quando servono, nel formato comune `SKILL.md`. Stanno in una cartella di SpecWeave, uguale per tutti gli agenti; il file di progetto dice quali skills dare a ogni ruolo, e SpecWeave le installa dove ciascun agente le legge (cartelle personali di Claude e di Codex, mai il repository del progetto). Prima del lotto si verifica dove Codex legge le skills e se le usa dentro SpecWeave; un agente che non le supporta si segnala.

Esempi: Graphify (citato dalla GOVERNANCE di Torven come strumento locale facoltativo), per orientarsi nel codice senza rileggere molti file; caveman, per i messaggi fra agenti più brevi, non per le risposte al maintainer, che restano chiare.

## Lotti

- **4a:** file di progetto, ruoli con modello e livello, contesto allegato alla prima conversazione, "Invia a…" sull'ultima conversazione ripresa, prompt generico, documento delle regole operative in Torven.
- **4b:** skills.

## Cosa si toglie dal codice di SpecWeave

- **Prompt `torven`** (`agent_prompt.md`): oggi è testo di Torven dentro SpecWeave. Diventa generico (come usare la biblioteca e citare); il contesto del progetto viene dal file di progetto. Il prompt MCP `torven` diventa `project` e restituisce il contesto del file aperto; `docs: copy agent prompt` copia quello.
- Più avanti, con lo spostamento dei documenti dopo K7: lo specchio (`sync_torven.py` in `torven-docs`, `SOURCE.json` e la sua lettura in SpecWeave).

## Il vecchio `AGENTS.md` di Codex

Rinominato in `AGENTS.md.bak` dal maintainer, così Codex non segue regole superate; le regole ancora valide passano nel documento di Torven delle regole operative, rivisto e approvato dal maintainer.

## Punti di contatto con Zed

- `crates/agent_ui`: una funzione pubblica che apre una conversazione con un agente scelto e un primo messaggio composto (oggi la funzione esiste ma è privata).
- Il resto in un crate nuovo `specweave_project`: lettura e controllo del file, comandi, composizione del contesto.

## Test

- Lettura del file: intestazione valida, campi mancanti o sbagliati, schema sconosciuto, biblioteca con nome diverso.
- Composizione del contesto per ruolo.
- "Invia a…": con agenti finti, il testo selezionato o degli appunti arriva nella conversazione aperta dell'agente scelto; senza conversazione se ne apre una con il contesto allegato; nessun invio automatico se l'impostazione è spenta.
- Prova su Windows: un prompt scritto da Claude inviato a Codex con "Invia a…", e la risposta di Codex rimandata a Claude; Codex usa `docs_extract` senza che il prompt sia incollato a mano.

## Decisioni

| ID | Questione | Proposta |
|---|---|---|
| D-4.1 | File di progetto | `.specweave/project.md` nel repository aperto: intestazione YAML per SpecWeave, testo per gli agenti |
| D-4.2 | Contenuto | Rimanda a regole, stato e tracker senza ripeterli; percorso della biblioteca nelle impostazioni, nel file solo il nome |
| D-4.3 | Regole operative di chi implementa | Documento di Torven sotto `docs/` (in `torven-docs` dopo K7), derivato dal vecchio `AGENTS.md` e approvato dal maintainer |
| D-4.4 | Consegna del contesto | Allegato al primo messaggio, uguale per ogni agente; nessun file specifico per Claude o Codex |
| D-4.5 | Passaggio fra agenti | Un comando "Invia a…" con l'elenco degli agenti per nome: testo selezionato o degli appunti nella conversazione aperta di quell'agente (nuova con il contesto se non c'è); invio immediato come impostazione, spento di default |
| D-4.6 | Prompt `torven` | Diventa generico; il prompt MCP diventa `project`, dal file di progetto |
| D-4.8 | Modello e livello | Per ruolo, applicati all'apertura e scritti nel contesto; un valore non offerto si segnala |
| D-4.9 | Conversazioni | Una per agente e progetto, ripresa se chiusa; nuova solo se manca o su richiesta |
| D-4.10 | Skills | Lotto 4b: cartella di SpecWeave, assegnate per ruolo, installate nelle cartelle personali degli agenti |
| D-4.7 | Numerazione | Questo diventa il passo 4; gli strumenti Torven (citazioni, tracciabilità, gate e log) diventano il passo 5 |
