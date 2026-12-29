# Passo 6 — Driver e `torven-refs`

Stato: **approvato** il 2026-12-29 (decisioni D-6.1–D-6.13). Cinque lotti: 6a–6e; nessuno avviato. Le domande per il maintainer in fondo restano aperte e non bloccano 6a–6c.

## Obiettivo

SpecWeave diventa l'ambiente in cui si studiano, si specificano e si scrivono i driver di Torven. A fianco della biblioteca `torven-docs` (manuali, specifiche ed errate dei vendor) si aggiunge `torven-refs`: il codice sorgente di altri sistemi che già pilotano gli stessi dispositivi. L'agente lo cerca e lo cita come cita i manuali; chi scrive il driver di Torven però non vede mai il codice con licenza copyleft, ma solo una specifica funzionale scritta da un altro ruolo (flusso *clean room*).

SpecWeave resta generico: biblioteche, classi di licenza e ruoli si descrivono nel catalogo e nel file di progetto; nel codice di SpecWeave non c'è niente di Torven.

Il passo prepara SpecWeave prima che Torven inizi i driver: 6a–6c servono già per studiare IOMMU e PCIe, 6d si prova sul primo driver, 6e arriva quando Torven ha il framework dei driver.

## Cosa serve in SpecWeave, per famiglia di dispositivi

Questa sezione è un inventario: per ogni famiglia di dispositivi elenca le specifiche da avere in `torven-docs`, il codice di riferimento da mettere in `torven-refs` e gli strumenti che SpecWeave deve offrire. Non fissa l'ordine in cui Torven scrive i driver: quello sta nelle ADR di Torven, oggi in revisione, e può cambiare senza toccare questo elenco. La colonna «Serve per» dice soltanto a quale lavoro di Torven il materiale è utile, così si sa cosa caricare prima.

### Bus e piattaforma

I bus sono la base di tutto il resto, quindi il loro materiale serve per primo:

- **PCI Express**: in Torven la gestione del bus (config space ECAM, BAR, MSI/MSI-X, gruppi IOMMU, revoca) è del kernel, non di un driver Ring 3. Serve comunque il materiale completo, perché ogni driver di un dispositivo PCIe (xHCI, NVMe, rete, audio) ci si appoggia.
- **USB**: è il driver più grande e si studia in tre strati distinti, ognuno con il suo materiale:
  1. **controller xHCI**: anelli di comandi, eventi e trasferimenti, contesti, porte, MSI-X, DMA;
  2. **USB core**: enumerazione, descrittori, configurazioni, **hub** (anche quelli interni ai portatili), alimentazione delle porte;
  3. **driver di classe**: HID, mass storage, rete, audio e le altre; ognuno è un driver a sé, sopra 1 e 2. Da qui viene la «marea di dispositivi»: ogni classe in più ne apre a decine.

### Inventario

Licenze indicate per progetto: vanno verificate per file. «Permissivo» e «copyleft» sono le classi del lotto 6a.

| Famiglia | Specifiche (`torven-docs`) | Codice permissivo | Codice copyleft (solo analista) | Serve per |
|---|---|---|---|---|
| ACPI, PCIe, IOMMU, MSI | ACPI (UEFI Forum), VT-d (Intel), AMD IOMMU, PCI Firmware e PCIe Base (PCI-SIG, riservate ai membri: da verificare) | FreeBSD (`sys/dev/pci`, `sys/x86/iommu`, `sys/amd64/vmm/amd`), EDK2 (`PciBusDxe`), Redox (`pcid`), ACPICA (licenza doppia, da verificare) | Linux (`drivers/pci`, `drivers/iommu`, `drivers/acpi`), QEMU (`hw/i386/intel_iommu.c`, `amd_iommu.c`) | Device manager, IOMMU e interrupt remapping |
| virtio (blk, net, input, rng) | Virtio 1.x (OASIS) | `virtio-drivers` di rcore-os (MIT, Rust), FreeBSD, EDK2 (`VirtioBlkDxe`), Redox | Linux (`drivers/virtio`, `virtio_blk`, `virtio_net`), QEMU (`hw/virtio`) | Pilota del framework e dispositivi in QEMU |
| USB: xHCI | xHCI (Intel), USB 2.0 e 3.2 (USB-IF) | EDK2 (`XhciDxe`), Haiku (MIT), Redox (`xhcid`), FreeBSD (`dev/usb/controller/xhci.c`), OpenBSD, crate `xhci` (Rust, da valutare) | Linux (`drivers/usb/host/xhci*`), U-Boot, SeaBIOS, QEMU (`hw/usb/hcd-xhci.c`) | Primo driver su hardware reale |
| USB: core e hub | USB 2.0 e 3.2 (capitoli 9 e 10/11) | EDK2 (`UsbBusDxe`), Haiku, Redox, FreeBSD, OpenBSD | Linux (`drivers/usb/core`) | Ogni dispositivo USB |
| USB: HID | HID 1.11 e HID Usage Tables (USB-IF) | EDK2 (`UsbKbDxe`, `UsbMouseDxe`), Redox (`usbhidd`), FreeBSD (`ukbd`, `ums`, `hid`), OpenBSD | Linux (`drivers/hid`) | Tastiera e mouse; prima il boot protocol, poi il report descriptor completo |
| USB: mass storage | USB Mass Storage BOT e UAS (USB-IF), comandi SCSI (bozze T10) | EDK2 (`UsbMassStorageDxe`), FreeBSD (`umass`), Haiku | Linux (`drivers/usb/storage`) | Chiavette e dischi USB |
| USB: altre classi | CDC ECM/NCM, Audio (USB-IF) | FreeBSD, OpenBSD | Linux | Rete e audio via USB |
| Storage | NVMe Base e PCIe Transport (NVM Express), AHCI (Intel), ATA/ACS (bozze T13), GPT (UEFI), FAT (Microsoft) | EDK2 (`NvmExpressDxe`, `AtaAtapiPassThru`, `FatPkg`), FreeBSD (`nvme`, `ahci`), Redox (`nvmed`, `ahcid`) | Linux (`drivers/nvme`, `drivers/ata`, `fs/fat`) | Disco di avvio e storage |
| Input interni dei portatili | i8042 (nessuna specifica moderna, solo documentazione IBM e dei chipset), HID over I2C (Microsoft), controller I2C e GPIO di AMD e Intel | FreeBSD (`atkbdc`, `iichid`), OpenBSD (`pckbc`, `ihidev`) | Linux (`drivers/input/serio`, `drivers/hid/i2c-hid`, `drivers/i2c/busses`, `drivers/pinctrl`) | Tastiera interna (spesso PS/2 tramite l'embedded controller) e touchpad (spesso I2C-HID, che richiede anche ACPI) |
| Rete cablata | Datasheet Intel (82574, I210, I219), Realtek (datasheet in genere non pubblici) | FreeBSD (`em`, `igc`, `re`), OpenBSD | Linux (`e1000e`, `igc`, `r8169`) | Schede di rete reali |
| Audio | HDA (Intel) | FreeBSD (`snd_hda`), OpenBSD (`azalia`) | Linux (`sound/pci/hda`) | Audio |
| Seriale e debug | UART 16550 (datasheet TI), xHCI Debug Capability (specifica xHCI), CDC ACM (USB-IF), note applicative FTDI e WCH (CH340) | FreeBSD (`uart`, `ucom`, `umodem`, `uftdi`, `uchcom`), OpenBSD | Linux (`drivers/tty/serial/8250`, `drivers/usb/serial`, `drivers/usb/early/xhci-dbc.c`), QEMU | Console e log sul banco quando manca la COM1, come sui portatili |
| Energia ed embedded controller | ACPI (capitoli EC, batteria, coperchio, pulsanti, termica), Smart Battery (SBS-IF) | ACPICA (licenza doppia, da verificare), FreeBSD (`acpi_ec`, `acpi_cmbat`, `acpi_lid`, `acpi_button`), OpenBSD (`acpiec`, `acpibat`) | Linux (`drivers/acpi/ec.c`, `battery.c`, `drivers/platform/x86` con i driver dei produttori come `hp-wmi`) | Portatili: batteria, coperchio, pulsanti, ventole; dipende dall'interprete AML |
| Sicurezza | TCG TPM 2.0 Library e PC Client Platform TPM Profile (interfacce TIS e CRB), Intel SDM e AMD APM per RDRAND e RDSEED; per AMD CCP e PSP la documentazione pubblica è scarsa | EDK2 (`SecurityPkg/Tcg`), FreeBSD (`dev/tpm`), tpm2-tss (BSD-2-Clause) | Linux (`drivers/char/tpm`, `drivers/crypto/ccp`) | Measured boot e TPM, generatori di numeri casuali; RDRAND è un'istruzione, non un driver |
| Sensori, I2C e SMBus | I2C (NXP UM10204), SMBus (SBS-IF), HID Sensor Usage Tables (USB-IF), manuali AMD (PPR) e Intel per i controller SMBus e I2C; nessuna specifica pubblica dell'AMD Sensor Fusion Hub | FreeBSD (`iicbus`, `ichsmb`, `intsmb`, `amdsmb`, `ig4`), OpenBSD (`piixpm`, `dwiic`) | Linux (`drivers/i2c/busses`, `drivers/hwmon`, `drivers/iio`, `drivers/hid/amd-sfh-hid`) | Temperature, accelerometro, luce ambiente; il controller I2C serve anche al touchpad |
| Thunderbolt e USB4 | USB4 (USB-IF); Thunderbolt 3 solo in parte pubblico | FreeBSD (`dev/thunderbolt`, supporto recente: da verificare) | Linux (`drivers/thunderbolt`) | Dock e periferiche esterne; il tunnel PCIe richiede hotplug PCIe e IOMMU, perché un dispositivo esterno può fare DMA |
| Bluetooth | Bluetooth Core (Bluetooth SIG), profili HID e HID over GATT | Zephyr (Apache-2.0, stack host), Apache NimBLE (Apache-2.0, solo BLE), FreeBSD (`netgraph/bluetooth`) | Linux (`drivers/bluetooth`, `net/bluetooth`), BlueZ | Tastiere e mouse Bluetooth; i controller richiedono firmware dei produttori (Intel, Realtek, MediaTek) |
| Webcam e lettori SD | USB Video Class 1.5 (USB-IF), SD Host Controller Simplified Specification (SD Association), eMMC (JEDEC) | EDK2 (`SdMmcPciHcDxe`), FreeBSD (`sdhci`, `mmc`, `rtsx`), OpenBSD (`uvideo`, `sdhc`, `rtsx`) | Linux (`drivers/media/usb/uvc`, `drivers/mmc`, `drivers/misc/cardreader`) | Webcam USB e lettori di schede; sui portatili il lettore è spesso Realtek (`rtsx`) invece di SDHCI |
| GPU e display | UEFI GOP, EDID e DisplayID (VESA, da verificare cosa è libero), manuali Intel Graphics (PRM, pubblici), documentazione AMD (ISA pubblica, registri solo in parte); DisplayPort e HDMI riservate ai membri | EDK2 (GOP), Haiku (`radeon_hd`, `intel_extreme`, MIT), Mesa (MIT, lato utente); in Linux molti file di `drm/amd` e `drm/i915` sono MIT | Linux (il resto di `drivers/gpu/drm`) | Prima il framebuffer GOP, poi uscite video ed EDID; l'accelerazione delle GPU vere è un lavoro a parte, molto più avanti |
| Wi-Fi | — | FreeBSD e OpenBSD (`iwm`, `iwx`) | Linux | Molto più avanti: firmware proprietari e codice enorme |

Due dati di riferimento servono a tutte le famiglie: gli elenchi degli ID dei vendor e dei dispositivi (`pci.ids` e `usb.ids`, licenza doppia da verificare), per dare un nome agli ID letti dall'hardware, e i modelli dei dispositivi di QEMU, per sapere cosa si aspetta l'emulatore in cui si prova ogni driver.

### Inventario dell'hardware vero

Il materiale da caricare dipende dai dispositivi che ci sono davvero sui banchi. SpecWeave dovrebbe quindi importare l'inventario di una macchina, preso da una chiavetta Linux live senza toccare il disco (`lspci -nnk`, `lsusb -tv`, `cat /proc/bus/input/devices`), e collegare ogni ID alle specifiche e al codice di riferimento in biblioteca. Così si vede subito cosa manca: per il banco HP 15-fc1009nlx (Ryzen 5 7520U), per esempio, se tastiera e touchpad interni sono PS/2 e I2C-HID invece che USB.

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
| D-6.10 | Contenuto di `torven-refs` | L'inventario per famiglia di questo documento; si carica prima il materiale di bus e piattaforma (ACPI, PCIe, IOMMU), virtio e USB, poi le altre famiglie quando servono. L'elenco non dipende dall'ordine dei driver deciso in Torven |
| D-6.11 | Ordine dei lotti | 6a, 6b e 6c insieme, poi 6d provato sul primo driver, 6e quando Torven ha il framework dei driver |
| D-6.12 | Regole in Torven | Clean room e divieto di aprire `torven-refs` fuori da SpecWeave per chi implementa: proposta da portare al revisore di Torven insieme a OD-024, dopo K5-MP come le altre modifiche a Torven (SW-D24) |
| D-6.13 | Inventario dell'hardware | SpecWeave importa `lspci`, `lsusb` e i dispositivi di input di una macchina e collega gli ID a specifiche e codice di riferimento, segnalando cosa manca |

## Domande per il maintainer

- L'inventario per famiglia è completo, dopo l'aggiunta di seriale e debug, energia ed embedded controller, sicurezza, sensori, Thunderbolt e USB4, Bluetooth, webcam e lettori SD, GPU e display?
- Le specifiche PCI-SIG (PCIe Base, PCI Firmware): sono disponibili per la biblioteca, oppure ci si affida a specifiche pubbliche e codice di riferimento?
- L'inventario del banco HP da Linux live si fa subito, così il materiale degli input interni entra in `torven-refs` solo se serve?
