"""Alternative per l'icona di Small Monk (il munaciello) in pixel art 16x16, sfondo trasparente.
Uso: python docs/studi/smallmonk/icona/genera-icone.py   (serve Pillow)
"""
from pathlib import Path
from PIL import Image, ImageDraw

QUI = Path(__file__).parent
C = {"h": "#9A765A", "b": "#56392A", "k": "#24170F", "s": "#F2C4A0", "r": "#E0261C",
     "a": "#F0B429", "w": "#D9C48F", "f": "#FF8A1F", "y": "#FFD24A", "o": "#FF8A1F", "d": "#F0560F"}
ICONE = {
"m1-figura": """
.......hh.......
......hbbh......
.....hbbbbh.....
....hbbbbbbh....
...hbbbbbbbbh...
...hkkkkkkkkh...
....hksssskh....
.....hbssbh.....
....hbbabbbh....
...hbbbrbbbbh...
..hbhbbrbbbhbh..
..hshbaabbbhsh..
....hbrbbkbh....
....hbrrbkbh....
....hbbbbbbh....
....hhhhhhhh....""",
"m2-busto": """
.......hh.......
......hbbh......
.....hbbbbh.....
....hbbbbbbh....
...hbbbbbbbbh...
..hbbbbbbbbbbh..
..hbkkkkkkkkbh..
..hkkkkkkkkkkh..
..hbksssssskbh..
...hbksssskbh...
....hbbkkbbh....
..hbbbbaabbbbh..
.hbbbbbrrbbbbbh.
.hbbbbbbrrbbbbh.
.hbbbbbbbrbbbbh.
.hbbbbbbrbbbbbh.""",
"m3-cappuccio": """
.........hhh....
.......hhbbh....
......hbbbh.....
.....hbbbbh.....
....hbbbbbbh....
...hbbbbbbbbh...
..hbbbbbbbbbbh..
.hbbbbbbbbbbbbh.
.hkkkkkkkkkkkkh.
hbkkkkkkkkkkkkbh
hbkssssssssssk bh
.hbsssssssssbh..
.hbsssskksssbh..
..hbssssssssbh..
...hbbsssbbbh...
....hhhhhhhh....""",
"m4-terminale": """
.......hh.......
......hbbh......
.....hbbbbh.....
....hbbbbbbh....
...hbbbbbbbbh...
..hbbkkkkkkbbh..
.hbbkkkkkkkkbbh.
.hbkykkkkkkkkbh.
.hbkkykkkkkkkbh.
.hbkkkykkkkkkbh.
.hbkkykkkkkkkbh.
.hbkykkyyyykkbh.
.hbbkkkkkkkkbbh.
..hbbkkkkkkbbh..
...hbbbbbbbbh...
....hhhhhhhh....""",
"m5-candela": """
....hh..........
...hbbh.........
..hbbbbh........
.hbbbbbbh.......
.hkkkkkkh....y..
..hsssskh...yy..
..hbsssh....yf..
.hbbrbbbh....k..
hbbbrbbbbh..www.
hbhbrbbhbh..ww..
hshaabbhsh..www.
.hbrbbkbh...www.
.hbrrbkbh...www.
.hbbbbbbh...www.
.hbbbbbbh..wwwww
.hhhhhhhh.......""",
"m6-tondo": """
.....dddddd.....
...ddooooooodd..
..dooooookooood.
.doooookbkoooood
.dooookbbbkooood
dooookbbbbbkoood
doookbbbbbbbkood
dookkkkkkkkkkkod
dooookssssskoood
dooooosssssooood
doookbbaabbkoood
.dokbbbrrbbbkod.
.dokbbbbrbbbkod.
..dkbbbrbbbbkd..
...ddkkkkkkkdd..
.....dddddd.....""",
}

def righe(n):
    r = [x.replace(" ", "")[:16].ljust(16, ".") for x in ICONE[n].strip("\n").split("\n")]
    assert len(r) == 16, (n, len(r))
    return r

def img(n):
    im = Image.new("RGBA", (16, 16))
    for y, riga in enumerate(righe(n)):
        for x, c in enumerate(riga):
            if c != ".":
                im.putpixel((x, y), tuple(int(C[c][i:i+2], 16) for i in (1, 3, 5)) + (255,))
    return im

tav = Image.new("RGB", (600, 160 * len(ICONE)))
dis = ImageDraw.Draw(tav)
for i, n in enumerate(ICONE):
    im = img(n)
    im.resize((256, 256), Image.NEAREST).save(QUI / f"{n}-256.png")
    for lato, fondo in enumerate(("#1E1E2E", "#F5F5F7")):
        dis.rectangle((lato*300, i*160, lato*300+299, i*160+159), fill=fondo)
        x = lato*300 + 16
        for s in (128, 48, 32, 16):
            v = im.resize((s, s), Image.NEAREST)
            tav.paste(v, (x, i*160 + (160-s)//2), v)
            x += s + 14
tav.save(QUI / "confronto.png")

# Icona scelta (M2): SVG e ICO pronti all'uso.
SCELTA = "m2-busto"
corpo = "".join(f'<path fill="{C[c]}" d="M{x} {y}h1v1h-1z"/>' for y, r in enumerate(righe(SCELTA)) for x, c in enumerate(r) if c != ".")
(QUI / "smallmonk.svg").write_text(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" shape-rendering="crispEdges">{corpo}</svg>\n', encoding="utf-8")
taglie = [img(SCELTA).resize((s, s), Image.NEAREST) for s in (16, 32, 48, 64, 256)]
taglie[-1].save(QUI / "smallmonk.ico", sizes=[t.size for t in taglie], append_images=taglie[:-1])
