# Guida di SpecWeave

English version: [en.md](en.md).

Questa guida spiega come installare SpecWeave, preparare la biblioteca di documentazione e lavorare con gli agenti AI. La prima volta conviene leggerla in ordine. Dopo, ogni sezione si capisce anche da sola.

**Indice**

1. [Che cos'è SpecWeave](#1-che-cosè-specweave)
2. [Installazione](#2-installazione)
3. [Primo avvio in cinque minuti](#3-primo-avvio-in-cinque-minuti)
4. [La biblioteca](#4-la-biblioteca)
5. [Il pannello Docs e il lettore PDF](#5-il-pannello-docs-e-il-lettore-pdf)
6. [Modelli locali: la ricerca per significato](#6-modelli-locali-la-ricerca-per-significato)
7. [Gli agenti](#7-gli-agenti)
8. [File di progetto: ruoli degli agenti](#8-file-di-progetto-ruoli-degli-agenti)
9. [Skills](#9-skills)
10. [Codice di riferimento](#10-codice-di-riferimento)
11. [Clean room](#11-clean-room)
12. [Plugin](#12-plugin)
13. [Traduzione accanto all'originale](#13-traduzione-accanto-alloriginale)
14. [Aggiornamenti](#14-aggiornamenti)
15. [Cartelle, log e privacy](#15-cartelle-log-e-privacy)
16. [Problemi frequenti](#16-problemi-frequenti)
17. [Riepilogo dei comandi](#17-riepilogo-dei-comandi)
18. [Licenza](#18-licenza)

---

## 1. Che cos'è SpecWeave

SpecWeave è un ambiente di sviluppo che funziona sul tuo computer. Nella stessa finestra mette insieme tre cose:

- **un editor di codice completo**, con Git, terminale e language server per i linguaggi più diffusi. È basato su [Zed](https://github.com/zed-industries/zed);
- **una biblioteca di documentazione tecnica**: i manuali, le specifiche e i documenti del tuo progetto, indicizzati e consultabili;
- **due agenti AI**, Claude Agent e Codex, che possono leggere quella biblioteca.

La terza è quella che conta. Supponi di chiedere a un agente il significato di un registro o di un campo di una specifica. L'agente non cerca su internet e non risponde a memoria. Usa gli strumenti di SpecWeave per **trovare i paragrafi giusti nei tuoi documenti e citarli parola per parola**, con nome del documento, revisione, sezione e pagina. Così puoi sempre controllare da dove arriva ogni valore.

**L'IA locale non scrive testo.** SpecWeave può usare dei piccoli modelli sulla tua scheda video, ma servono solo a *trovare* e *ordinare* i paragrafi. Il testo delle citazioni è sempre copiato dai documenti, mai riformulato.

**Per chi è.** SpecWeave è nato per sviluppare il sistema operativo Torven, ma va bene per qualsiasi progetto con documenti da seguire: firmware, driver, protocolli, norme, standard interni.

**Lingua dell'interfaccia.** Menu e pulsanti sono in inglese. Gli agenti rispondono nella lingua in cui scrivi.

## 2. Installazione

### Windows (10 e 11, x64)

1. Apri la pagina dell'[ultima release](https://github.com/ilmuratore/specweave/releases/latest) e scarica `SpecWeave-x86_64.exe`.
2. Avvia il file. L'installer è in cinque lingue (italiano, inglese, tedesco, francese, spagnolo) e usa quella del sistema.
3. L'installer **non è firmato**, quindi Windows può mostrare «Windows ha protetto il PC» o «editore sconosciuto». Scegli **Ulteriori informazioni → Esegui comunque**.
4. Segui i passi e alla fine avvia SpecWeave.

L'installer contiene tutto quello che serve alla biblioteca, compreso PDFium, il motore che legge i PDF. I modelli locali sono facoltativi e si scaricano dopo, da dentro SpecWeave (sezione 6).

**Disinstallare:** vai in **Impostazioni → App → App installate → SpecWeave → Disinstalla**. Impostazioni, indice e modelli restano nelle cartelle della sezione 15: se vuoi, cancellali a mano.

SpecWeave usa cartelle e nomi propri. Se hai installato anche Zed, i due programmi non si danno fastidio.

### Linux (x86_64)

Dalla pagina dell'[ultima release](https://github.com/ilmuratore/specweave/releases/latest) scarica il pacchetto adatto alla tua distribuzione:

| Distribuzione | File | Installazione |
|---|---|---|
| Debian, Ubuntu, Linux Mint, Pop!_OS | `specweave_<versione>-1_amd64.deb` | `sudo apt install ./specweave_<versione>-1_amd64.deb` |
| Fedora, RHEL, Rocky, Alma | `specweave-<versione>-1.x86_64.rpm` | `sudo dnf install ./specweave-<versione>-1.x86_64.rpm` |
| openSUSE | `specweave-<versione>-1.x86_64.rpm` | `sudo zypper install --allow-unsigned-rpm ./specweave-<versione>-1.x86_64.rpm` |
| Tutte le altre (Arch, …) | `specweave-linux-x86_64.tar.gz` | vedi sotto |

Con `.deb` e `.rpm`:
- SpecWeave si installa in `/opt/specweave`;
- il comando `specweave` è disponibile nel terminale;
- la voce compare nel menu delle applicazioni.

Il `.rpm` non è firmato: `dnf` lo installa e mostra solo un avviso sui controlli OpenPGP, mentre sulle Fedora recenti `rpm -i` usato da solo lo rifiuta («no signature»). Usa quindi `dnf` o `zypper`, come nella tabella.

Per disinstallare: `sudo apt remove specweave` oppure `sudo dnf remove specweave` (`sudo zypper remove specweave` su openSUSE).

**Con il `.tar.gz`** SpecWeave si installa nella tua cartella personale, senza permessi di amministratore. Basta lo script di installazione del repository:

```bash
curl -fsSLO https://raw.githubusercontent.com/ilmuratore/specweave/main/script/install.sh
SPECWEAVE_BUNDLE_PATH=./specweave-linux-x86_64.tar.gz sh install.sh
```

Lo script estrae SpecWeave in `~/.local/specweave.app`, crea il comando `~/.local/bin/specweave` e aggiunge la voce nel menu. Se mancano librerie di sistema, le elenca. Per disinstallare: `rm -rf ~/.local/specweave.app ~/.local/bin/specweave ~/.local/share/applications/io.github.ilmuratore.SpecWeave.desktop`.

**Requisiti:**
- una distribuzione con glibc 2.31 o successiva: Debian 11+ (Debian 11 è fuori supporto dal 2026), Ubuntu 20.04+, Fedora 32+, RHEL/Rocky/Alma 9, openSUSE Leap 15, Arch;
- una scheda video con driver **Vulkan**: l'interfaccia di SpecWeave la usa per disegnare. Su Debian e Ubuntu il pacchetto `mesa-vulkan-drivers` copre le schede AMD e Intel; per NVIDIA serve il driver proprietario;
- per i **modelli locali** (sezione 6) serve Ubuntu 22.04, Debian 12 o una distribuzione più recente: llama.cpp per Linux non funziona sulle versioni più vecchie. Il resto di SpecWeave sì.

**Aggiornamenti:** con il `.tar.gz` SpecWeave si aggiorna da solo, come su Windows. Con `.deb` e `.rpm` i file appartengono al sistema: per aggiornare scarica e installa il pacchetto nuovo con lo stesso comando (sezione 14).

### Dal sorgente

Vedi «Compilare dal sorgente» nel [README](../../README.it.md#compilare-dal-sorgente). Attenzione alla memoria: le build di rilascio ne usano molta.
- Su macchine con molti core conviene limitare i compilatori in parallelo, per esempio con `CARGO_BUILD_JOBS=4`.
- Su Windows conviene anche tenere attivo il file di paging, anche se hai molta RAM.

## 3. Primo avvio in cinque minuti

Ecco il percorso più breve per vedere SpecWeave al lavoro. I dettagli sono nelle sezioni successive.

1. **Prepara la cartella della biblioteca:** mettici qualche PDF e un file `catalog.json` che li elenca (il formato è nella [sezione 4](#4-la-biblioteca)).
2. **Apri il pannello Docs:** dal pulsante nella barra di stato oppure dal menu **View → Documentation Panel**. Premi **Choose the documentation library…** e scegli la cartella.
3. **Aspetta l'indicizzazione.** Il pannello mostra `Indexing 3/12 · nome-documento`. La prima volta, con manuali grandi, ci vuole qualche minuto. Le volte dopo si rifanno solo i documenti cambiati.
4. **Prova una ricerca** nel campo «Search the documentation…» e apri un risultato: il PDF si apre nel lettore integrato, alla pagina giusta.
5. **(Facoltativo) Scarica i modelli locali** con il comando `docs: download models`, per cercare anche per significato.
6. **Apri un agente.** Nel pannello degli agenti scegli Claude Agent o Codex, accedi con il tuo account e fai una domanda sui tuoi documenti. Per esempio: *«Che cosa dice il manuale sul bit 0 del registro di controllo? Cita il paragrafo.»*

Tutti i comandi sono nella **palette dei comandi**: premi `Ctrl+Shift+P` e scrivi una parte del nome, per esempio `docs`.

## 4. La biblioteca

La biblioteca è una normale cartella sul disco. SpecWeave la legge, ne costruisce un indice e la mette a disposizione degli agenti. I tuoi file non vengono mai modificati.

### Com'è fatta

```text
biblioteca/
├── catalog.json            elenco dei PDF (obbligatorio)
├── intel/sdm/manuale.pdf   i PDF, in sottocartelle a piacere
├── uefi/spec.pdf
├── progetto/               specchio della documentazione del progetto (facoltativo)
│   ├── SOURCE.json
│   └── docs/…/*.md
└── skills/                 skills degli agenti (facoltativo, sezione 9)
    └── revisione/SKILL.md
```

Sono obbligatori solo `catalog.json` e i PDF. Le altre due parti si aggiungono quando servono.

### Il catalogo: `catalog.json`

Il catalogo dice a SpecWeave quali PDF fanno parte della biblioteca e con che nome citarli. I PDF che non sono nel catalogo vengono ignorati.

```json
{
  "schema": 1,
  "documents": [
    {
      "id": "intel-sdm-vol3a",
      "title": "Intel 64 and IA-32 Architectures Software Developer's Manual, Volume 3A",
      "revision": "093",
      "path": "intel/sdm/253668-093-sdm-vol-3a.pdf",
      "sha256": "3f5c…",
      "vendor": "Intel",
      "set": "sdm",
      "kind": "architecture-manual",
      "relevance": "core"
    }
  ]
}
```

| Campo | Obbligatorio | A cosa serve |
|---|---|---|
| `schema` | sì | Versione del formato, oggi sempre `1` |
| `id` | sì | Nome breve e unico del documento. Compare nelle citazioni, quindi conviene che sia leggibile |
| `title` | sì | Titolo completo |
| `revision` | sì | Revisione o versione del documento, per esempio `093` o `2.10`. Compare nelle citazioni |
| `path` | sì | Percorso del PDF, relativo alla cartella della biblioteca, con `/` come separatore |
| `sha256` | sì | Impronta SHA-256 del file: garantisce che il PDF sia proprio quello dichiarato |
| `vendor`, `set`, `kind`, `relevance` | no | Etichette libere che il pannello usa come filtri: per esempio produttore, collana, tipo di documento, importanza |

**Calcolare lo SHA-256:**

- Windows (PowerShell): `Get-FileHash -Algorithm SHA256 .\intel\sdm\manuale.pdf`
- Linux: `sha256sum intel/sdm/manuale.pdf`

SpecWeave **non indicizza** un documento in tre casi:
- il file manca;
- il suo SHA-256 è diverso da quello del catalogo;
- è solo un «puntatore» Git LFS, senza il contenuto vero.

Nel pannello compare la riga «N documents not indexed»: cliccala per vedere il motivo di ogni documento.

### Lo specchio della documentazione del progetto

Oltre ai PDF, la biblioteca può contenere **una** copia della documentazione Markdown del progetto: decisioni architetturali, specifiche interne, regole. Così gli agenti possono citare anche quei documenti, con la revisione esatta.

Lo specchio è una cartella con un file `SOURCE.json` e i documenti Markdown sotto `docs/`:

```json
{ "repository": "proprietario/progetto", "commit": "b751f918c5aa…", "date": "2026-12-24" }
```

- **Nome del progetto:** viene da `repository`, cioè la parte dopo `/`. Se manca, si usa il nome della cartella.
- **Revisione:** è il commit, accorciato nelle citazioni. Per esempio `` `docs/adr/ADR-9101.md` §Decisione (progetto b751f91) ``.
- **Filtri:** nel pannello questi documenti hanno come vendor il nome del progetto e come tipo `project-doc`, quindi si possono filtrare.
- **Aggiornamento:** copia di nuovo i file e cambia `commit` in `SOURCE.json`. Alla prossima indicizzazione SpecWeave rifà solo quello che è cambiato.

### Scegliere la biblioteca

- la prima volta, dal pannello Docs con **Choose the documentation library…**;
- per cambiarla, con il comando `docs: set library`;
- oppure scrivendo il percorso nel file delle impostazioni, che si apre con il comando `zed: open settings file`:

```json
{
  "specweave": {
    "docs": {
      "library": "D:\\docs-library"
    }
  }
}
```

Nello stesso gruppo ci sono altre tre impostazioni:
- `button`: mostra o nasconde il pulsante del pannello nella barra di stato;
- `dock`: dove sta il pannello, `"left"`, `"right"` o `"bottom"`;
- `default_width`: larghezza del pannello, in pixel.

### L'indicizzazione

- **Quando parte:** da sola, quando scegli la biblioteca e a ogni avvio di SpecWeave.
- **È incrementale:** i documenti già indicizzati e non cambiati non si rifanno.
- **Non blocca l'editor:** lavora in sottofondo, su un thread separato, e intanto puoi continuare a usare l'editor.
- **Come fermarla:** con la **×** accanto all'avanzamento o con `docs: cancel indexing`. L'indice resta parziale, e la volta dopo il lavoro riprende da lì.
- **Come rilanciarla a mano:** con `docs: reindex` o con il pulsante **Update index**, per esempio dopo aver aggiunto PDF al catalogo.

## 5. Il pannello Docs e il lettore PDF

### Il pannello

Il pannello Docs si apre dal pulsante nella barra di stato, dal menu **View → Documentation Panel** o con il comando `docs: toggle focus`. In alto mostra lo stato della biblioteca: numero di documenti e pagine, avanzamento dell'indicizzazione, eventuali problemi.

- **Ricerca:** scrivi nel campo «Search the documentation…». È una ricerca a testo pieno, per parole, su tutti i documenti.
- **Filtri:** quattro menu (Vendor, Set, Kind, Relevance) restringono i risultati in base alle etichette del catalogo. «Any …» toglie il filtro.
- **Risultati:** per ognuno vedi documento, pagina e un estratto. Con un clic il documento si apre al punto giusto. Il pulsante accanto copia la citazione.

### Il lettore PDF

I PDF si aprono in una scheda dell'editor, come i file di codice. Nella barra in alto trovi:

- **Bookmarks**: l'indice del PDF, per saltare a un capitolo;
- **pagina precedente e successiva**, e lo **zoom** avanti e indietro;
- **Copy Citation**: copia la citazione della pagina, per esempio `intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400), pronta da incollare in un commento o in un messaggio;
- **Translate**: chiede a un agente di tradurre la pagina (sezione 13). Lo stesso menu c'è anche con il tasto destro sulla pagina.

I documenti Markdown dello specchio, invece, si aprono come normali file Markdown.

## 6. Modelli locali: la ricerca per significato

Senza modelli, SpecWeave trova i paragrafi **per parole**: funziona bene se usi gli stessi termini del manuale. Con i modelli locali li trova anche **per significato**. Puoi fare domande in italiano su manuali in inglese, o usare parole diverse da quelle del testo.

### Scaricarli

Esegui `docs: download models`. SpecWeave scarica circa **1,3 GB**:

- **llama.cpp**, il motore che fa girare i modelli sulla scheda video tramite Vulkan;
- **Qwen3-Embedding-0.6B**, che trasforma ogni paragrafo in un vettore di numeri per la ricerca per significato;
- **Qwen3-Reranker-0.6B**, che riordina i paragrafi trovati, dal più pertinente al meno pertinente.

Ogni file viene controllato con lo SHA-256 prima dell'uso. Il download si fa una volta sola.

### Cosa succede dopo

SpecWeave calcola in sottofondo i vettori di tutti i paragrafi della biblioteca. Il pannello mostra «Preparing the search by meaning: N of M paragraphs». Su una scheda video recente vanno circa 500 paragrafi al secondo. Puoi fermarlo con la **×**: riprende da lì alla prossima indicizzazione.

Da quel momento lo strumento `docs_extract` degli agenti cerca in due modi, per parole e per significato, e passa i candidati al reranker. Tu non devi fare niente di diverso: le risposte degli agenti diventano più precise.

**Ricorda:** i modelli locali non scrivono mai testo. Scelgono e ordinano paragrafi, che restano copiati 1:1 dai documenti.

## 7. Gli agenti

### Aprire un agente

Apri il pannello degli agenti, dal pulsante nella barra di stato o con il comando `agent: toggle focus`, e inizia una nuova conversazione con **Claude Agent** o **Codex**. Al primo uso ogni agente ti chiede di accedere con il tuo account: segui le istruzioni a schermo. SpecWeave non vede e non conserva le tue credenziali.

### Come gli agenti usano la biblioteca

SpecWeave registra da solo, per entrambi gli agenti, il server `specweave-docs`. È un server MCP, cioè un modo standard per dare strumenti a un agente. Gli strumenti sono tre:

| Strumento | Cosa restituisce | Quando lo usa l'agente |
|---|---|---|
| `docs_extract` | I paragrafi che rispondono a una domanda, copiati 1:1, con tabelle intere e la citazione di ognuno | Quasi sempre: è lo strumento principale |
| `docs_search` | Un elenco di pagine che contengono certe parole | Per orientarsi o cercare un termine preciso |
| `docs_read_page` | Il testo di una pagina intera | Quando serve il contesto attorno a un paragrafo |

Il server offre anche le **regole d'uso della biblioteca**, come prompt MCP chiamato `library`. Negli agenti che supportano i prompt MCP compare come comando con la barra. Per gli altri, `docs: copy agent prompt` copia le stesse regole negli appunti: incollale all'inizio della conversazione.

### Fare buone domande

- Chiedi esplicitamente la citazione: *«Cita il paragrafo del manuale»*.
- Se sai qual è il documento, nominalo: *«Nella specifica UEFI, come si chiama il campo…»*.
- Per i valori numerici (indirizzi, bit, tempi) chiedi la tabella: `docs_extract` la restituisce intera.
- Se la risposta non ti convince, apri la citazione nel lettore e controlla la pagina. Le citazioni esistono proprio per questo.

### Passare il lavoro da un agente all'altro

Spesso conviene far lavorare i due agenti insieme: uno scrive il codice, l'altro lo rivede. SpecWeave fa questo passaggio con un clic.

- **Sotto ogni risposta** c'è il pulsante **Send This Response to Another Agent**. Si apre una piccola finestra «Send to…»: scegli l'agente, e il testo va nella sua **ultima conversazione**, che si riapre se era chiusa.
- **Da un editor**, il comando `project: send to agent` manda il testo selezionato. Se non hai selezionato niente, manda quello negli appunti.
- Il messaggio **non parte da solo**: arriva nel campo di scrittura, così puoi aggiungere una riga prima di inviarlo.
- `project: new agent conversation` apre invece una **conversazione nuova** con un agente, con il contesto del progetto (sezione 8).

## 8. File di progetto: ruoli degli agenti

Un progetto può dire a SpecWeave quale agente fa cosa, con quale modello e con quale livello di ragionamento. Per farlo serve il file `.specweave/project.md` nella radice del repository.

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

Le regole del progetto sono in `docs/REGOLE.md`; lo stato del lavoro in `docs/STATO.md`.
Leggi prima le regole, poi lo stato.
```

Il file ha due parti: in alto un'intestazione YAML fra due righe `---`, sotto un testo libero in Markdown.

| Campo | A cosa serve |
|---|---|
| `schema` | Versione del formato: `1`, oppure `2` per le biblioteche di codice e i plugin (sezioni 10 e 12) |
| `name` | Nome del progetto, mostrato agli agenti |
| `library` | Nome della biblioteca di documentazione del progetto, che viene detto agli agenti (facoltativo) |
| `roles` | I ruoli. Il nome di ogni ruolo è libero: `reviewer`, `implementer`, `tester`… |
| `agent` | `claude-acp` per Claude Agent, `codex-acp` per Codex |
| `model`, `effort` | Modello e livello di ragionamento, fra quelli che l'agente offre (facoltativi) |

**Regola:** ogni agente può avere un solo ruolo. Se il file contiene un errore, per esempio manca l'intestazione, un ruolo non ha l'agente o un agente ha due ruoli, SpecWeave lo segnala con una notifica che spiega il problema.

**A cosa serve il file:** la prima conversazione con un agente riceve in allegato un riepilogo del progetto. Il riepilogo dice all'agente chi è («sei il reviewer di questo progetto»), con chi lavora e quale biblioteca usare, e poi riporta il testo libero del file. Così ogni agente parte sapendo già dove sono le regole e cosa leggere per primo.

Il file lo legge SpecWeave, non gli agenti: non servono file pensati per un agente specifico, come `AGENTS.md` o `CLAUDE.md`.

## 9. Skills

Le **skills** sono istruzioni riutilizzabili per gli agenti: una scaletta di revisione, le regole dei commit, il modo di verificare una fonte. Seguono lo standard aperto *Agent Skills*: ogni skill è una cartella con un file `SKILL.md`.

### Dove si mettono

Le skills vanno nella cartella `skills/` della biblioteca. Così viaggiano con la documentazione del progetto e sono uguali per tutti.

```markdown
---
name: revisione
description: Scaletta di revisione di una modifica. Usala quando ti chiedono di rivedere codice.
metadata:
  roles: [reviewer]
---

1. Leggi la descrizione della modifica.
2. Controlla che ogni valore preso dai manuali abbia la sua citazione.
3. …
```

- `name` e `description` sono richiesti dallo standard. L'agente legge la descrizione per decidere quando usare la skill, quindi conviene scrivere *quando* usarla.
- `metadata.roles` è l'aggiunta di SpecWeave: l'elenco dei ruoli del file di progetto a cui la skill è destinata. Una skill senza ruoli non viene installata.

### Come arrivano agli agenti

SpecWeave copia ogni skill nella cartella che legge l'agente di quel ruolo:

- Claude Agent: `~/.claude/skills` (su Windows `%USERPROFILE%\.claude\skills`);
- Codex: `~/.agents/skills` (su Windows `%USERPROFILE%\.agents\skills`).

La copia avviene da sola quando apri l'elenco degli agenti, oppure a mano con `project: sync skills`. Una notifica dice quali skills sono state aggiornate o tolte.

**Le skills che hai già restano al sicuro.**
- Ogni copia fatta da SpecWeave è segnata da un piccolo file `.specweave`, con il nome del progetto e l'impronta del contenuto.
- SpecWeave aggiorna o toglie solo le cartelle con quel segno: le skills che hai messo tu a mano restano intatte.
- Se una skill sparisce dalla biblioteca, o non è più destinata a quel ruolo, la sua copia viene tolta.

## 10. Codice di riferimento

I manuali dicono come *deve* funzionare l'hardware; il codice di altri progetti mostra come funziona *davvero*, con i suoi casi particolari. Una **biblioteca di codice** raccoglie sorgenti di altri progetti, ciascuno fissato a un commit e con la sua licenza, e gli agenti la consultano con tre strumenti: `refs_search`, `refs_read` e `refs_compare`.

### Il catalogo

Una biblioteca di codice è un repository con un `catalog.json` di tipo `code`:

```json
{
  "schema": 1,
  "kind": "code",
  "name": "refs",
  "entries": [
    {
      "id": "edk2-xhci",
      "project": "EDK2",
      "url": "https://github.com/tianocore/edk2",
      "commit": "<40 cifre esadecimali>",
      "paths": ["MdeModulePkg/Bus/Pci/XhciDxe"],
      "license": "BSD-2-Clause-Patent",
      "class": "permissive"
    }
  ]
}
```

| Campo | A cosa serve |
|---|---|
| `name` | Il nome con cui il file di progetto cita la biblioteca |
| `id` | Il nome della voce nelle citazioni: minuscole, cifre, `-`, `_` e `.`, unico fra tutte le biblioteche |
| `url`, `commit` | Il repository e il commit, di 40 cifre: le citazioni restano valide anche quando la biblioteca si aggiorna |
| `paths` | Le cartelle o i file da scaricare: solo quelli, non l'intero progetto |
| `license` | L'espressione SPDX della licenza, per esempio `GPL-2.0-only` o `MIT OR Apache-2.0` |
| `class` | `permissive` o `copyleft`: è il dato che usano i ruoli |

SpecWeave controlla la licenza anche file per file: un file con un'intestazione `SPDX-License-Identifier` copyleft dentro una voce permissiva conta come copyleft. Una voce con una licenza che SpecWeave non conosce non si indicizza.

### Scaricare i sorgenti

I sorgenti non stanno nel repository della biblioteca: li scarica lo script `sync-refs` nella cartella `sources/`, che il repository deve ignorare. Servono Git e Python 3.

```bash
script/sync-refs /percorso/della/biblioteca
```

Su Windows, dalla cartella dei sorgenti di SpecWeave:

```powershell
py script\sync-refs E:\biblioteca-codice
```

- Per ogni voce lo script scarica solo i file di `paths` e le licenze alla radice del progetto, al commit del catalogo.
- Rilanciato, aggiorna solo le voci cambiate e toglie quelle uscite dal catalogo.
- Non tocca una copia con modifiche locali, né una cartella che non ha creato lui.
- Con `--check` non cambia niente e dice lo stato di ogni voce: deve essere `ok` per tutte.

### Aggiungerla a SpecWeave

Esegui `docs: add code library` e scegli la cartella: SpecWeave la aggiunge all'impostazione `specweave.docs.code_libraries` e la indicizza. Nel pannello compare una riga `Code · nome: N entries, M files`. Il codice C e Rust si divide in funzioni, strutture e macro, l'assembly in etichette e macro; gli altri file in blocchi di righe. Dopo `sync-refs` esegui `docs: reindex`.

### Come gli agenti usano il codice

- `refs_search` cerca per nome (`XhcCreateUsbHc`, anche con `create usb`) o per testo. Prima vengono i pezzi con tutte le parole; se nessuno le ha tutte, quelli con alcune, i migliori prima.
- `refs_read` legge un pezzo o un intervallo di righe.
- Le citazioni hanno la forma `id@commit:percorso:righe`.
- Il codice mostra come hanno fatto altri; l'autorità sull'hardware restano i manuali.

Nell'editor, `docs: look up` cerca la selezione, o la parola sotto il cursore, nei documenti e nel codice di riferimento; un clic su un risultato apre il file della copia alla riga giusta. **Il pannello mostra solo codice permissivo**: l'editor è anche il posto dove si scrive il codice.

### Chi legge cosa

Il file di progetto (sezione 8), con `schema: 2`, dice quali biblioteche legge ogni ruolo:

```yaml
schema: 2
libraries: [docs, refs]
roles:
  analyst:
    agent: claude-acp
    libraries: [docs, refs]
  implementer:
    agent: codex-acp
    libraries: [docs, refs:permissive]
```

- `libraries` in cima elenca le biblioteche del progetto, per il `name` del loro catalogo.
- `libraries` di un ruolo dice cosa legge quel ruolo; `:permissive` limita al codice permissivo.
- Un ruolo senza `libraries` non legge biblioteche di codice. Senza file di progetto, o per un agente senza ruolo, solo il codice permissivo. Un file di progetto con un errore non dà codice a nessuno.
- Il limite lo applica SpecWeave dentro gli strumenti, non un'istruzione nel prompt: un agente limitato non trova, non legge e non vede nominate le voci escluse.
- «Invia a…» non passa la risposta di un ruolo a un ruolo che legge meno codice: si passa una specifica rivista (sezione 11).

**Limite:** SpecWeave non impedisce a un agente di leggere file sul disco con i suoi strumenti di sistema. Tieni la cartella della biblioteca fuori dalle cartelle che apre chi implementa, e scrivilo nelle regole del progetto.

## 11. Clean room

Il codice copyleft si può studiare, ma non copiare in un progetto con un'altra licenza. Il **clean room** separa chi legge da chi scrive:

1. **Analista:** legge manuali e codice di riferimento, anche copyleft, e scrive una **specifica** in Markdown: comportamento, sequenze, stati, errori. Niente codice, nomi interni o commenti copiati.
2. **Revisione della specifica**, da un altro ruolo.
3. **Implementer:** scrive il codice dalla specifica, dai manuali e dal solo codice permissivo.
4. **Controllo:** `refs_compare` confronta il codice scritto, o la specifica, con le voci di riferimento.

Una specifica ha un'intestazione come questa:

```markdown
---
kind: specification
sources: [linux-xhci@<commit>, edk2-xhci@<commit>]
review: approved
---
```

`refs_compare` segnala tre tipi di somiglianza, ciascuno con le righe e la citazione della fonte, mai con il suo testo:

- `verbatim`: lo stesso codice, nomi compresi;
- `renamed`: la stessa struttura con nomi, numeri e stringhe cambiati;
- `comment`: le stesse frasi nei commenti o nella specifica.

Il risultato elenca prima le voci con più impronte in comune, poi le regioni più forti. Tabelle di costanti ed elenchi ripetitivi non contano. Per una specifica controlla anche `sources`, `review` e che non contenga blocchi di codice.

Un risultato pulito non prova che non ci sia copia, e una somiglianza la giudica una persona: anche i nomi presi da un manuale si somigliano. Il clean room riduce il rischio, non è un parere legale.

I modelli della skill `clean-room` e della specifica sono in [`docs/specweave/modelli/clean-room`](../specweave/modelli/clean-room/SKILL.md): copiali nella cartella `skills/` della biblioteca.

## 12. Plugin

Un plugin aggiunge a SpecWeave quello che serve a un progetto o a un tipo di lavoro, senza toccare SpecWeave. È una cartella con un `plugin.json`:

```json
{
  "schema": 1,
  "name": "esempio-driver",
  "version": "0.1.0",
  "skills": "skills",
  "tasks": "tasks.json",
  "mcp_servers": [
    {
      "name": "esempio-tools",
      "command": "python3",
      "args": ["${plugin}/server.py"],
      "libraries": true
    }
  ],
  "code_libraries": ["refs"]
}
```

| Campo | A cosa serve |
|---|---|
| `skills` | Una cartella di skills, come quelle della biblioteca (sezione 9) |
| `tasks` | Un file nel formato di `tasks.json` di Zed, per esempio per avviare un emulatore |
| `mcp_servers` | Server MCP con strumenti propri, avviati dagli agenti. `${plugin}` è la cartella del plugin; con `"libraries": true` il server riceve le stesse biblioteche di codice del ruolo, e nessun'altra |
| `code_libraries` | Cartelle del plugin con un `catalog.json` di tipo `code` |

Il file di progetto elenca i plugin, con percorsi relativi al repository o assoluti, anche in un repository privato accanto:

```yaml
schema: 2
plugins: [../plugin-privati/driver]
```

- Le skills dei plugin si installano con `project: sync skills`, come le altre.
- Task e biblioteche di codice si aggiungono quando apri il progetto, o con `project: reload plugins`.
- I server MCP arrivano agli agenti esterni (Claude Agent e Codex) nelle conversazioni nuove.

Un plugin di prova, con una skill, un task e un server che mostra con quali biblioteche viene avviato, è in [`docs/specweave/modelli/plugin-esempio`](../specweave/modelli/plugin-esempio/plugin.json).

## 13. Traduzione accanto all'originale

Molti manuali esistono solo in inglese. SpecWeave può chiedere a un agente di tradurre una pagina, **senza mai sostituire l'originale**.

**Come si usa:** nel lettore PDF premi **Translate** (o il tasto destro sulla pagina) e scegli la lingua: inglese, tedesco, francese, spagnolo o italiano. La richiesta va all'agente che scegli, con le regole di traduzione già incluse.

**Le regole che l'agente segue:**

- la traduzione sta **accanto** al testo originale, paragrafo per paragrafo;
- nelle tabelle aggiunge una colonna tradotta, senza toccare le colonne originali;
- **non traduce** nomi di registri, campi, bit, valori, unità di misura e identificatori;
- le parole normative **MUST, SHOULD, MAY** e **reserved** restano in inglese, con la traduzione fra parentesi;
- per il codice fa sempre fede l'originale.

Anche nelle conversazioni normali in un'altra lingua, gli agenti citano il testo originale e mettono la traduzione accanto.

## 14. Aggiornamenti

SpecWeave si aggiorna dalle release pubblicate su GitHub ([ilmuratore/specweave](https://github.com/ilmuratore/specweave/releases)), mai dai server di Zed.

- L'aggiornamento automatico è **acceso** di serie: ogni tanto SpecWeave controlla se c'è una versione nuova e la scarica in sottofondo.
- Il comando `auto update: check` controlla subito.
- La versione nuova si installa **al riavvio** di SpecWeave.
- Per spegnerlo, scrivi `"auto_update": false` nelle impostazioni.
- **Linux con `.deb` o `.rpm`:** l'aggiornamento automatico è spento, perché i file appartengono al sistema. `auto update: check` spiega dove trovare la versione nuova: scarica il pacchetto dalla release e installalo con lo stesso comando della prima volta.

Le note di ogni versione sono nella pagina della release.

## 15. Cartelle, log e privacy

| Cosa | Windows | Linux |
|---|---|---|
| Impostazioni | `%APPDATA%\SpecWeave` | `~/.config/specweave` |
| Indice della biblioteca, modelli, dati | `%LOCALAPPDATA%\SpecWeave` | `~/.local/share/specweave` |
| Log | `%LOCALAPPDATA%\SpecWeave\logs\SpecWeave.log` | `~/.local/share/specweave/logs/SpecWeave.log` |

L'indice si può cancellare senza problemi: SpecWeave lo ricostruisce alla prossima indicizzazione. I modelli, invece, andrebbero scaricati di nuovo.

**Privacy.** La telemetria è spenta e i servizi cloud di Zed sono disattivati. Biblioteca, indice e modelli locali restano sul tuo computer. Dal computer esce solo questo:

- quello che scambi con gli agenti che scegli di usare (Claude Agent, Codex), compresi i paragrafi che citano;
- il controllo degli aggiornamenti su GitHub;
- i download che chiedi tu (modelli, estensioni, language server).

## 16. Problemi frequenti

**Il pannello dice «No documentation library is configured».**
Non hai ancora scelto la biblioteca: premi **Choose the documentation library…** o usa `docs: set library`.

**Un documento non compare nei risultati.**
Prima controlla che sia nel `catalog.json`, perché i PDF fuori dal catalogo vengono ignorati. Se c'è, guarda nel pannello la riga «N documents not indexed». I motivi possibili sono tre:
- il file manca;
- lo SHA-256 è diverso, perché il PDF è stato sostituito: ricalcola l'impronta;
- è un file Git LFS non scaricato: esegui `git lfs pull`.

**Compare «PDFium is not available».**
Con l'installer non dovrebbe succedere. Se compili dal sorgente, scarica PDFium una volta con `script/download-pdfium` (Linux) o `script\download-pdfium.ps1` (Windows).

**L'agente non usa la biblioteca e risponde a memoria.**
Chiedigli esplicitamente di usare gli strumenti `docs_` e di citare. Se succede ancora, dagli le regole all'inizio della conversazione, con il prompt `library` o con `docs: copy agent prompt`.

**L'agente dice che i modelli locali non sono scaricati.**
Esegui `docs: download models`. Nel frattempo la ricerca funziona per parole.

**Le skills non compaiono nell'agente.**
Servono tre cose:
- un `.specweave/project.md` con i ruoli;
- la biblioteca scelta;
- skills con `metadata.roles` che nominano quei ruoli.

Poi esegui `project: sync skills` e leggi la notifica. Alcuni agenti leggono le skills solo all'inizio di una conversazione: aprine una nuova.

**Un agente non ha gli strumenti `refs_`.**
Controlla nel pannello che la biblioteca di codice sia indicizzata e che il file di progetto la dia al ruolo di quell'agente (sezione 10). Gli strumenti si decidono quando parte la conversazione: dopo aver cambiato il file di progetto o aggiunto una biblioteca, aprine una nuova.

**`sync-refs` dice «local changes» o dà un errore su una voce.**
Se non hai modificato tu quei file, cancella la cartella `sources/<id>` della voce e rilancia lo script: la riscarica da zero.

**Qualcosa non va e non capisci perché.**
Guarda il log (sezione 15). Se è un errore di SpecWeave, apri una [segnalazione](https://github.com/ilmuratore/specweave/issues) e allega le righe del log. Per le vulnerabilità, invece, usa la [segnalazione privata](https://github.com/ilmuratore/specweave/security).

## 17. Riepilogo dei comandi

Sono tutti nella palette dei comandi (`Ctrl+Shift+P`).

| Comando | Cosa fa |
|---|---|
| `docs: toggle focus` | Apre o chiude il pannello della biblioteca |
| `docs: set library` | Sceglie la cartella della biblioteca |
| `docs: add code library` | Aggiunge una biblioteca di codice di riferimento |
| `docs: look up` | Cerca la selezione, o la parola sotto il cursore, nei documenti e nel codice |
| `docs: reindex` | Aggiorna l'indice a mano |
| `docs: cancel indexing` | Ferma l'indicizzazione, che la volta dopo riprende da lì |
| `docs: download models` | Scarica i modelli locali (circa 1,3 GB) |
| `docs: copy agent prompt` | Copia le regole d'uso della biblioteca per gli agenti |
| `docs: copy citation` | Copia la citazione della pagina aperta nel lettore |
| `project: send to agent` | Manda a un agente il testo selezionato, o quello negli appunti |
| `project: new agent conversation` | Apre una conversazione nuova con il contesto del progetto |
| `project: sync skills` | Aggiorna le skills nelle cartelle degli agenti |
| `project: reload plugins` | Rilegge i plugin del file di progetto |
| `auto update: check` | Controlla subito se c'è una versione nuova |
| `zed: open settings file` | Apre il file delle impostazioni |

## 18. Licenza

SpecWeave è un fork di [Zed](https://github.com/zed-industries/zed) ed è distribuito sotto GPL-3.0-or-later. Il codice che scrivi con SpecWeave non eredita la licenza dell'editor. Componenti di terzi e licenze: [README](../../README.it.md#componenti-di-terzi).
