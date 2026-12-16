# A4-R2 — Rapporto

## Aggiornamento di completamento — 16 dicembre 2026

Questa sezione rettifica lo stato preliminare più sotto, che descriveva la situazione prima del bootstrap manuale. Baseline verificata per questa sessione: branch `a2/native-knowledge-engine`, HEAD `0e4b46284cc20411ff95c3bc42348cb960685ba4`. Le modifiche maintainer a `Cargo.lock`, `crates/studio-app/Cargo.toml` e `crates/studio-ui/Cargo.toml` sono state conservate; l'aggiornamento offline del lockfile ha integrato i pacchetti già vendorizzati. Non è stato eseguito alcun bootstrap o download.

### Implementato e verificato

- Lettore grafico PDFium su worker separato: apertura per pagina fisica, navigazione pagina, zoom e adattamento larghezza, cache LRU limitata a tre texture, verifica SHA256 della revisione prima del rendering e fallback al testo indicizzato. L'highlighting delle occorrenze non è attivo perché il database non fornisce coordinate geometriche affidabili.
- Il PDFium runtime locale è stato estratto in sicurezza dai soli componenti necessari (`pdfium.dll`, `VERSION`, `LICENSE`, `licenses/`). SHA256 archivio verificato dai metadati release: `836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6`; DLL: `b9324fe77556753e24443b8ff1d03b39a3aa01ccd6e56e7debb82922438e8965`. Caricamento richiesto da percorso assoluto configurabile, senza ricerca per nome nel PATH. Il deployment registra versione, hash, release e avvisi e ripristina il binario PDFium precedente se lo smoke test fallisce. Non è stato effettuato deployment in `E:\specweave-studio`.
- `syntect 5.3.0` sostituisce la colorazione euristica per le sintassi contenute nel set predefinito. Il rendering è limitato a 1 MiB per documento; file più grandi restano leggibili senza highlighting. Test di presenza sintassi: Rust, C, C++, assembly, Python, JSON, XML e Markdown. Il set predefinito non contiene TOML né PowerShell: sono mostrati in testo semplice; requisito parziale.
- Aggiunti dialoghi `rfd` per selezione PDFium, database, biblioteca, workspace, file nel workspace e destinazione backup. Percorso file scelto dal dialogo è accettato soltanto se resta nel workspace attivo.
- Persistenza serializzata completa di `DockState<Pane>` con compatibilità col vecchio ordine tab. I valori geometrici non inizializzati da egui_dock sono normalizzati prima della serializzazione JSON. Test di round-trip, chiusura/riapertura schede e impostazioni precedenti PASS.
- Aggiunti al client LSP `didChange`, completion e opzioni di inizializzazione che disabilitano build scripts e proc-macro. Nessuna UI LSP end-to-end è stata verificata.

### Limiti e stato

- **PASS:** build e test automatici offline sul toolchain stable 1.99.1; rendering grafico della fixture PDF sintetica; dock serde; dialogs compilati; apertura riferimenti documentali collegata al reader.
- **BLOCKED:** test LSP reale. Sebbene esista lo shim `rust-analyzer.exe`, `rustup which rust-analyzer` e `rust-analyzer --version` restituiscono `unknown binary ... in toolchain 1.99.1`; l'esecuzione esplicita del test con lo shim termina con `server output closed` (exit 1). Diagnostica, hover, definizione e completion tramite server non sono verificati.
- **PARTIAL:** set syntect privo di TOML/PowerShell; nessuna evidenziazione geometrica PDF; nessun collaudo grafico interattivo Codex; deployment non eseguito; MSRV dichiarata 1.96 ma toolchain 1.96 non disponibile per prova; Linux/macOS non verificati.
- **PENDING MAINTAINER ACCEPTANCE:** verifica interattiva dell'app installata e del deployment PDFium. A4-R2 non è pienamente accettata finché rimangono i limiti sopra.

Nuovi file funzionali: `crates/studio-ui/src/pdf_reader.rs`; dipendenze usate: `pdfium-render 0.9.7`, `syntect 5.3.0`, `rfd 0.18.0`, `egui_dock 0.23.0` con serde, già presenti nel bootstrap del maintainer. Aggiunto `lopdf` come dipendenza di test per la fixture sintetica; non è una nuova dipendenza esterna rispetto al workspace.

## Stato iniziale e conservazione

- Branch verificato: `a2/native-knowledge-engine`.
- HEAD verificato prima delle modifiche: `542993daeb24692366db177f239e80846d386ab1`.
- I report A3/A4 non tracciati e `docs/development/` preesistenti sono stati mantenuti. Nessun dato di produzione, database o documento della biblioteca è stato modificato.
- Nessuna dipendenza è stata aggiunta o installata; non è stato usato un altro workspace.
- Manifest di produzione letto: versione `0.1.0-alpha`, commit `542993daeb24692366db177f239e80846d386ab1`, `gui_available: true`. Gli SHA256 dei due binari installati corrispondono al manifest (verifica streaming .NET): `specweave.exe` e `specweave-studio.exe` PASS. Nessun deployment eseguito.

## Modifiche implementate

- `StudioApplication::first_document_reference` fornisce alla GUI il primo riferimento indicizzato della revisione corrente, includendo label persistente, locator, revisione e SHA256.
- Selezionare un documento in Biblioteca apre la scheda Lettore; selezionare un risultato documentale di Ricerca fa lo stesso. I risultati codice continuano ad aprire file e riga nell'editor. I documenti senza chunk nella revisione corrente producono un messaggio esplicito.
- Impostazioni: scala 100%, 125%, 150%, 175% e 200%; dimensioni del testo di interfaccia, editor e lettore; testo ad alto contrasto; ripristino delle impostazioni iniziali. Le preferenze sono serializzate nel file delle impostazioni esistente e diventano persistenti con l'azione Salva impostazioni.
- Menu Visualizza: Ingrandisci, Riduci e Ripristina zoom; scorciatoie Ctrl++, Ctrl+- e Ctrl+0.
- Aggiunto un test applicativo sintetico che confronta label, revisione e hash del riferimento aperto con il risultato FTS.

## Dipendenze e piano bootstrap

Verifica svolta sui manifest locali, sul vendor e sui metadati pubblici disponibili il 16 dicembre 2026. Non sono state scaricate dipendenze attraverso la sandbox.

| Area | Candidato esaminato | Evidenza e compatibilità | Stato |
|---|---|---|---|
| LSP | componente `rust-analyzer` di `stable` | Il comando locale risolve uno shim rustup che non fornisce il componente. Installazione distinta dalle crate: `rustup component add rust-analyzer --toolchain stable`. La reale compatibilità del componente stabile locale sarà provata dopo installazione. | NON DISPONIBILE |
| HTTPS | `reqwest 0.13.5`, `blocking` + `rustls`, senza feature predefinite | MSRV dichiarato 1.85.0, licenza MIT OR Apache-2.0; rustls è selezionabile senza TLS di sistema. Feature `rustls` e policy redirect configurabili sono presenti nel manifest. Il redirect dovrà essere convalidato dall'app prima di seguire la destinazione. Dipendenza non presente nel vendor. [Manifest docs.rs](https://docs.rs/crate/reqwest/0.13.5/source/Cargo.toml) | CANDIDATO |
| Evidenziazione | `syntect 5.3.0`, `default-features = false`, feature `default-fancy` | Licenza MIT; il manifest non dichiara `rust-version`, quindi l'MSRV resta da validare compilando sul toolchain minimo scelto. `default-fancy` usa il backend regex pure Rust; il default `default-onig` introdurrebbe Oniguruma. Non presente nel vendor. [Manifest](https://docs.rs/crate/syntect/5.3.0/source/Cargo.toml), [funzionalità](https://docs.rs/crate/syntect/5.3.0/features) | CANDIDATO |
| Layout dock | `egui_dock 0.23.0`, feature `serde` | Già presente nel vendor, insieme a egui 0.38.1. La feature abilita `serde` e `egui/serde`; il crate dichiara MSRV 1.95, coerente con MSRV workspace 1.96 e toolchain stabile 1.99.1. Il controllo offline effettivo `cargo +stable check --offline --locked -p studio-ui --features egui_dock/serde` è fallito perché `.vendor` non contiene `enumn`, richiesto transitivamente da `accesskit 0.25.2`. [Documentazione 0.23.0](https://docs.rs/crate/egui_dock/0.23.0) | BLOCCATO DAL VENDOR |
| PDF grafico | `pdfium-render 0.9.3`, API con `image_latest` e `thread_safe` | Licenza MIT OR Apache-2.0, MSRV dichiarato 1.61. Richiede comunque la libreria PDFium nativa compatibile e una decisione sulla distribuzione/aggiornamento di `pdfium.dll` (o equivalente); non basta la crate Rust. Dipendenze e runtime non presenti nel vendor. [Manifest](https://docs.rs/crate/pdfium-render/0.9.3/source/Cargo.toml) | CANDIDATO, RUNTIME DA DECIDERE |
| Dialoghi file | `rfd 0.18.0` | Licenza MIT, MSRV dichiarato 1.92; Windows usa `windows-sys`; su Linux i default includono xdg-portal e Wayland, con GTK opzionale. Dipendenza non presente nel vendor. [Manifest](https://docs.rs/crate/rfd/0.18.0/source/Cargo.toml) | CANDIDATO |

L'MSRV del workspace resta 1.96: è maggiore dei MSRV espliciti dei candidati esaminati. Il valore per `syntect` non è dichiarato, e la compatibilità transitiva completa è **NON VERIFICATA** finché non si risolve e compila con il toolchain minimo. L'SDK di sistema e la portabilità Linux/macOS dei backend dialogo/PDF non sono stati verificati.

Controllo dei nomi nel vendor locale (presenza non equivale a compatibilità di versione): per reqwest mancano `hyper`, `hyper-rustls` e `rustls` (mentre `tokio` e `futures-util` sono presenti); per il backend `default-fancy` di syntect manca `fancy-regex`; `rfd` stesso manca, pur essendo presenti alcuni prerequisiti target come `windows-sys 0.61.2`, Wayland e zbus; `pdfium-render` manca, mentre `image 0.25.10` e `libloading` sono presenti. Il pacchetto `enumn` è assente e blocca già la prova serde del dock. Nessuna risoluzione completa delle dipendenze candidate è stata possibile offline.

### Unico piano PowerShell per il maintainer

Da eseguire dalla macchina con rete autorizzata, dopo revisione/approvazione dei candidati. Non eseguire in questa sandbox. Le crate vengono aggiunte ai crate che le useranno; Cargo aggiorna `Cargo.lock`. Il vendor esistente non viene sovrascritto: si crea una cartella separata e si controlla l'output prima di cambiare la configurazione locale.

```powershell
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath 'E:\specweawe'
$cargoConfig = '.cargo\config.toml'
$heldConfig = '.cargo\config.toml.a4-r2-hold'
if (Test-Path -LiteralPath $heldConfig) { throw 'A prior held Cargo config exists; inspect it first.' }
Move-Item -LiteralPath $cargoConfig -Destination $heldConfig
try {
rustup component add rust-analyzer --toolchain stable
if ($LASTEXITCODE -ne 0) { throw "rust-analyzer installation failed: $LASTEXITCODE" }
cargo add --package studio-app 'reqwest@=0.13.5' --no-default-features --features blocking,rustls
if ($LASTEXITCODE -ne 0) { throw "reqwest resolution failed: $LASTEXITCODE" }
cargo add --package studio-ui 'syntect@=5.3.0' --no-default-features --features default-fancy
if ($LASTEXITCODE -ne 0) { throw "syntect resolution failed: $LASTEXITCODE" }
cargo add --package studio-ui 'rfd@=0.18.0'
if ($LASTEXITCODE -ne 0) { throw "rfd resolution failed: $LASTEXITCODE" }
cargo add --package studio-ui 'pdfium-render@=0.9.3'
if ($LASTEXITCODE -ne 0) { throw "pdfium-render resolution failed: $LASTEXITCODE" }
cargo add --package studio-ui 'egui_dock@=0.23.0' --features serde
if ($LASTEXITCODE -ne 0) { throw "egui_dock serde resolution failed: $LASTEXITCODE" }
cargo +stable check --workspace --locked
if ($LASTEXITCODE -ne 0) { throw "Locked workspace check failed: $LASTEXITCODE" }
cargo +stable tree --workspace --locked -e features
if ($LASTEXITCODE -ne 0) { throw "Dependency feature tree failed: $LASTEXITCODE" }
if (Test-Path -LiteralPath '.vendor-a4-r2') { throw 'Destination .vendor-a4-r2 already exists; preserve and inspect it before continuing.' }
cargo +stable vendor --locked '.vendor-a4-r2' 2>&1 | Tee-Object -FilePath '.dependency-bootstrap\vendor-a4-r2.log'
if ($LASTEXITCODE -ne 0) { throw "cargo vendor failed: $LASTEXITCODE" }
    $localConfig = Get-Content -Raw -LiteralPath $heldConfig
    $localConfig = $localConfig.Replace('./.vendor', './.vendor-a4-r2')
    Set-Content -LiteralPath $cargoConfig -Value $localConfig -Encoding UTF8
    cargo +stable test --offline --locked --workspace
    if ($LASTEXITCODE -ne 0) { throw "Offline vendored tests failed: $LASTEXITCODE" }
}
finally {
    if (Test-Path -LiteralPath $cargoConfig) { Remove-Item -LiteralPath $cargoConfig }
    Move-Item -LiteralPath $heldConfig -Destination $cargoConfig
}
```

In caso di errore, `finally` ripristina la configurazione Cargo locale e i comandi non rimuovono né sovrascrivono `.vendor`; conservare log e cartella `.vendor-a4-r2` per esame. `/.vendor-*/` è escluso dal repository. La configurazione è commutata temporaneamente sulla cartella nuova solamente per il test offline e poi ripristinata. Per il PDF occorre procurare una build PDFium coerente e documentarne origine, hash, licenza e modalità di distribuzione prima di abilitarne il caricamento. `syntect` e `rfd` devono essere provati per Windows e per gli obiettivi portabili prima di dichiarare supporto multipiattaforma.

## Funzioni ancora incomplete

- Il Lettore continua a mostrare testo indicizzato/riferimento; non esegue rendering PDF grafico, controllo zoom pagina, adattamento larghezza né evidenziazione geometrica. Il fallback è esplicito nella GUI.
- La ricerca Reader si appoggia all'indice FTS già acquisito; ricerca interna di ogni pagina PDF non disponibile.
- Evidenziazione sorgenti attuale è quella leggera preesistente, non `syntect`.
- LSP reale non verificato: test rust-analyzer rimane ignorato finché manca il binario reale. Hover, diagnostica e definizione non sono dichiarati funzionanti.
- Il layout salva identificativi/ordine delle schede, non geometria completa dei pannelli.
- I dialoghi di selezione file/cartelle nativi non sono disponibili; si usano i controlli esistenti.
- Nessun collaudo grafico interattivo è stato effettuato da Codex. L'acceptance del maintainer è ancora richiesta; A5 non è iniziato.

## Test e risultati

Comandi eseguiti con Rust/Cargo stable 1.99.1 e vendor locale:

```text
cargo +stable fmt --all
cargo +stable fmt --all -- --check
cargo +stable clippy --offline --locked --workspace --all-targets -- -D warnings
cargo +stable test --offline --locked --workspace
cargo +stable build --offline --locked --workspace
cargo +stable build --offline --locked --workspace --release
git diff --check
```

Esito automatico: **PASS**, 39 test passati e 1 test ignorato (integrazione con binario rust-analyzer reale), zero falliti. Le preferenze di accessibilità superano un test JSON round-trip e compatibilità di impostazioni precedenti. Il test LSP ignorato è una limitazione esplicita, non un PASS. Le build sono Windows; nessuna affermazione Linux/macOS. `A4-R2-TEST-RESULTS.json` contiene i risultati sintetici.

## Chiusura

A4-R2 è **PARTIAL / IN ATTESA DI COLLAUDO GRAFICO DEL MAINTAINER**. Sono corretti il flusso di selezione documento/riferimento e aggiunte preferenze di accessibilità, ma il reader grafico PDF e alcune funzioni editor dipendono da bootstrap e verifica successivi. Non è stato creato alcun commit né effettuato push; i file di report A3/A4 già presenti sono stati preservati. `git add` è stato bloccato da `Permission denied` durante la creazione di `.git/index.lock`. Dopo aver concesso i permessi di staging, questi sono i comandi PowerShell per includere solo i file A4-R2:

```powershell
Set-Location -LiteralPath 'E:\specweawe'
git add -- .gitignore ARCHITECTURE.md CHANGELOG.md README.md ROADMAP.md SECURITY.md TRACKER.md crates/studio-app/src/lib.rs crates/studio-app/tests/application_e2e.rs crates/studio-database/src/studio.rs crates/studio-ui/src/main.rs crates/studio-ui/src/menu_bar.rs A4-R2-REPORT.md A4-R2-TEST-RESULTS.json
git diff --cached --check
git commit -m "Improve document navigation and accessibility controls"
```
