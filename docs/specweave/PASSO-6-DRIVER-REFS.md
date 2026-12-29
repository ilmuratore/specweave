# Passo 6 — Driver e `torven-refs`

Stato: **proposta**, da approvare (decisioni D-6.1–D-6.12). Cinque lotti: 6a–6e.

## Obiettivo

SpecWeave diventa l'ambiente in cui si studiano, si specificano e si scrivono i driver di Torven. A fianco della biblioteca `torven-docs` (manuali, specifiche ed errate dei vendor) si aggiunge `torven-refs`: il codice sorgente di altri sistemi che già pilotano gli stessi dispositivi. L'agente lo cerca e lo cita come cita i manuali; chi scrive il driver di Torven però non vede mai il codice con licenza copyleft, ma solo una specifica funzionale scritta da un altro ruolo (flusso *clean room*).

SpecWeave resta generico: biblioteche, classi di licenza e ruoli si descrivono nel catalogo e nel file di progetto; nel codice di SpecWeave non c'è niente di Torven.

Il framework dei driver Ring 3 di Torven arriva dopo K5-MP, la revisione di consolidamento e S3 IOMMU ([ADR-9101](https://github.com/ilmuratore/torven/blob/main/docs/adr/ADR-9101-sequenza-milestone.md#decisione)). Questo passo prepara SpecWeave prima: 6a–6c servono già per studiare S3 (codice IOMMU di riferimento), 6d si prova sul pilota virtio-blk, 6e arriva con il framework.

## Quali dispositivi, in che ordine

L'ordine dei driver lo decide Torven, non SpecWeave: la sequenza è in ADR-9101 e ADR-9102 e questo passo non la cambia. Serve qui per scegliere quali progetti entrano per primi in `torven-refs`.

### I bus vengono prima, ma non sono tutti driver Ring 3

- **PCI Express** in Torven non è un driver: config space (ECAM), BAR, MSI/MSI-X, gruppi IOMMU e revoca sono del kernel ([ADR-6101](https://github.com/ilmuratore/torven/blob/main/docs/adr/ADR-6101-dispositivi-iommu-interrupt-remapping.md#decisione), [ADR-6201](https://github.com/ilmuratore/torven/blob/main/docs/adr/ADR-6201-driver-ring3-revoca-recupero.md#decisione) punto 3). L'enumerazione ECAM esiste già; S3 aggiunge IOMMU (VT-d, AMD-Vi), interrupt remapping e gruppi. Quindi sì, PCIe ha la priorità assoluta, perché ogni driver Ring 3 di un dispositivo PCIe (xHCI, NVMe, rete, audio) passa da lì; ma il lavoro è nel kernel, e per SpecWeave significa riferimenti su enumerazione, ACS, alias dei requester e quirk.
- **USB** è il primo grande driver Ring 3 per hardware reale (ADR-9102 punto 2, in K5.3): controller xHCI e classe HID. È davvero il più grosso, perché sono tre strati distinti:
  1. **controller xHCI**: anelli di comandi, eventi e trasferimenti, contesti di slot ed endpoint, porte, MSI-X, DMA;
  2. **USB core**: enumerazione, descrittori, indirizzamento, configurazioni, **hub** (anche quelli interni ai portatili), alimentazione delle porte;
  3. **driver di classe**: ognuno è un driver a sé. La «marea di dispositivi» c'è, ma arriva una classe alla volta, sopra 1 e 2.

### Proposta di priorità

| Livello | Dispositivo | Perché | In Torven | Prima in QEMU con |
|---|---|---|---|---|
| 0 | PCIe, IOMMU, MSI/MSI-X (kernel) | Base di tutti i driver PCIe | S3 | `intel-iommu`, `amd-iommu` |
| 1 | virtio-blk (pilota) | Prova del framework: DMA, revoca, recupero | Framework Ring 3 | `virtio-blk-pci` |
| 2 | xHCI + USB core + hub + **HID boot protocol** (tastiera, mouse) | Requisito dell'alpha: senza tastiera niente shell | K5.3 | `qemu-xhci`, `usb-kbd`, `usb-mouse`, `usb-hub` |
| 2 | virtio-input | Input in QEMU, stesso contratto TTY/input | K5.3 | `virtio-keyboard-pci` |
| 3 | HID con report descriptor completo | Tastiere e mouse reali che non usano il boot protocol, tasti multimediali | Dopo K5.3 | `usb-tablet` |
| 3 | NVMe | Disco di avvio reale (ADR-6201 punto 15) | K5.2 | `nvme` |
| 4 | USB mass storage (BOT, poi UAS) | Chiavette e dischi USB: serve lo storage di K5.2 | Dopo il framework completo (ADR-9102 punto 3) | `usb-storage`, `usb-uas` |
| 4 | virtio-net, poi schede reali (Realtek, Intel) | Rete | K5.4; schede reali senza collocazione (ADR-9102 punto 8) | `virtio-net-pci`, `e1000e` |
| 5 | Tastiera e touchpad interni del portatile | Spesso non sono USB: i8042 (PS/2) per la tastiera, I2C-HID per il touchpad, che richiede controller I2C, GPIO e ACPI (OD-026) | Da collocare | — |
| 5 | AHCI (SATA), audio HDA, USB audio e CDC rete | Utili, non bloccanti | Da collocare | `ahci`, `intel-hda` |
| — | Wi-Fi, GPU oltre il framebuffer GOP | Firmware proprietari e codice enorme | Dopo l'alpha | — |

Va verificato sul banco HP 15-fc1009nlx (Ryzen 5 7520U) prima di fissare il livello 5. Su molti portatili la tastiera interna è PS/2 tramite l'embedded controller e il touchpad è I2C-HID, quindi una tastiera USB esterna funzionerebbe con il livello 2 e quella interna no. L'inventario si fa da una chiavetta Linux live, senza toccare il disco: `lspci -nnk`, `lsusb -t`, `cat /proc/bus/input/devices`.

### Come trovano posto in `torven-refs`

Per ogni dispositivo servono tre tipi di fonte:

- **specifica** in `torven-docs` (come oggi): virtio (OASIS), xHCI (Intel), USB 2.0 e 3.2, HID e HID Usage Tables, USB Mass Storage BOT, NVMe, AHCI, HDA, VT-d (Intel), AMD IOMMU. Le specifiche PCI Express di PCI-SIG sono riservate ai membri: va verificato cosa si può tenere in biblioteca;
- **codice permissivo** in `torven-refs`, leggibile anche da chi implementa: EDK2 (BSD-2-Clause-Patent: `XhciDxe`, `UsbBusDxe`, `UsbKbDxe`, `UsbMassStorageDxe`, `NvmExpressDxe`), FreeBSD (BSD), OpenBSD (ISC e BSD), Haiku (MIT), Redox (MIT: `xhcid`, `usbhidd`, `nvmed`), Fuchsia (BSD e MIT);
- **codice copyleft** in `torven-refs`, leggibile solo dall'analista: Linux (GPL-2.0), U-Boot (GPL-2.0), SeaBIOS (LGPL-3.0), QEMU (GPL-2.0, utile per sapere cosa si aspetta l'emulatore).

Le licenze si verificano per file, non solo per progetto: FreeBSD e Linux contengono file con licenze diverse da quella principale.

## Lotto 6a — biblioteca `torven-refs`

Un repository a parte, come `torven-docs`, con un catalogo `catalog.json` e i sorgenti come sottomoduli o copie fissate. Ogni voce dichiara:

```json
{
  "id": "edk2-xhci",
  "project": "EDK2",
  "url": "https://github.com/tianocore/edk2",
  "commit": "<40 cifre>",
  "paths": ["MdeModulePkg/Bus/Pci/XhciDxe"],
  "license": "BSD-2-Clause-Patent",
  "class": "permissive",
  "devices": ["xhci"]
}
```

- `class` vale `permissive` o `copyleft` ed è il dato che usano i ruoli (6c). Una voce senza `class`, o con una licenza che SpecWeave non riconosce, non si indicizza.
- Si scaricano solo i percorsi elencati in `paths` (sparse checkout), per non indicizzare interi kernel.
- Uno script, come `sync_torven.py`, aggiorna la copia al commit del catalogo e rifiuta modifiche locali. Ogni voce ha il suo `LICENSE` accanto.

## Lotto 6b — indice e ricerca del codice

- **Più biblioteche** (emenda D-2.4): le impostazioni elencano più biblioteche per nome; il file di progetto dice quali usa il progetto. Ogni biblioteca ha il suo indice.
- **Codice sorgente** come nuovo tipo di documento, accanto a PDF e Markdown: C, header, Rust e assembly. Il codice si divide per funzione, struttura e macro con tree-sitter, che Zed ha già, invece che per pagina o paragrafo. FTS5 indicizza gli identificatori (spezzati su `_` e sulle maiuscole) e il testo; gli embedding del passo 3c restano facoltativi per il codice.
- **Strumenti** per l'agente e per il server MCP: `refs_search` (ricerca per testo, identificatore o dispositivo) e `refs_read` (un intervallo di righe con il contesto della funzione). Le citazioni hanno la forma `id@commit:percorso:righe`, con il commit di 40 cifre, così restano valide quando la biblioteca si aggiorna.
- **Rimandi**: dal codice di Torven, un nome di registro o di campo porta alla sezione della specifica in `torven-docs` e alle funzioni corrispondenti in `torven-refs` permessi al ruolo.

## Lotto 6c — biblioteche consentite per ruolo

Il file di progetto dice cosa può leggere ogni ruolo:

```yaml
libraries: [torven-docs, torven-refs]
roles:
  analyst:
    agent: claude-acp
    libraries: [torven-docs, torven-refs]
  reviewer:
    agent: claude-acp
    libraries: [torven-docs, torven-refs]
  implementer:
    agent: codex-acp
    libraries: [torven-docs, torven-refs:permissive]
```

- `torven-refs:permissive` limita la biblioteca alle voci con `class: permissive`. Un ruolo senza `libraries` vede solo `torven-docs`, come oggi: nessun ruolo esistente riceve il codice copyleft senza una scelta esplicita.
- SpecWeave applica il limite dentro il motore: il server MCP avviato per un ruolo apre solo gli indici consentiti, e `refs_search` non restituisce né nomina le voci escluse. Non basta un'istruzione nel prompt, perché un agente può ignorarla.
- La conversazione dell'analista non si inoltra con «Invia a…» a un ruolo con meno biblioteche: passa solo il documento di specifica (6d), dopo la sua revisione.
- Resta un limite: SpecWeave non impedisce all'agente di leggere file fuori dalla biblioteca con i suoi strumenti di sistema (terminale, lettura di file). Il clone di `torven-refs` va tenuto fuori dalle cartelle che l'implementer apre, e le regole operative di Torven devono vietarlo.

## Lotto 6d — flusso clean room (skill `torven-driver-cleanroom`)

1. **Analista** («stanza sporca»): legge specifiche e codice di riferimento, anche copyleft, e scrive una **specifica funzionale** del dispositivo in `torven-docs/specifiche/<dispositivo>.md`: sequenze di inizializzazione e arresto, stati, errori e recupero, quirk con l'hardware a cui si riferiscono. Ogni punto cita la specifica del vendor dove possibile; dove una scelta viene solo dal codice di riferimento, la specifica lo dice e descrive il comportamento, senza codice, nomi interni, commenti o struttura delle funzioni.
2. **Revisione della specifica**, da un ruolo diverso dall'analista: nessun frammento di codice, nessuna espressione copiata dal codice copyleft, ogni quirk motivato.
3. **Implementer** («stanza pulita»): scrive il driver dalla specifica, dalle specifiche dei vendor e dal solo codice permissivo.
4. **Controllo di contaminazione** in SpecWeave: un confronto fra il driver e le voci copyleft dello stesso dispositivo (sequenze di token normalizzate, identificatori rari, commenti) che produce un rapporto per il revisore. Un risultato pulito non prova l'assenza di copia, un risultato sospetto si guarda a mano.
5. **Provenienza**: la specifica e il rapporto riportano gli id e i commit delle voci lette; la PR del driver li cita.

Il clean room riduce il rischio, non lo elimina, e non è un parere legale. La regola va ratificata in Torven insieme a OD-024 (riuso e fork di codice di terzi, oggi proposta), che decide anche quando si copia codice permissivo con la sua licenza invece di riscriverlo.

## Lotto 6e — strumenti per i driver

In parte coincide con il passo 5 (strumenti di Torven), che resta in attesa: si fa quando il framework Ring 3 esiste.

- **Modello di crate driver** sopra `driver-api`, con test host e la voce `covers` nel documento di sottosistema.
- **Avvio in QEMU** con il dispositivo giusto, come task di Zed: `virtio-blk-pci`, `qemu-xhci` con tastiera, mouse e hub, `nvme`, IOMMU emulata.
- **Pannello del seriale** con i marker `TORVEN:` evidenziati e i fallimenti collegati al gate che li produce.
- **Costanti dei registri** dalle tabelle delle specifiche (`docs_extract`), ognuna con la sua citazione, da rivedere prima di entrare nel codice.

## Test

- 6a: catalogo valido e invalido (licenza mancante o sconosciuta, commit non di 40 cifre, percorso fuori dalla voce); aggiornamento a un nuovo commit.
- 6b: divisione per funzione su fixture C e Rust piccole nel repository; ricerca di identificatori spezzati; citazione con commit e righe.
- 6c: un ruolo con `torven-refs:permissive` non trova, non legge e non vede nominata una voce copyleft, né con `refs_search` né con `refs_read` né dal server MCP; un ruolo senza `libraries` vede solo la biblioteca principale.
- 6d: il controllo di contaminazione segnala una copia diretta e una copia con nomi cambiati di una fixture, e non segnala un'implementazione indipendente della stessa fixture.
- Prova su Windows e Linux: indicizzazione di EDK2 `XhciDxe` e di Redox `xhcid`, ricerca di un registro xHCI con citazione della specifica e del codice.

## Decisioni

| ID | Questione | Proposta |
|---|---|---|
| D-6.1 | Sede di `torven-refs` | Repository a parte, come `torven-docs`, con catalogo e sorgenti fissati al commit |
| D-6.2 | Classi di licenza | Due classi, `permissive` e `copyleft`, dichiarate per voce; licenza verificata per file; voce senza classe non indicizzata |
| D-6.3 | Più biblioteche | Emenda D-2.4: più biblioteche per nome nelle impostazioni, il file di progetto elenca quelle del progetto |
| D-6.4 | Codice nell'indice | Nuovo tipo di documento, diviso per funzione con tree-sitter; embedding facoltativi |
| D-6.5 | Strumenti | `refs_search` e `refs_read`; citazione `id@commit:percorso:righe` |
| D-6.6 | Accesso per ruolo | Campo `libraries` per ruolo nel file di progetto (schema 2, lo schema 1 resta valido); limite applicato dal motore e dal server MCP, non dal prompt |
| D-6.7 | Nuovo ruolo | `analyst` per la stanza sporca, distinto da chi implementa; chi rivede la specifica non è l'analista |
| D-6.8 | Specifiche funzionali | In `torven-docs/specifiche/`, con citazioni e provenienza; passano di ruolo solo dopo la revisione |
| D-6.9 | Controllo di contaminazione | Rapporto per il revisore, mai un via libera automatico |
| D-6.10 | Primi progetti in `torven-refs` | Per S3: codice IOMMU di FreeBSD, Redox e Linux; per il pilota: virtio-blk di EDK2, FreeBSD, Redox e Linux; per K5.3: xHCI, hub e HID di EDK2, Haiku, Redox, FreeBSD e Linux |
| D-6.11 | Ordine dei lotti | 6a, 6b e 6c insieme (servono già per S3), poi 6d provato sul pilota virtio-blk, 6e con il framework Ring 3 |
| D-6.12 | Regole in Torven | Clean room e divieto di aprire `torven-refs` fuori da SpecWeave per chi implementa: proposta da portare al revisore di Torven insieme a OD-024, dopo K5-MP come le altre modifiche a Torven (SW-D24) |

## Domande per il maintainer

- La priorità dei dispositivi qui sopra va bene come ordine di ingresso in `torven-refs`? I livelli 0–2 ricalcano ADR-9101 e ADR-9102; dal 3 in poi è una proposta.
- Tastiera e touchpad interni del banco HP: si fa l'inventario da Linux live prima di decidere il livello 5?
- Le specifiche PCI-SIG: sono disponibili per la biblioteca, oppure ci si affida a specifiche pubbliche e codice di riferimento?
