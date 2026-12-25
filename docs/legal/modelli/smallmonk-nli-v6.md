Modello dell'analisi della prosa del Prompt Cleaner: legge due frasi, in italiano o in inglese, e dice se si contraddicono. Non è una versione di Spritzer e non va scaricato a mano: lo fa l'app, se lo chiedi, dalle impostazioni del Prompt Cleaner.

**Solo per uso non commerciale.** Parte dei dati con cui è stato addestrato lo richiede (sotto).

## Origine

mDeBERTa v3 base di Microsoft, nella versione [MoritzLaurer/mDeBERTa-v3-base-xnli-multilingual-nli-2mil7](https://huggingface.co/MoritzLaurer/mDeBERTa-v3-base-xnli-multilingual-nli-2mil7), con il vocabolario ridotto a italiano e inglese, un nuovo addestramento su istruzioni per programmatori e i pesi compressi a 4 bit. Entrambi i modelli di partenza sono dichiarati con licenza MIT, riportata in fondo.

## Dati di addestramento

| Dati | Licenza | Usati |
|---|---|---|
| [XNLI](https://github.com/facebookresearch/XNLI) | CC BY-NC 4.0 | nel modello di partenza |
| [ANLI](https://github.com/facebookresearch/anli) | CC BY-NC 4.0 | nel modello di partenza |
| [MultiNLI](https://huggingface.co/datasets/nyu-mll/multi_nli) | mista: CC BY 3.0, CC BY-SA 3.0, MIT, altre | in tutti e due |
| [FEVER](https://huggingface.co/datasets/fever/fever) | CC BY-SA 3.0, GPL 3.0 | in tutti e due |
| [WANLI](https://huggingface.co/datasets/alisawuffles/WANLI) | CC BY 4.0 | in tutti e due |
| [LingNLI](https://arxiv.org/abs/2104.07179) | non dichiarata | in tutti e due |
| [multilingual-NLI-26lang-2mil7](https://huggingface.co/datasets/MoritzLaurer/multilingual-NLI-26lang-2mil7), traduzioni dei precedenti | non dichiarata | in tutti e due |
| Coppie di istruzioni scritte da DeepSeek e da Claude | – | nel nuovo addestramento |

## Limiti

Su 340 prompt di prova di due frasi trova 107 contrasti su 136 e segnala per errore 16 prompt puliti su 204. Con uno o due refusi per frase i contrasti trovati scendono a 56-65. Spritzer usa le sue risposte solo come consigli.

## English

Model used by Prompt Cleaner's prose analysis: it reads two sentences, in Italian or English, and tells whether they contradict each other. The app downloads it on request; there is no need to download it by hand. **For non-commercial use only**, as required by some of the training data (table above). Derived from Microsoft's mDeBERTa v3 base through MoritzLaurer/mDeBERTa-v3-base-xnli-multilingual-nli-2mil7, both declared under the MIT license:

```
MIT License

Copyright (c) Microsoft Corporation.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
