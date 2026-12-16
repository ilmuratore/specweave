# A5 — Report

## Baseline e conservazione

- Branch: `a2/native-knowledge-engine`.
- HEAD prima delle modifiche A5: `0e4b46284cc20411ff95c3bc42348cb960685ba4`.
- Conservati i cambiamenti A4-R2 preesistenti, Cargo.lock, manifest e report non tracciati. Non modificati Torven, database di produzione, biblioteca, installazione portable o vendor.

## Implementato

- `studio-workspace::GitRepository` aggiunge clone esplicito, stato selettivo dei file, branch locali/remoti, cambio/creazione branch, diff, stage/unstage selettivo, commit con messaggio, cronologia, remoti e fetch/pull/push espliciti. Gli argomenti sono passati direttamente a `git`, senza shell. Percorsi stage/diff rifiutano assoluti e `..`. URL HTTP con credenziali incorporate sono rifiutati e le credenziali già presenti nei remote HTTP sono redatte nell'interfaccia.
- `studio-app` espone l'apertura del repository Git; la GUI aggiunge il pannello Controllo versione e comandi di clone, stage, unstage, commit, branch e sincronizzazione. Le operazioni remote vengono avviate solo dall'azione esplicita dell'utente.
- La chiusura della finestra principale intercetta il close request quando esistono modifiche non salvate e propone salva tutto, scarta o annulla. La chiusura della scheda di un documento resta distinta; chiudere il pannello Editor non chiude l'app. L'app non implementa finestre editor separate.
- Apertura manuale di `.log`, `.txt` e file senza estensione; i file esclusi dall'indicizzazione o ignorati da Git rimangono consultabili tramite apertura esplicita. Log oltre il limite editor mostrano gli ultimi 1 MiB in sola lettura, con indicazione che il contenuto è parziale.
- Evidenziazione syntect usa sfondo uniforme per tema e sfondo distinto soltanto per la riga corrente. Grammatiche TOML e PowerShell minimali sono aggiunte al set in memoria. Le sintassi sono inizializzate una sola volta.

## Terminale PTY — BLOCKED

Nel vendor `.vendor-a4-r2` non è presente `portable-pty` né un backend ConPTY/PTy pronto. Non è stato aggiunto un esecutore di comandi alternativo né un crate terminale senza PTY. Candidato per bootstrap del maintainer: `portable-pty = 0.9.0`, licenza MIT, API cross-platform per PTY Unix e ConPTY Windows; default features vuote, dipendenze runtime comprendono `anyhow`, `downcast-rs`, `filedescriptor`, `libc`, `log`, `nix` con `term`/`fs`, `serial2` e `shell-words`, con dipendenze specifiche Windows. Il pacchetto non è stato scaricato né testato. Riferimenti: [manifest ufficiale](https://github.com/wez/wezterm/blob/main/pty/Cargo.toml) e [crates.io](https://crates.io/crates/portable-pty/0.9.0). Bootstrap previsto dopo approvazione: `cargo add --package studio-terminal portable-pty@=0.9.0`, quindi aggiornare Cargo.lock e vendor in ambiente autorizzato; verificare licenze, MSRV e dipendenze transitive prima di implementare le sessioni. Nessuna shell è avviata dall'app A5.

## Limiti

- Le operazioni Git di rete sono sincrone nella UI; non è stata completata l'esecuzione background.
- UI remoti mostra e aggiunge remoti; API native includono modifica/rimozione, ma tali azioni non sono ancora esposte nella GUI.
- Il menu Terminale, sessioni multiple, ANSI, ConPTY/PTY, resize, copia/incolla e scrollback non sono implementati; A8.0 rimane bloccato dal bootstrap.
- Nessuna finestra editor separata. Il prompt chiusura è per la finestra principale e per schede file.
- LSP reale resta non verificato come documentato in A4-R2.
- Collaudo grafico e deployment non eseguiti. Windows è l'unico sistema testato.

## Verifiche automatiche effettivamente eseguite

- `cargo +stable fmt --all`: PASS (formattazione applicata ai sorgenti modificati).
- `cargo +stable fmt --all -- --check`: PASS.
- `cargo +stable clippy --offline --locked --workspace --all-targets -- -D warnings`: PASS. La prima esecuzione aveva evidenziato otto lint nel pannello Git; sono stati corretti e Clippy è stato rieseguito con esito positivo.
- `cargo +stable test --offline --locked --workspace`: PASS, 45 test superati, 0 falliti, 2 ignorati. I test ignorati richiedono un binario rust-analyzer reale e il runtime PDFium configurato.
- `cargo +stable build --offline --locked --workspace`: PASS.
- `cargo +stable build --offline --locked --workspace --release`: PASS.
- `git diff --check`: PASS (Git ha emesso avvisi di conversione LF/CRLF per file già modificati nella working tree; nessun whitespace error).
- Test sintetico Git: PASS per diff, stage/unstage, creazione branch, commit/history, rifiuto di path traversal, rifiuto di userinfo HTTP e clone locale.
- Test editor: PASS per apertura esplicita di file `.log` ignorato da Git e file UTF-8 senza estensione; test unitario per log grande verifica coda limitata e allineata al confine di riga.
- Test chiusura: PASS per la policy di richiesta conferma quando documenti sono dirty e per la chiusura/riapertura senza duplicati delle schede funzionali. Non è stato eseguito un collaudo grafico di una finestra editor separata.

## Esito

A5 è **PARTIAL — PENDING MAINTAINER ACCEPTANCE**. Il servizio Git locale e i relativi flussi sintetici sono implementati; la GUI copre le operazioni indicate con limiti di usabilità e operazioni remote sincrone. Il terminale integrato A8.0 anticipato è **BLOCKED** perché il vendor locale non contiene un backend PTY e non è stata effettuata alcuna acquisizione dipendenze in questo ambiente. Nessun comando di shell viene eseguito da SpecWeave. Linux non è stato testato. La GUI e il deployment portable richiedono ancora verifica del maintainer.

Nessun commit o push è stato creato: `.git` è read-only nel contesto operativo e non è stato fornito un numero issue per il trailer obbligatorio previsto dalle istruzioni di commit. A6 non è iniziato.

## Stato

- A4-R3 stabilizzazione: **PARTIAL**; chiusura e file generici/log sono coperti, test interattivo pendente.
- Git workspace: **PARTIAL**; operazioni Git locali/remoti principali implementate, con limiti GUI indicati sopra.
- Terminale nativo: **BLOCKED** in attesa di dipendenza PTY e verifica Windows/Linux.
- A5 complessivo: **PARTIAL — PENDING MAINTAINER ACCEPTANCE**.
- A6 non iniziato.
