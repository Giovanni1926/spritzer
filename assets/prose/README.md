# Lessico dell'analisi della prosa

Verbi, nomi e aggettivi italiani con le loro forme, compressi con gzip e inclusi nell'eseguibile da
`src/entity/prompt/prose/lexicon.rs`: forme base e paradigmi, da cui si risale da una forma alla sua
base. Il formato è descritto in `scripts/build-prose-data.py`, che li genera.

| File | Contenuto |
|---|---|
| `it-verbs.gz` | 6.066 verbi, 177 paradigmi |
| `it-nouns.gz` | 17.166 nomi, 122 paradigmi |
| `it-adjectives.gz` | 8.796 aggettivi, 28 paradigmi |

Ricavati da [Morph-it!](https://docs.sslmit.unibo.it/doku.php?id=resources:morph-it) 0.48 di Marco
Baroni ed Eros Zanchetta, Copyright (C) 2004-2007, con doppia licenza: CC BY-SA 2.0 oppure LGPL
(versione 2 o successiva). I file di questa
cartella ne sono un'opera derivata e valgono le stesse licenze: sono dati separati, aggregati a
Spritzer, e non cambiano la licenza del codice.

Per rigenerarli, con il file `morph-it_048.txt` scaricato dal sito:

```
python -I scripts/build-prose-data.py morph-it_048.txt
```
