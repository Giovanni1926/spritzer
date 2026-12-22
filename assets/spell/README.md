# Dizionario inglese del controllo ortografico

Dizionario Hunspell ricavato da [SCOWL](http://wordlist.aspell.net/), compresso con gzip e incluso
nell'eseguibile da `src/boundary/system/spell.rs`. L'italiano non sta qui: lo controlla il
correttore di Windows.

| File | Origine |
|---|---|
| `en.dic.gz` | `en_US` dei pacchetti npm `dictionary-en` 4.0.0, più le 1.330 voci che ci sono solo in `en_GB` (`dictionary-en-gb` 3.0.0): valgono tutte e due le grafie |
| `en.aff.gz` | regole di `en_US` (uguali a quelle di `en_GB`) |

Licenza in [LICENSE](LICENSE) (MIT e BSD, uso e copia liberi con l'avviso).

Il dizionario italiano di LibreOffice non è incluso perché è GPL-3.
