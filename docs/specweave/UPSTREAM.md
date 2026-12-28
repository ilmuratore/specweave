# Integrare gli aggiornamenti di Zed

`upstream` è `https://github.com/zed-industries/zed`. Gli aggiornamenti si integrano con un merge, mai con un rebase della storia pubblicata.

```text
git fetch upstream
git switch -c upstream/merge-AAAA-MM-GG main
git merge upstream/main
```

Si risolvono i conflitti, si verifica la build e si apre una PR verso `main`. I punti in cui SpecWeave modifica file di Zed, e quindi dove possono comparire conflitti, sono elencati nel [TRACKER](TRACKER.md#file-di-zed-modificati).

## Regole per i conflitti

- `.github/workflows/`: i workflow di Zed sono stati tolti; le loro modifiche si scartano (`git rm` dei file che il merge rimette).
- Script riscritti per SpecWeave (`script/bundle-linux`, `script/bundle-windows.ps1` e gli altri elencati nel TRACKER): si tiene la versione di SpecWeave (`git checkout --ours`), dopo aver letto cosa cambia Zed per riportare a mano solo quello che serve anche a noi.
- Tutto il resto si prende da Zed, anche i file che SpecWeave non usa: meno differenze, merge più semplici.

## Verifica dopo il merge

- `cargo check` dei crate toccati, con `--tests`.
- `cargo test --no-fail-fast` dei crate toccati da Zed e dei crate di SpecWeave che li usano: senza `--no-fail-fast` cargo si ferma al primo crate con un errore e salta gli altri.
- Prova su Windows dell'installer, prima dell'unione.

## Storia

| Data | Fino a | Versione | Note |
|---|---|---|---|
| 2026-12-23 | `7fc0876349` | 0.1.0 | Importazione con tutta la storia |
| 2026-12-28 | `653d9b9fb1` | 0.1.1 | ACP SDK 5.10, SSH `-L`, Helix `space-w`; catena di rilascio Windows di Zed non presa (SW-D33) |

