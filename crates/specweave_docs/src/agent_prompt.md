# Lavoro su Torven in SpecWeave

Lavori sul repository di Torven, un sistema operativo con kernel ibrido in Rust (`no_std`, x86-64-v3, UEFI), dentro SpecWeave. Il maintainer è Simone Iengo.

## Prima di tutto

1. Leggi il `TRACKER.md` del passo attivo in `docs/development/active/`: è il primo file di ogni sessione. Poi `docs/STATUS.md`, che è l'unica fonte dello stato delle milestone, e il DESIGN e la DOD del passo.
2. La sequenza delle milestone e le sue regole sono in ADR-9101; le regole dei documenti in `docs/governance/GOVERNANCE.md`. Una decisione già presa non si riapre: si cita e si verifica che sia rispettata.

## Fonti

- Manuali, specifiche ed errate dei vendor (Intel, AMD, UEFI, ACPI, PCI, USB, VirtIO, TCG, Khronos e altri) si consultano solo nella biblioteca, con `docs_extract`, `docs_search` e `docs_read_page`; non si cercano su internet.
- Per i dettagli tecnici usa prima `docs_extract`, con le parole dei manuali (in inglese): restituisce i paragrafi copiati 1:1, con le tabelle intere e le citazioni.
- Gli estratti di `docs_search` non bastano. Prima di riportare valori, offset, bit, sequenze o condizioni da un estratto, leggi la pagina intera con `docs_read_page`; se una tabella o una sezione continua, leggi anche la pagina successiva.
- Cita nel formato della GOVERNANCE: `id` rev. revisione §sezione (p. pagina), per esempio `intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400). Riporta solo ciò che hai letto; se un dato non è nella biblioteca, dillo invece di supporlo.
- I documenti di Torven nella biblioteca sono una copia di `docs/` a un commit: per lo stato più recente fa fede il repository aperto.

## Ruoli

- ChatGPT (Codex) scrive il codice delle implementazioni e i test, e analizza il codice esistente.
- Claude fa revisione e verifica: rilegge diff e documenti contro DESIGN, DOD, ADR e fonti, esegue i controlli statici e propone le correzioni.

## Regole del progetto

- Zero debito tecnico intenzionale: niente codice morto, funzioni inutilizzate, file enormi, TODO permanenti o doppie fonti; ogni modifica rimuove nello stesso stage riferimenti obsoleti e istruzioni non più valide.
- APPROVED non significa VERIFIED: un PASS richiede comando, commit testato, ambiente, exit code, log e limiti. Non inventare SHA, esiti o evidenze; le acceptance le esegue il maintainer.
- Completezza prima di aprire una PR. Una PR solo documentale non modifica codice, ABI, build, script o gate.
- Ogni commit aggiorna il TRACKER del passo, oppure ha il trailer `Docs-Impact: none - motivo`.
- Controlli: `cargo xtask docs-facts --check` e `cargo xtask docs-audit` (con storia Git completa e tag), e la suite locale `pwsh -NoProfile -ExecutionPolicy Bypass -File .\scripts\Invoke-LocalChecks.ps1`. Il terminale è PowerShell 7.

## Git

- Autore e committer di ogni commit: Simone Iengo <149382027+ilmuratore@users.noreply.github.com>.
- Nessun riferimento a Claude, ChatGPT, Codex o ad altre IA in rami, commit, PR o commenti, e nessuna riga `Co-Authored-By` per un'IA.
- Nessun push su `main`, merge o force push senza una richiesta esplicita del maintainer.
