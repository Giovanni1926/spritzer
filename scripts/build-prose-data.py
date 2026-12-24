"""Distilla Morph-it! nei tre file che legge src/entity/prompt/prose/lexicon.rs.

Uso: python -I scripts/build-prose-data.py <morph-it_048.txt> [cartella di uscita]

Ogni file (assets/prose/it-verbs.gz, it-nouns.gz, it-adjectives.gz) e' testo UTF-8 con a capo LF:

1. una riga per paradigma, dal piu' usato: `coda;celle=desinenza;...` (la forma base e' radice +
   coda, ogni altra forma radice + desinenza; le celle sono una lettera l'una);
2. una riga vuota, poi una riga con un carattere per parola: il paradigma, da `0` in su;
3. le forme base in ordine alfabetico, una per riga: un carattere dice quante lettere si riprendono
   dalla riga precedente (`0` in su), poi il resto.

Il gzip e' riproducibile: stessa sorgente, stessi byte.
"""

import collections
import gzip
import os
import sys

# Celle dei verbi (lexicon.rs, `Forms`).
PERSON = {"1s": "1", "2s": "2", "3s": "3", "1p": "4", "2p": "5", "3p": "6"}
VOWELS = "aeiouàèéìòù"
CLITICS = "mi ti ci vi lo la li le gli ne si melo cene".split()


def verb_cell(features):
    f = features.split("+")
    mood, tense = f[0], f[1] if len(f) > 1 else ""
    who = "".join(f[2:4])
    if mood == "inf":
        return "I" if f == ["inf", "pres"] else None
    if mood == "impr":
        return {"2s": "m", "2p": "M"}.get(who)
    if mood == "ind" and tense == "pres":
        return PERSON.get(who)
    if mood == "sub" and tense == "pres":
        return "s" if who in ("1s", "2s", "3s", "3p") else None
    if mood == "ind" and tense == "impf":
        return "f" if who in ("3s", "3p", "1p") else None
    if mood == "ind" and tense == "fut":
        return "u" if who in ("2s", "3s", "1p", "3p") else None
    if mood == "ger":
        return "g" if f == ["ger", "pres"] else None
    if mood == "part" and tense == "past":
        return "p"
    return None


def plain(word):
    return word.isalpha() and word == word.lower()


def read(path):
    verbs, nouns, adjectives = (collections.defaultdict(set) for _ in range(3))
    agree = {"m+s": "a", "m+p": "b", "f+s": "c", "f+p": "d"}
    with open(path, encoding="latin1") as source:
        for line in source:
            parts = line.rstrip("\r\n").split("\t")
            if len(parts) != 3:
                continue
            form, lemma, tag = parts
            if not plain(form) or not plain(lemma):
                continue
            kind, _, features = tag.partition(":")
            if kind in ("VER", "AUX", "MOD", "CAU", "ASP"):
                cell = verb_cell(features)
                # I troncamenti (`modificar`, `leggon`) si riconoscono con una regola.
                if cell and form[-1] in VOWELS and lemma.endswith("re"):
                    verbs[lemma].add((cell, form))
            elif kind in ("NOUN-M", "NOUN-F"):
                nouns[lemma].add((agree[f"{kind[-1].lower()}+{features}"], form))
            elif kind == "ADJ" and features.startswith("pos+"):
                adjectives[lemma].add((agree[features[4:]], form))
    without_clitics(verbs)
    return verbs, nouns, adjectives


def without_clitics(verbs):
    """Toglie gli imperativi con il pronome attaccato (`scrivilo`, `fammi`): li divide lexicon.rs."""
    for forms in verbs.values():
        for cell in "mM":
            bases = [f for c, f in forms if c == cell]
            hosts = {b + mark + c for b in bases for c in CLITICS for mark in ("", c[0])}
            forms -= {(cell, f) for f in bases if f in hosts}


def pack(words):
    """Testo del file per `forma base -> {(cella, forma)}`."""
    shapes = {}
    for lemma, forms in words.items():
        stem = os.path.commonprefix([lemma] + [f for _, f in forms])
        cells = collections.defaultdict(set)
        for cell, form in forms:
            cells[form[len(stem):]].add(cell)
        ends = sorted((end, "".join(sorted(c))) for end, c in cells.items())
        shapes[lemma] = ";".join([lemma[len(stem):]] + [f"{c}={end}" for end, c in ends])
    count = collections.Counter(shapes.values())
    order = sorted(count, key=lambda s: (-count[s], s))
    index = {shape: i for i, shape in enumerate(order)}
    lemmas = sorted(words, key=lambda w: w.encode("utf-8"))
    lines, previous = [], ""
    for lemma in lemmas:
        same = len(os.path.commonprefix([previous, lemma]))
        lines.append(chr(ord("0") + same) + lemma[same:])
        previous = lemma
    ids = "".join(chr(ord("0") + index[shapes[w]]) for w in lemmas)
    return "\n".join(order + ["", ids] + lines), len(lemmas), len(order)


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    out = sys.argv[2] if len(sys.argv) > 2 else os.path.join(root, "assets", "prose")
    os.makedirs(out, exist_ok=True)
    total = 0
    for name, words in zip(("it-verbs", "it-nouns", "it-adjectives"), read(sys.argv[1])):
        text, lemmas, shapes = pack(words)
        data = gzip.compress(text.encode("utf-8"), 9, mtime=0)
        with open(os.path.join(out, name + ".gz"), "wb") as target:
            target.write(data)
        total += len(data)
        print(f"{name}: {lemmas} forme base, {shapes} paradigmi, {len(data)} byte")
    print(f"totale: {total} byte")


if __name__ == "__main__":
    main()
