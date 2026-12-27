# Guida di SpecWeave

SpecWeave è un ambiente di sviluppo locale: un editor di codice completo (Git, terminale, LSP) con una biblioteca di documentazione tecnica e gli agenti AI Claude Agent e Codex nella stessa finestra. Gli agenti cercano e citano i manuali della biblioteca invece di cercare su internet.

English version: [en.md](en.md).

## 1. Installazione

**Windows:** scarica `SpecWeave-x86_64.exe` dalle release e avvialo. L'installer non è firmato: Windows può mostrare «editore sconosciuto»; scegli «Ulteriori informazioni → Esegui comunque».

**Linux:** scarica `specweave-linux-x86_64.tar.gz`, estrailo e avvia `specweave.app/bin/specweave`.

**Dal sorgente:** vedi «Compilare dal sorgente» nel [README](../../README.it.md#compilare-dal-sorgente). Su macchine con molti core conviene limitare i compilatori in parallelo (`cargo build -j 8`), altrimenti la memoria può finire.

## 2. La biblioteca

La biblioteca è una cartella con i documenti del progetto. SpecWeave la indicizza e la offre agli agenti.

```text
biblioteca/
├── catalog.json        elenco dei PDF (obbligatorio)
├── vendor/manuale.pdf  i PDF, in cartelle a piacere
├── progetto/           specchio della documentazione del progetto (facoltativo)
│   ├── SOURCE.json
│   └── docs/…/*.md
└── skills/             skills degli agenti (facoltativo)
    └── nome/SKILL.md
```

**`catalog.json`:**

```json
{
  "schema": 1,
  "documents": [
    {
      "id": "intel-sdm-vol3a",
      "title": "Intel 64 and IA-32 Architectures Software Developer's Manual, Volume 3A",
      "revision": "093",
      "path": "intel/sdm/253668-093-sdm-vol-3a.pdf",
      "sha256": "…",
      "vendor": "Intel",
      "set": "sdm",
      "kind": "architecture-manual",
      "relevance": "core"
    }
  ]
}
```

- Obbligatori: `id` (unico, usato nelle citazioni), `title`, `revision`, `path` (relativo alla biblioteca), `sha256` del file.
- Facoltativi, usati come filtri nel pannello: `vendor`, `set`, `kind`, `relevance`.

**Specchio della documentazione del progetto:** una cartella con `SOURCE.json` e i documenti Markdown sotto `docs/`. Ce ne può essere una sola.

```json
{ "repository": "proprietario/progetto", "commit": "b751f918c5aa…", "date": "2026-12-24" }
```

Le citazioni dei documenti dello specchio indicano progetto e commit, per esempio `` `docs/adr/ADR-9101.md` §Decisione (progetto b751f91) ``.

**Comandi** (palette con `Ctrl+Shift+P`):

| Comando | Cosa fa |
|---|---|
| `docs: set library` | Sceglie la cartella della biblioteca (oppure l'impostazione `specweave.docs.library`) |
| `docs: reindex` | Aggiorna l'indice; di norma parte da solo e riprende solo i documenti cambiati |
| `docs: cancel indexing` | Ferma l'indicizzazione; riprende da dove era arrivata |
| `docs: toggle focus` | Apre il pannello della biblioteca (anche dal menu View) |
| `docs: download models` | Scarica i modelli locali (sezione 3) |
| `docs: copy agent prompt` | Copia le regole per usare la biblioteca, per gli agenti che non leggono i prompt MCP |

Nel pannello: ricerca con filtri, apertura dei PDF nel lettore integrato, pulsante per copiare la citazione. Nel lettore: «Copy Citation» e «Translate» (sezione 6).

## 3. Modelli locali

`docs: download models` scarica circa 1,3 GB: llama.cpp (motore con Vulkan) e i modelli Qwen3-Reranker-0.6B e Qwen3-Embedding-0.6B, controllati con lo SHA-256. Poi SpecWeave calcola i vettori dei paragrafi in sottofondo (su una scheda video recente circa 500 paragrafi al secondo), con l'avanzamento nel pannello.

Con i modelli, `docs_extract` trova i paragrafi anche per significato (per esempio domande in italiano su manuali in inglese) e li ordina con il reranker. Senza modelli funziona con la ricerca per parole. L'IA locale non scrive testo: sceglie e ordina paragrafi copiati 1:1 dai documenti.

## 4. Agenti

Apri il pannello degli agenti e scegli Claude Agent o Codex; al primo uso chiedono di accedere con il proprio account. Il server MCP `specweave-docs` è registrato da solo e dà agli agenti tre strumenti:

- `docs_extract`: i paragrafi che rispondono a una domanda, con tabelle intere e citazioni;
- `docs_search`: ricerca di pagine per parole;
- `docs_read_page`: una pagina intera.

**Passare il lavoro da un agente all'altro:** il pulsante sotto ogni risposta («Send This Response to Another Agent») o il comando `project: send to agent` mandano il testo all'ultima conversazione dell'agente scelto, riaprendola se è chiusa. Il messaggio non parte da solo. `project: new agent conversation` apre una conversazione nuova con il contesto del progetto.

## 5. File di progetto e skills

Un progetto può dichiarare i ruoli degli agenti in `.specweave/project.md`, nella radice del repository:

```markdown
---
schema: 1
name: Progetto
library: nome-della-biblioteca
roles:
  reviewer:
    agent: claude-acp
    model: opus-5.5
    effort: medium
  implementer:
    agent: codex-acp
    model: 6.2-sol
    effort: high
---

Testo per gli agenti: dove sono le regole, lo stato, cosa leggere per primo.
```

- `agent`: `claude-acp` (Claude Agent) o `codex-acp` (Codex). `model` ed `effort` si scelgono fra quelli offerti dall'agente; un agente può avere un solo ruolo.
- La prima conversazione con un agente riceve come allegato il file, con il suo ruolo e quello degli altri.

**Skills:** cartelle con un `SKILL.md` (standard Agent Skills) nella cartella `skills/` della biblioteca. Ogni skill dice per quali ruoli è:

```markdown
---
name: revisione
description: Scaletta di revisione di una modifica. Usala quando ti chiedono di rivedere.
metadata:
  roles: [reviewer]
---
```

SpecWeave copia le skills nelle cartelle che gli agenti leggono (`~/.claude/skills` per Claude Agent, `~/.agents/skills` per Codex) quando si apre l'elenco degli agenti, o con `project: sync skills`. Tocca solo le copie che ha fatto lui, segnate da un file `.specweave`: le skills già presenti restano intatte.

## 6. Traduzione accanto all'originale

Nel lettore dei PDF, «Translate» offre la pagina a un agente in inglese, tedesco, francese, spagnolo o italiano. L'agente mette la traduzione accanto all'originale; nelle tabelle aggiunge una colonna tradotta; nomi di registri, campi, bit, valori e unità non si traducono; MUST, SHOULD, MAY e reserved restano in inglese con la traduzione fra parentesi. Anche nelle conversazioni in un'altra lingua l'agente cita l'originale e traduce accanto. Per il codice fa fede sempre l'originale.

## 7. Aggiornamenti

SpecWeave si aggiorna dalle release pubblicate su GitHub (`ilmuratore/specweave`). L'aggiornamento automatico si accende con l'impostazione `"auto_update": true`; il comando `auto update: check` controlla subito. La versione nuova si installa al riavvio.

## 8. Cartelle e log

| Cosa | Windows | Linux |
|---|---|---|
| Impostazioni | `%APPDATA%\SpecWeave` | `~/.config/specweave` |
| Indice, modelli, log | `%LOCALAPPDATA%\SpecWeave` | `~/.local/share/specweave` |
| Log | `%LOCALAPPDATA%\SpecWeave\logs\SpecWeave.log` | `~/.local/share/specweave/logs/SpecWeave.log` |

La telemetria è spenta: nessun dato esce dal computer, salvo quello che si scambia con gli agenti scelti.

## 9. Licenza

SpecWeave è un fork di [Zed](https://github.com/zed-industries/zed) ed è distribuito sotto GPL-3.0-or-later. Componenti di terzi e licenze: [README](../../README.it.md#componenti-di-terzi).
