# Passo 2b — Server MCP della documentazione

Stato: **approvato** il 2026-12-24, con le decisioni D-2b.1–D-2b.5; **implementato** e provato su Linux, da provare su Windows.

## Obiettivo

Claude Agent (Claude Code) e Codex, gli agenti esterni che usano gli abbonamenti Claude e ChatGPT, cercano e citano la biblioteca `torven-docs` con gli stessi strumenti dell'agente integrato: `docs_search` e `docs_read_page`. Così non cercano manuali e specifiche su internet.

## Come arrivano agli agenti

- Gli agenti esterni parlano con SpecWeave tramite ACP; a ogni nuova sessione SpecWeave passa loro i server MCP configurati nel progetto (`context_servers`), che l'agente avvia come processi figli.
- SpecWeave registra il server `specweave-docs` nel registro dei server MCP di Zed (`ContextServerDescriptorRegistry`, lo stesso meccanismo delle estensioni), con il comando calcolato all'avvio: l'eseguibile `specweave-docs-mcp` accanto a SpecWeave e il percorso dell'indice.
- Gli agenti esterni ricevono solo i server presenti nelle impostazioni, quindi `assets/settings/default.json` contiene la voce `"context_servers": { "specweave-docs": { "settings": {} } }`, di tipo estensione: il comando lo fornisce il registro.

## Server

- Eseguibile `specweave-docs-mcp` (crate `specweave_docs_mcp`), senza interfaccia: MCP su stdio, un messaggio JSON-RPC 2.0 per riga.
- Metodi: `initialize`, `notifications/initialized`, `ping`, `tools/list`, `tools/call`; gli altri rispondono "method not found".
- Strumenti: `docs_search` e `docs_read_page`, con lo stesso testo di risultato degli strumenti dell'agente integrato. Il testo si costruisce in `specweave_docs` (funzioni condivise), così le due strade non possono divergere.
- Legge l'indice di SpecWeave (`docs/index.db` nella cartella dati), passato con `--index`. Non indicizza e non usa PDFium: l'indice lo aggiorna SpecWeave.

## Agente integrato

Ha già `docs_search` e `docs_read_page` nativi; nel profilo "Write", che abilita tutti i server MCP, gli strumenti di `specweave-docs` sono disattivati per non averli due volte. Il profilo "Ask" non abilita i server MCP.

## Pacchetti

- Windows: `specweave-docs-mcp.exe` accanto a `SpecWeave.exe`.
- Linux: `libexec/specweave-docs-mcp` accanto a `specweave-editor`.
- `cargo run`: `cargo build -p specweave_docs_mcp` lo mette in `target/<profilo>/`, accanto a `specweave`.

## Test

- Protocollo: inizializzazione e versione, elenco degli strumenti, ricerca, lettura di una pagina, errori (strumento sconosciuto, argomenti mancanti, documento o pagina inesistenti, JSON non valido, metodo sconosciuto), notifiche senza risposta.
- Fine a fine: l'eseguibile avviato come processo, con richieste e risposte su stdin e stdout.
- Prova su Windows: Claude Agent e Codex vedono `specweave-docs` e citano la biblioteca.

## Decisioni

| ID | Questione | Decisione |
|---|---|---|
| D-2b.1 | Trasporto | stdio: lo supportano tutti gli agenti ACP; HTTP solo alcuni |
| D-2b.2 | Processo | Eseguibile separato e piccolo, che legge l'indice; non l'applicazione intera |
| D-2b.3 | Registrazione | Registro dei server MCP di Zed più una voce di tipo estensione in `default.json`; nessuna modifica al codice ACP di Zed |
| D-2b.4 | Testo dei risultati | Funzioni condivise in `specweave_docs`, usate da agente integrato e server MCP |
| D-2b.5 | Doppioni nell'agente integrato | Strumenti MCP di `specweave-docs` disattivati nel profilo "Write" |

## Note di implementazione

- **Eseguibile mancante:** se `specweave-docs-mcp` non è accanto a SpecWeave il server non viene registrato e il log lo dice; la voce di `default.json` senza descrittore viene ignorata senza errori.
- **Indice vuoto:** gli strumenti rispondono che l'indice è vuoto e indicano `docs: set library`.
- **Prova sull'indice reale:** il server, sull'indice di `torven-docs`, restituisce le stesse citazioni del pannello (`intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400)) e trova i documenti di Torven (per esempio l'emendamento E0 in `K5-BACKLOG.md`).
