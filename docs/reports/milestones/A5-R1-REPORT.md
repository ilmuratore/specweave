# A5-R1 — Rapporto

## Stato dell'ambiente

- Repository: `E:\specweawe`
- Branch: `a2/native-knowledge-engine`
- HEAD di partenza e attuale: `0e4b46284cc20411ff95c3bc42348cb960685ba4`
- Le modifiche non committate A4-R2, A4-R3 e A5, i manifest, Cargo.lock e i report preesistenti sono stati preservati. Nessun commit o push è stato eseguito.
- Le modifiche al codice, ai test e alla documentazione sono rimaste nella working tree.

## Dipendenze terminale

È stata esaminata la compatibilità dichiarata dei candidati. [`portable-pty` 0.9.0](https://docs.rs/crate/portable-pty/0.9.0/source/Cargo.toml) è MIT, non dichiara un MSRV nel manifest pubblicato e dichiara la feature opzionale `serde_support` non attiva di default. Le dipendenze del manifest includono anyhow, downcast-rs, filedescriptor, libc, log, nix, serial2 e shell-words; su Windows include anche dipendenze specifiche di piattaforma. [`vt100` 0.18.1](https://raw.githubusercontent.com/doy/vt100-rust/main/Cargo.toml) è MIT, edition 2024, richiede Rust 1.85 e abilita per default il supporto `std`; usa itoa, unicode-width e vte (senza default feature). La risoluzione del grafo transitorio, le licenze effettive di ciascun pacchetto transitivo e la build su toolchain minima non sono state possibili perché le dipendenze non sono presenti nel vendor attivo e la sandbox non deve eseguire download. Rust stable 1.99.1 è il toolchain locale usato per i gate; non costituisce verifica dell'MSRV di portable-pty.

Creato `scripts/Bootstrap-Terminal-Vendor.ps1`: il maintainer lo esegue una sola volta con:

```powershell
pwsh -NoProfile -File E:\specweawe\scripts\Bootstrap-Terminal-Vendor.ps1
```

Lo script conserva il vendor A4-R2, salva manifest/lock/config prima di cambiarli, crea il nuovo vendor per un percorso candidato, attiva la configurazione solo dopo il completamento del vendor e verifica i test offline; in caso di errore ripristina manifest, lock e configurazione e rimuove il vendor candidato. Lo script non è stato eseguito in questa sessione. La sua sintassi è stata analizzata dal parser PowerShell disponibile (Windows PowerShell); `pwsh` non è installato in questo ambiente.

È stato predisposto `studio-terminal` con contratti indipendenti dalla piattaforma per dimensione del terminale e rilevamento non esecutivo delle shell. Non sono stati aggiunti un runner pipe-based o una falsa implementazione PTY. ConPTY/PTY, sessioni multiple, ANSI interattivo, resize, scrollback e pannello GUI rimangono BLOCCATI fino al bootstrap e alla successiva implementazione.

## PDF e lettore

`studio-ui::pdf_reader` espone l'accesso asincrono ai bookmark nativi del PDFium oltre al rendering di pagina già presente. L'outline riporta titoli, profondità e destinazioni fisiche; se il documento non contiene bookmark non viene inventato un indice. L'interfaccia consente di navigare i bookmark, mostra la pagina corrente e il totale quando disponibile, consente pagina diretta/precedente/successiva e memorizza ultima pagina e zoom. Sono disponibili preset 50–400%, campo percentuale, fit width, fit page approssimativo basato sul rapporto della pagina renderizzata, Ctrl+rotellina e modalità fullscreen. La larghezza richiesta tiene conto di `pixels_per_point`; il rendering è limitato a dimensioni/pixel configurati e la cache texture UI è limitata a due pagine.

Il test sintetico ha generato un PDF con bookmark annidati, renderizzato la pagina tramite il runtime PDFium locale e verificato l'outline: PASS. PDFium viene caricato dal percorso runtime configurato, non ricercato nel PATH, e hash della revisione è verificato prima della lettura/rendering.

Limiti residui: visualizzazione continua e miniature progressive non implementate; collegamenti interni non attivati; selezione/copia del testo PDF e highlight della ricerca tramite coordinate non implementati; annullamento di un rendering PDFium già avviato non supportato; fit-page usa un rapporto d'aspetto già osservato; qualità visiva e comportamento su monitor ad alta densità non hanno collaudo grafico del maintainer. Il lettore testuale indicizzato resta disponibile.

## Git remoto asincrono

`studio-workspace` ora esegue clone, fetch, pull e push in un worker separato dalla GUI, con eventi di avvio/completamento, timeout e richiesta di cancellazione. Output acquisito limitato a 1 MiB e redatto per userinfo URL; operazioni restano esplicite e usano la configurazione Git esistente. Test sintetico locale: completamento o timeout comunicato correttamente, PASS.

Limiti: avanzamento è indeterminato, senza percentuali o parsing affidabile del progresso Git; la cancellazione termina il processo Git figlio diretto e non garantisce di terminare processi discendenti, ad esempio helper credenziali; nessun test di cancellazione con processo fittizio dedicato è stato eseguito in questo lotto. Non è stato fatto alcun push remoto.

## Verifiche

| Verifica | Esito |
|---|---|
| `cargo +stable fmt --all -- --check` | PASS |
| `cargo +stable clippy --offline --locked --workspace --all-targets -- -D warnings` | PASS |
| `cargo +stable test --offline --locked --workspace` | PASS: 48 passati, 0 falliti, 2 ignorati |
| `cargo +stable build --offline --locked --workspace` | PASS |
| `cargo +stable build --offline --locked --workspace --release` | PASS |
| Test mirato PDFium render + outline, con `SPECWEAVE_TEST_PDFIUM` | PASS: 1 test |
| `git diff --check` | PASS |
| Parsing di `Bootstrap-Terminal-Vendor.ps1` | PASS con parser Windows PowerShell; `pwsh` non disponibile |
| rust-analyzer reale | BLOCKED: il comando risolve a shim rustup e restituisce `Unknown binary 'rust-analyzer.exe' in official toolchain '1.99.1-x86_64-pc-windows-msvc'` |
| PTY reale | BLOCKED: attende bootstrap manuale del vendor |
| Collaudo interattivo GUI | PENDING MAINTAINER ACCEPTANCE |
| Linux | NOT VERIFIED |

I due test ignorati nel run standard richiedono rispettivamente un binario rust-analyzer valido e il runtime PDFium. Il test PDFium è stato eseguito separatamente con esito positivo; il test LSP non è stato considerato superato.

## Verdetto

**A5-R1: PARTIAL.** I controlli automatici Windows offline sono passati e sono state implementate navigazione outline PDF e operazioni Git remote asincrone. Il terminale reale resta bloccato dal bootstrap PTY richiesto al maintainer; alcune funzioni PDF avanzate, la verifica LSP, il collaudo GUI e Linux non sono completati/verificati. A6 non è iniziata.

## Aggiornamento di completamento terminale — 16 dicembre 2026

Il maintainer ha completato il bootstrap delle dipendenze in `.vendor-a5-r1`. La configurazione Cargo esistente e `Cargo.lock` sono stati preservati; non sono stati ripetuti download o bootstrap. `studio-terminal` ora usa `portable-pty` 0.9.0 per PTY reali e `vt100` 0.18.1 per interpretare celle ANSI, colori, attributi, Unicode, cursore e scrollback.

La correzione del test ConPTY ha trovato due cause reali: CMD non accettava il percorso `\\?\` restituito dalla canonicalizzazione Windows come directory di lavoro, e il worker attendeva la chiusura del flusso di lettura anche dopo l'uscita del processo. Il backend converte il percorso locale per la shell e drena l'output per 100 ms dopo il rilevamento dell'uscita, poi chiude il master PTY. Risponde inoltre alle query ANSI di stato cursore, stato terminale e identificazione del dispositivo.

La GUI integra sessioni multiple in un pannello inferiore ridimensionabile, selezione shell, input inviato al PTY, invio ETX, scrollback limitato, copia dell'output, input incollato e chiusura esplicita. Il test Windows avvia due processi shell indipendenti in workspace sintetici, verifica input/output, resize e uscita. Non sono stati modificati database, biblioteca, workspace reale o installazione portable.

### Verifica aggiornata e preparazione deployment

- `cargo +stable fmt --all -- --check`: PASS.
- `cargo +stable clippy --offline --locked --workspace --all-targets -- -D warnings`: PASS.
- `cargo +stable test --offline --locked --workspace`: PASS, 55 passati, 0 falliti, 2 ignorati. I due test ignorati riguardano il server rust-analyzer reale e il runtime PDFium; il test PDFium era già stato eseguito separatamente con esito PASS nella verifica precedente.
- `cargo +stable build --offline --locked --workspace`: PASS.
- `cargo +stable build --offline --locked --workspace --release`: PASS.
- `git diff --check`: PASS.
- Smoke CLI Release `specweave.exe --help`: PASS; GUI `specweave-studio.exe --version`: PASS.
- Script `Deploy-Portable.ps1`: parsing sintattico PASS. Il deployment verso `E:\specweave-studio` non è stato eseguito; installazione e dati utente sono rimasti intatti. Il backend PTY non richiede DLL aggiuntive; il deployment esistente continua a includere il runtime PDFium verificato e le relative licenze.

Artefatti Release preparati, senza installazione: `specweave.exe` (7.001.600 byte, SHA256 `3a32589d34d8fac1ddb29d3dc999bdc4c5fe15326adef3977a5698cba435d475`) e `specweave-studio.exe` (27.403.264 byte, SHA256 `0153fcf95f18ee9c5174a01a0ec44dea42605dcc9b8eeebb4f8b7fa8f4d47749`). Gli hash sono stati calcolati in streaming con SHA-256 .NET.

**Esito aggiornato:** backend e sessioni PTY PASS su Windows. Linux e collaudo interattivo grafico restano NOT VERIFIED / PENDING MAINTAINER ACCEPTANCE. rust-analyzer resta BLOCKED come descritto sopra. Le altre limitazioni del lettore PDF e delle operazioni Git remote riportate in precedenza restano valide. A6 non è iniziata; nessun commit o push è stato creato.
