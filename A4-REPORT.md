# A4 — Rapporto conclusivo

## Esito

**A4: PARTIAL, implementazione essenziale presente.** Il workspace Rust contiene un editor nativo collegato alle API `studio-app`, con test sintetici e compilazione offline verificata. La GUI è stata avviata in smoke test e ha creato una finestra Windows. L'accettazione interattiva dell'editor resta al maintainer. Nessuna attività A5 è stata avviata.

## Implementato

- Crate `studio-editor`: esplorazione lazy sicura, esclusioni configurabili, rifiuto dei percorsi fuori dalla radice e mancato attraversamento di symlink/reparse point; apertura UTF-8 limitata; gestione BOM e terminatori omogenei; modifica, ricerca/sostituzione, navigazione per riga, salvataggio esplicito con controllo delle modifiche esterne e recupero temporaneo.
- Editor GUI a schede multiple, righe numerate, font monospace, colorazione sintattica essenziale, Ctrl+S, indicazione dirty, richiesta di decisione alla chiusura e navigazione al riferimento di riga.
- Workspace: percorso locale separato dall'URL remote, branch/HEAD/remoti/stato Git, navigazione lazy e apertura file.
- Indicizzazione sorgenti tramite `studio-app`, namespace distinto dalla documentazione, riferimenti di riga e identità del workspace. I risultati provenienti da altri workspace non vengono aperti nel workspace attivo.
- Schede funzionali chiudibili, riapribili dalla navigazione senza duplicazioni e ripristinabili. Persistenza limitata a schede aperte e ordine; geometria di split e dimensioni non persistite.
- Registro locale delle fonti ufficiali e staging locale di candidati con limite, controllo firma/formato e SHA256. Integrità e hash non sono considerati prova di autenticità o validità tecnica.

## Limitazioni

- **LSP NOT VERIFIED:** `rust-analyzer` risolve a uno shim rustup, ma il componente non è installato. Il protocollo ha un test sintetico; l'E2E reale è ignorato e il tentativo di connessione si è chiuso senza output del server. Non sono dichiarati operativi diagnostica, hover o go-to-definition.
- **Layout PARTIAL:** vengono persistiti identificativi e ordine delle schede funzionali, non la geometria dei pannelli. La serializzazione completa richiederebbe una dipendenza non disponibile nel vendor locale; non è stata introdotta.
- **Acquisizione fonti PARTIAL:** il controllo remoto HTTPS/download, policy redirect/TLS, discovery, attivazione atomica di revisioni, reindicizzazione automatica, pianificazione e notifiche non sono implementati. La verifica fonte remota espone stato UNSUPPORTED. A6 non è completata.
- La colorazione sintattica è leggera, non sostituisce un parser/semantic highlighter. Il lettore PDF grafico non è stato aggiunto.
- Smoke test GUI limitato a processo nativo attivo e handle finestra; nessuna interazione automatizzata di widget. Revisione visiva/usabilità del maintainer non effettuata in questo ambiente.
- Linux e macOS non verificati. Database e biblioteca di produzione non sono stati modificati.

## Verifiche

- `cargo +stable fmt --all -- --check`: PASS.
- `cargo +stable clippy --offline --locked --workspace --all-targets -- -D warnings`: PASS.
- `cargo +stable test --offline --locked --workspace`: PASS, 35 test superati; 1 test LSP reale ignorato per componente assente.
- Build Debug e Release, offline e locked: PASS.
- `git diff --check`: PASS.
- Smoke GUI Debug: PASS, il processo è rimasto attivo e ha esposto handle finestra nativo `1249450`.

Dettaglio macchina leggibile: [A4-TEST-RESULTS.json](A4-TEST-RESULTS.json).
