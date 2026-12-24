"""Alternative al logo di Spritzer in pixel art, griglia 16x16 e sfondo trasparente.

Uso: python docs/studi/logo/genera-loghi.py   (serve Pillow)
Per ogni logo scrive <nome>.svg e <nome>-256.png; confronto.png (le proposte) e
confronto-fetta.png (le varianti di quella scelta) li affiancano al logo attuale su fondo scuro e chiaro, a 128, 48, 32 e 16 px.
"""
from pathlib import Path
from PIL import Image, ImageDraw

QUI = Path(__file__).parent
ICO = QUI.parents[2] / "assets" / "spritzer.ico"

# '.' = trasparente. Il vetro e' un lilla medio: si legge sia sul chiaro sia sullo scuro.
COLORI = {"y": "#FFC247", "o": "#FF8A1F", "d": "#F0560F", "r": "#E8395B", "g": "#8F88B8", "l": "#5DAE4B", "w": "#FFF0CC"}

LOGHI = {
    "a-calice": """
..g..........g..
..g..........g..
..yyyyyyyyyyyy..
..o..ooooooooo..
..oo..oooooooo..
..ooo..ooooooo..
..oo..oooooooo..
..o..ooo....oo..
..oooooooooooo..
...dddddddddd...
....dddddddd....
......dddd......
.......gg.......
.......gg.......
.......gg.......
....gggggggg....""",
    "b-prompt-e-bicchiere": """
................
.............rr.
............r...
............r...
oo.....g...r...g
.oo....g...r...g
..oo...yyyyyyyyy
...oo..ooooooooo
....oo.ooooooooo
...oo..ooooooooo
..oo...ooooooooo
.oo....ddddddddd
oo.....ddddddddd
.......ggggggggg
................
................""",
    "c-fetta": """
.....dddddd.....
...ddyyyyyydd...
..dyyooooooyyd..
.dyooooooooooyd.
.dyooooooooooyd.
dyoo..ooooooooyd
dyooo..oooooooyd
dyoooo..ooooooyd
dyoooo..ooooooyd
dyooo..oooooooyd
dyoo..ooo...ooyd
.dyooooooooooyd.
.dyooooooooooyd.
..dyyooooooyyd..
...ddyyyyyydd...
.....dddddd.....""",
    "d-prompt-in-piedi": """
................
oo............oo
ooo..........ooo
.ooo.yyyyyy.ooo.
..ooo.yyyy.ooo..
...ooo.yy.ooo...
....ooo..ooo....
.....oooooo.....
......dddd......
.......dd.......
.......dd.......
.......dd.......
................
...gggggggggg...
...gggggggggg...
................""",
    "e-terminale-tumbler": """
...........rrr..
...........r....
.g........r...g.
.g...y....r...g.
.g........r...g.
.g.y...y.r....g.
.gyyyyyyyyyyyyg.
.go..ooooooooog.
.goo..oooooooog.
.gooo..ooooooog.
.goo..oooooooog.
.gd..ddd....ddg.
.gddddddddddddg.
.gddddddddddddg.
.gggggggggggggg.
................""",
    "f-solo-prompt": """
................
.........y......
yyy.........y...
yyyy......y.....
.yyyy...........
..oooo..........
...oooo.........
....oooo........
....oooo........
...oooo.........
..oooo..........
.dddd...........
dddd....rrrrrrrr
ddd.....rrrrrrrr
................
................""",
}

# Varianti del logo scelto, c-fetta.
VARIANTI_FETTA = {
    "c1-monocolore": """
.....oooooo.....
...oo......oo...
..o..oooooo..o..
.o..oooooooo..o.
.o.oooooooooo.o.
o.oo..oooooooo.o
o.ooo..ooooooo.o
o.oooo..oooooo.o
o.oooo..oooooo.o
o.ooo..ooooooo.o
o.oo..ooo...oo.o
.o.oooooooooo.o.
.o..oooooooo..o.
..o..oooooo..o..
...oo......oo...
.....oooooo.....""",
    "c2-foglia": """
.........lll....
........lll.....
.....dddddd.....
...ddyyyyyydd...
..dyyooooooyyd..
..dyooooooooyd..
.dyo..oooooooyd.
.dyoo..ooooooyd.
.dyooo..oooooyd.
.dyooo..oooooyd.
.dyoo..ooooooyd.
.dyo..oo...ooyd.
..dyooooooooyd..
..dyyooooooyyd..
...ddyyyyyydd...
.....dddddd.....""",
    "c3-spicchi": """
.....dddddd.....
...ddwwwwwwdd...
..dwwoooooowwd..
.dwwwoooooooowd.
.dwowwooooooowd.
dwooowwooooooowd
dwoooowwoooooowd
dwooooowwooooowd
dwooooowwooooowd
dwoooowwoooooowd
dwooowwoowwwwowd
.dwowwooooooowd.
.dwwwoooooooowd.
..dwwoooooowwd..
...ddwwwwwwdd...
.....dddddd.....""",
    "c4-mezza-fetta": """
................
................
................
dyooooooooooooyd
dyoo..ooooooooyd
dyooo..oooooooyd
dyoooo..ooooooyd
.dyoo..ooooooyd.
.dyo..oo...ooyd.
..dyyooooooyyd..
...ddyyyyyydd...
.....dddddd.....
................
................
................
................""",
    "c5-visto-dall-alto": """
..............rr
.............rr.
.....gggggg.rr..
...ggyyyyyyrr...
..gyyooooorryg..
..gyooooorroyg..
.gyo..oooooooyg.
.gyoo..ooooooyg.
.gyooo..oooooyg.
.gyooo..oooooyg.
.gyoo..ooooooyg.
.gyo..oo...ooyg.
..gyooooooooyg..
..gyyooooooyyg..
...ggyyyyyygg...
.....gggggg.....""",
    "c6-si-sgretola": """
.....dddd....o..
...ddyyyy..y....
..dyyoooo.o...d.
.dyoooooooo.y...
.dyooooooooo.y..
dyoo..oooooooo.d
dyooo..oooooooyd
dyoooo..ooooooyd
dyoooo..ooooooyd
dyooo..oooooooyd
dyoo..ooo...ooyd
.dyooooooooooyd.
.dyooooooooooyd.
..dyyooooooyyd..
...ddyyyyyydd...
.....dddddd.....""",
    "c7-cursore-fuori": """
.....dddddd.....
...ddyyyyyydd...
..dyyooooooyyd..
.dyooooooooooyd.
.dy..ooooooooyd.
dyoo..ooooooooyd
dyooo..oooooooyd
dyoooo..ooooooyd
dyooo..oooooooyd
dyoo..ooooooooyd
dyo..oooooooooyd
.dyooooooooooyd.
.dyooooo........
..dyyooo.rrrrrrr
...ddyyy.rrrrrrr
.....ddd........""",
}


def righe(nome):
    r = {**LOGHI, **VARIANTI_FETTA}[nome].strip("\n").split("\n")
    assert len(r) == 16 and all(len(x) == 16 for x in r), (nome, [len(x) for x in r])
    return r


def immagine(nome):
    im = Image.new("RGBA", (16, 16), (0, 0, 0, 0))
    for y, riga in enumerate(righe(nome)):
        for x, c in enumerate(riga):
            if c != ".":
                h = COLORI[c]
                im.putpixel((x, y), tuple(int(h[i:i + 2], 16) for i in (1, 3, 5)) + (255,))
    return im


def svg(nome):
    tracce = {}
    for y, riga in enumerate(righe(nome)):
        x = 0
        while x < 16:
            c, n = riga[x], 1
            while x + n < 16 and riga[x + n] == c:
                n += 1
            if c != ".":
                tracce.setdefault(c, []).append(f"M{x} {y}h{n}v1h-{n}z")
            x += n
    corpo = "".join(f'<path fill="{COLORI[c]}" d="{"".join(d)}"/>' for c, d in tracce.items())
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" shape-rendering="crispEdges">{corpo}</svg>\n'


def tavola(nomi, uscita):
    ico = Image.open(ICO)

    def attuale(n):
        ico.size = (n, n) if n != 128 else (256, 256)
        im = ico.convert("RGBA")
        return im if n != 128 else im.resize((128, 128), Image.LANCZOS)

    voci = [attuale]
    for nome in nomi:
        im = immagine(nome)
        im.resize((256, 256), Image.NEAREST).save(QUI / f"{nome}-256.png")
        (QUI / f"{nome}.svg").write_text(svg(nome), encoding="utf-8", newline="\n")
        voci.append(lambda n, im=im: im.resize((n, n), Image.NEAREST))
    alto = 160
    tav = Image.new("RGB", (600, alto * len(voci)))
    dis = ImageDraw.Draw(tav)
    for i, voce in enumerate(voci):
        for lato, fondo in enumerate(("#1E1E2E", "#F5F5F7")):
            dis.rectangle((lato * 300, i * alto, lato * 300 + 299, (i + 1) * alto), fill=fondo)
            x = lato * 300 + 16
            for n in (128, 48, 32, 16):
                im = voce(n)
                tav.paste(im, (x, i * alto + (alto - n) // 2), im)
                x += n + 14
    tav.save(QUI / uscita)


tavola(LOGHI, "confronto.png")
tavola(["c-fetta", *VARIANTI_FETTA], "confronto-fetta.png")
