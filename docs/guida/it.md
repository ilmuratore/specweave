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
10. [Traduzione accanto all'originale](#10-traduzione-accanto-alloriginale)
11. [Aggiornamenti](#11-aggiornamenti)
12. [Cartelle, log e privacy](#12-cartelle-log-e-privacy)
13. [Problemi frequenti](#13-problemi-frequenti)
14. [Riepilogo dei comandi](#14-riepilogo-dei-comandi)
15. [Licenza](#15-licenza)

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

**Disinstallare:** vai in **Impostazioni → App → App installate → SpecWeave → Disinstalla**. Impostazioni, indice e modelli restano nelle cartelle della sezione 12: se vuoi, cancellali a mano.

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

**Aggiornamenti:** con il `.tar.gz` SpecWeave si aggiorna da solo, come su Windows. Con `.deb` e `.rpm` i file appartengono al sistema: per aggiornare scarica e installa il pacchetto nuovo con lo stesso comando (sezione 11).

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
- **Translate**: chiede a un agente di tradurre la pagina (sezione 10). Lo stesso menu c'è anche con il tasto destro sulla pagina.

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
| `schema` | Versione del formato, oggi sempre `1` |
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

## 10. Traduzione accanto all'originale

Molti manuali esistono solo in inglese. SpecWeave può chiedere a un agente di tradurre una pagina, **senza mai sostituire l'originale**.

**Come si usa:** nel lettore PDF premi **Translate** (o il tasto destro sulla pagina) e scegli la lingua: inglese, tedesco, francese, spagnolo o italiano. La richiesta va all'agente che scegli, con le regole di traduzione già incluse.

**Le regole che l'agente segue:**

- la traduzione sta **accanto** al testo originale, paragrafo per paragrafo;
- nelle tabelle aggiunge una colonna tradotta, senza toccare le colonne originali;
- **non traduce** nomi di registri, campi, bit, valori, unità di misura e identificatori;
- le parole normative **MUST, SHOULD, MAY** e **reserved** restano in inglese, con la traduzione fra parentesi;
- per il codice fa sempre fede l'originale.

Anche nelle conversazioni normali in un'altra lingua, gli agenti citano il testo originale e mettono la traduzione accanto.

## 11. Aggiornamenti

SpecWeave si aggiorna dalle release pubblicate su GitHub ([ilmuratore/specweave](https://github.com/ilmuratore/specweave/releases)), mai dai server di Zed.

- L'aggiornamento automatico è **acceso** di serie: ogni tanto SpecWeave controlla se c'è una versione nuova e la scarica in sottofondo.
- Il comando `auto update: check` controlla subito.
- La versione nuova si installa **al riavvio** di SpecWeave.
- Per spegnerlo, scrivi `"auto_update": false` nelle impostazioni.
- **Linux con `.deb` o `.rpm`:** l'aggiornamento automatico è spento, perché i file appartengono al sistema. `auto update: check` spiega dove trovare la versione nuova: scarica il pacchetto dalla release e installalo con lo stesso comando della prima volta.

Le note di ogni versione sono nella pagina della release.

## 12. Cartelle, log e privacy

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

## 13. Problemi frequenti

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

**Qualcosa non va e non capisci perché.**
Guarda il log (sezione 12). Se è un errore di SpecWeave, apri una [segnalazione](https://github.com/ilmuratore/specweave/issues) e allega le righe del log. Per le vulnerabilità, invece, usa la [segnalazione privata](https://github.com/ilmuratore/specweave/security).

## 14. Riepilogo dei comandi

Sono tutti nella palette dei comandi (`Ctrl+Shift+P`).

| Comando | Cosa fa |
|---|---|
| `docs: toggle focus` | Apre o chiude il pannello della biblioteca |
| `docs: set library` | Sceglie la cartella della biblioteca |
| `docs: reindex` | Aggiorna l'indice a mano |
| `docs: cancel indexing` | Ferma l'indicizzazione, che la volta dopo riprende da lì |
| `docs: download models` | Scarica i modelli locali (circa 1,3 GB) |
| `docs: copy agent prompt` | Copia le regole d'uso della biblioteca per gli agenti |
| `docs: copy citation` | Copia la citazione della pagina aperta nel lettore |
| `project: send to agent` | Manda a un agente il testo selezionato, o quello negli appunti |
| `project: new agent conversation` | Apre una conversazione nuova con il contesto del progetto |
| `project: sync skills` | Aggiorna le skills nelle cartelle degli agenti |
| `auto update: check` | Controlla subito se c'è una versione nuova |
| `zed: open settings file` | Apre il file delle impostazioni |

## 15. Licenza

SpecWeave è un fork di [Zed](https://github.com/zed-industries/zed) ed è distribuito sotto GPL-3.0-or-later. Il codice che scrivi con SpecWeave non eredita la licenza dell'editor. Componenti di terzi e licenze: [README](../../README.it.md#componenti-di-terzi).
