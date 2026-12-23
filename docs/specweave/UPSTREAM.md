# Integrare gli aggiornamenti di Zed

`upstream` è `https://github.com/zed-industries/zed`. Gli aggiornamenti si integrano con un merge, mai con un rebase della storia pubblicata.

```text
git fetch upstream
git switch -c upstream/merge-AAAA-MM-GG main
git merge upstream/main
```

Si risolvono i conflitti, si verifica la build e si apre una PR verso `main`. I punti in cui SpecWeave modifica file di Zed, e quindi dove possono comparire conflitti, sono elencati nel [TRACKER](TRACKER.md#file-di-zed-modificati).
