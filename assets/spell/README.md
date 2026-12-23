# Dizionari del controllo ortografico

Dizionari Hunspell italiano e inglese, compressi con gzip e inclusi nell'eseguibile da
`src/boundary/system/spell.rs`.

## Italiano (GPL-3.0)

| File | Origine | SHA-256 del file non compresso |
|---|---|---|
| `it.aff.gz` | `it_IT/it_IT.aff` di [LibreOffice/dictionaries](https://github.com/LibreOffice/dictionaries), commit `b871dff9e73eefc187b2c979803c619ceccaed3a` (2024-10-08) | `951afaa19272f13555b8823e8bcf9ccf78f8fe1a07835bdfb912ab3e4d537c2b` |
| `it.dic.gz` | `it_IT/it_IT.dic`, stesso commit (versione 5.1.1 del 07/11/2022) | `bae1e3501dcd2a923669592493b3fde6c02aae7c7aab83bf5e5b49077e73dd64` |

I file sono quelli originali, senza modifiche (solo compressi con `gzip -9 -n`): `.aff` e `.dic`
sono essi stessi il sorgente del dizionario. Copyright, avvisi e testo completo della GNU GPL 3 in
[README_it_IT.txt](README_it_IT.txt); autori della versione da cui deriva in
[AUTHORS_it_IT.txt](AUTHORS_it_IT.txt). Il dizionario è un file di dati separato, aggregato a
Spritzer: non cambia la licenza del codice di Spritzer.

Scartato il pacchetto npm `dictionary-it` 2.0.0: è la versione 5.0 del 2016, più vecchia.

## Inglese (MIT e BSD)

Ricavato da [SCOWL](http://wordlist.aspell.net/).

| File | Origine |
|---|---|
| `en.dic.gz` | `en_US` dei pacchetti npm `dictionary-en` 4.0.0, più le 1.330 voci che ci sono solo in `en_GB` (`dictionary-en-gb` 3.0.0): valgono tutte e due le grafie |
| `en.aff.gz` | regole di `en_US` (uguali a quelle di `en_GB`) |

Licenza in [LICENSE](LICENSE) (uso e copia liberi con l'avviso).
