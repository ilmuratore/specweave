# Traduzione accanto all'originale

Stato: approvato e realizzato il 2026-12-26 (SW-D28).

Per sviluppare si cita l'originale 1:1; la traduzione serve per capire, sempre accanto all'originale per confrontare tabelle, bit e valori.

## Decisioni

| ID | Questione | Decisione |
|---|---|---|
| D-T.1 | Chi traduce | L'agente scelto (Claude Agent, Codex). L'IA locale resta solo estrattiva (D-3.1) |
| D-T.2 | Formato | Originale 1:1 con citazione e traduzione accanto, marcata come tale; nelle tabelle le colonne originali restano e se ne aggiunge una con le descrizioni tradotte; nomi di registri, campi, bit, istruzioni, comandi, valori, offset e unità non si traducono; le parole normative (MUST, SHOULD, MAY, reserved) restano in inglese con la traduzione fra parentesi; codice e documenti seguono l'originale |
| D-T.3 | Dove | Regola nel prompt della biblioteca, per le risposte in un'altra lingua; pulsante «Translate» nel lettore dei PDF |
| D-T.4 | Lingue | Inglese, tedesco, francese, spagnolo e italiano, scelte dal menu del pulsante |

## Come realizzato

- `specweave_docs::tools`: `Language` (le cinque lingue, con il nome in inglese per l'agente e nella lingua stessa per il menu) e `translation_request`, che prepara la richiesta: le regole, poi la pagina come la restituisce `docs_read_page`, con citazione e titolo.
- Prompt della biblioteca (`agent_prompt.md`): quando la conversazione è in un'altra lingua dalla fonte, citazione esatta e traduzione accanto, con le stesse regole.
- Lettore dei PDF: pulsante «Translate» con il menu delle cinque lingue; la lingua scelta prepara la richiesta e la offre all'agente scelto con l'elenco di "Invia a…" (azione `project::SendResponseToAgent`, costruita per nome perché `specweave_agents` dipende da `specweave_docs_ui`; un test controlla che il nome resti quello dell'azione). Il messaggio non parte da solo.
- Differenza dal progetto: niente impostazione `translate_to`; la lingua si sceglie ogni volta dal menu, fra le cinque.

## Prove

- Test: la richiesta contiene le regole e la pagina invariata; il nome dell'azione coincide con quello di `specweave_agents`.
- Su Windows: «Translate» sulla pagina 400 dell'SDM vol. 3A (tabella 12-7) in italiano e in tedesco; una domanda in italiano a ciascun agente.
