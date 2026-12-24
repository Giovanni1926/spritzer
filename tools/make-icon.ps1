# Genera l'icona di Spritzer dalle griglie in pixel art qui sotto, su sfondo trasparente:
# assets/spritzer.ico (16..256 px), assets/spritzer-256.png (barra del titolo, README),
# site/assets/spritzer-256.png (sito) e assets/spritzer-preview.png (tutte le taglie affiancate).
# Icona: fetta d'arancia con il prompt ">_" ritagliato. Alternative scartate: docs/studi/logo.
# Uso: pwsh -File tools/make-icon.ps1
param([string]$OutDir = (Join-Path $PSScriptRoot '..\assets'))

Add-Type -AssemblyName System.Drawing
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null

# '.' = trasparente, d = buccia, y = anello chiaro, o = polpa.
$colors = @{ 'd' = '#F0560F'; 'y' = '#FFC247'; 'o' = '#FF8A1F' }

# Una griglia per ogni famiglia di taglie: ogni taglia e' un multiplo intero della sua griglia,
# cosi' i pixel restano netti.
$grid16 = @'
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
.....dddddd.....
'@
$grid20 = @'
.......dddddd.......
.....ddyyyyyydd.....
...ddyyooooooyydd...
..ddyooooooooooydd..
..dyooooooooooooyd..
.dyooooooooooooooyd.
.dyoo..ooooooooooyd.
dyoooo..ooooooooooyd
dyooooo..oooooooooyd
dyoooooo..ooooooooyd
dyoooooo..ooooooooyd
dyooooo..oooooooooyd
dyoooo..ooooooooooyd
.dyoo..oooo.....oyd.
.dyooooooooooooooyd.
..dyooooooooooooyd..
..ddyooooooooooydd..
...ddyyooooooyydd...
.....ddyyyyyydd.....
.......dddddd.......
'@
$grid24 = @'
........dddddddd........
......dddddddddddd......
.....ddddyyyyyydddd.....
...ddddyyooooooyydddd...
...ddyyooooooooooyydd...
..ddyyooooooooooooyydd..
.dddyooooooooooooooyddd.
.ddyooooooooooooooooydd.
dddyoo...oooooooooooyddd
ddyoooo...oooooooooooydd
ddyooooo...ooooooooooydd
ddyoooooo...oooooooooydd
ddyoooooo...oooooooooydd
ddyooooo...ooooooooooydd
ddyoooo...oooo.....ooydd
dddyoo...ooooo.....oyddd
.ddyooooooooooooooooydd.
.dddyooooooooooooooyddd.
..ddyyooooooooooooyydd..
...ddyyooooooooooyydd...
...ddddyyooooooyydddd...
.....ddddyyyyyydddd.....
......dddddddddddd......
........dddddddd........
'@

# Taglia dell'icona -> griglia da cui si disegna.
$sizes = [ordered]@{ 16 = $grid16; 20 = $grid20; 24 = $grid24; 32 = $grid16; 40 = $grid20; 48 = $grid16; 64 = $grid16; 256 = $grid16 }

function Draw-Icon([int]$size, [string]$grid) {
    $rows = $grid -split '\r?\n'
    $n = $rows.Count
    if ($size % $n) { throw "taglia $size non multipla della griglia $n" }
    foreach ($row in $rows) { if ($row.Length -ne $n) { throw "griglia $n non quadrata: '$row'" } }
    $k = $size / $n
    $bmp = [System.Drawing.Bitmap]::new($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.Clear([System.Drawing.Color]::Transparent)
    for ($y = 0; $y -lt $n; $y++) {
        for ($x = 0; $x -lt $n; $x++) {
            $c = [string]$rows[$y][$x]
            if ($c -eq '.') { continue }
            $brush = [System.Drawing.SolidBrush]::new([System.Drawing.ColorTranslator]::FromHtml($colors[$c]))
            $g.FillRectangle($brush, [int]($x * $k), [int]($y * $k), [int]$k, [int]$k)
            $brush.Dispose()
        }
    }
    $g.Dispose()
    $bmp
}

$pngs = foreach ($e in $sizes.GetEnumerator()) {
    $bmp = Draw-Icon $e.Key $e.Value
    $ms = [System.IO.MemoryStream]::new()
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    [pscustomobject]@{ Size = [int]$e.Key; Bytes = $ms.ToArray() }
}
$big = ($pngs | Where-Object { $_.Size -eq 256 }).Bytes
[System.IO.File]::WriteAllBytes((Join-Path $OutDir 'spritzer-256.png'), $big)
[System.IO.File]::WriteAllBytes((Join-Path $PSScriptRoot '..\site\assets\spritzer-256.png'), $big)

# Formato ICO: header + directory + immagini PNG
$out = [System.IO.MemoryStream]::new()
$w = [System.IO.BinaryWriter]::new($out)
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$pngs.Count)
$offset = 6 + 16 * $pngs.Count
foreach ($p in $pngs) {
    $dim = if ($p.Size -ge 256) { 0 } else { $p.Size }
    $w.Write([byte]$dim); $w.Write([byte]$dim); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$p.Bytes.Length); $w.Write([uint32]$offset)
    $offset += $p.Bytes.Length
}
foreach ($p in $pngs) { $w.Write($p.Bytes) }
$w.Flush()
[System.IO.File]::WriteAllBytes((Join-Path $OutDir 'spritzer.ico'), $out.ToArray())

# Anteprima affiancata di tutte le taglie
[int]$prevW = 16
foreach ($sz in $sizes.Keys) { $prevW += $sz + 8 }
$prev = [System.Drawing.Bitmap]::new($prevW, 272)
$pg = [System.Drawing.Graphics]::FromImage($prev)
$pg.Clear(([System.Drawing.Color]::White))
$x = 8
foreach ($p in $pngs) {
    $img = [System.Drawing.Image]::FromStream([System.IO.MemoryStream]::new($p.Bytes))
    $pg.DrawImage($img, $x, 8, $p.Size, $p.Size)
    $x += $p.Size + 8
}
$prev.Save((Join-Path $OutDir 'spritzer-preview.png'), [System.Drawing.Imaging.ImageFormat]::Png)
"ok: $(Join-Path $OutDir 'spritzer.ico')"
