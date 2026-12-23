# TRACKER — SpecWeave

## Stato

| Campo | Valore |
|---|---|
| Base Zed | `7fc0876349576444bde0d3f09c4a342e5f3832b8` (2026-12-23) |
| Passo attivo | 1 — rinomina e servizi di Zed disattivati |
| Vecchio SpecWeave | ramo `legacy-codex` |

## Passi

| Passo | Contenuto | Stato |
|---|---|---|
| 1 | Nome, eseguibile, identificatori e cartelle propri; servizi di Zed spenti nelle impostazioni predefinite; documenti | In corso |
| 1b | Script di pacchetto e installer (`script/bundle-*`, `crates/zed/resources`, CLI e auto-update helper) e icone proprie | Da fare: oggi si esegue con `cargo run` |
| 2 | Motore documenti (`specweave_docs`): indice, ricerca, parser e manifest da `legacy-codex`, lettura di `catalog.json` | Da fare |
| 3 | Motore AI locale (`specweave_llm`): llama.cpp con Vulkan come fornitore di modelli | Da fare |
| 4 | Strumenti Torven: citazioni, tracciabilità, gate e log | Da fare |

## Limiti noti

- **Icone:** sono ancora quelle di Zed, da sostituire nel passo 1b.
- **Pacchetti e installer:** gli script cercano ancora l'eseguibile `zed`; la CLI (`crates/cli`), l'helper di aggiornamento e `install_cli` cercano percorsi `zed`/`Zed.exe`. Fino al passo 1b si usa `cargo run`.
- **Modello predefinito dell'agente:** resta il fornitore `zed.dev`, inutilizzabile senza account: il codice di Zed richiede che sia definito. Il motore locale del passo 3 lo sostituirà.
- **Estensioni:** il catalogo delle estensioni passa ancora da `server_url` (zed.dev); scelta da decidere.

## File di Zed modificati

| File | Modifica |
|---|---|
| `README.md` | README di SpecWeave; l'originale è in `docs/specweave/README-ZED.md` |
| `crates/paths/src/paths.rs` | `APP_NAME = "SpecWeave"` |
| `crates/release_channel/src/lib.rs` | Nomi visualizzati e identificatori per canale |
| `crates/zed/Cargo.toml` | Eseguibile `specweave`, metadati dei pacchetti |
| `crates/zed/src/main.rs` | Nome del comando e del binario per i crash report |
| `crates/windows_resources/src/windows_resources.rs` | Nome del prodotto e copyright nelle risorse Windows |
| `assets/settings/default.json` | Telemetria, aggiornamento automatico, accesso, collaborazione e previsioni ospitate disattivati |
| `crates/settings/src/settings_store.rs` | `test_settings_store_basic`: valori di `auto_update` invertiti per il nuovo predefinito, stesso significato del test |
| `crates/settings/src/settings_file.rs` | `test_settings()`: provider delle edit prediction `"zed"` solo nei test, perché le suite di Zed sono scritte per quel predefinito (con `"none"` i test di `edit_prediction` restano in attesa senza fine) |

## Decisioni

| ID | Data | Decisione |
|---|---|---|
| SW-D01 | 2026-12-23 | Base: fork di Zed con storia completa in un repository privato; Zed come `upstream`, integrazione con merge |
| SW-D02 | 2026-12-23 | Licenza delle modifiche: GPL-3.0-or-later, come l'applicazione Zed |
| SW-D03 | 2026-12-23 | Servizi di Zed disattivati dalle impostazioni predefinite, senza rimuovere crate |
| SW-D04 | 2026-12-23 | Motore AI locale candidato: llama.cpp con Vulkan, integrato nell'applicazione |
