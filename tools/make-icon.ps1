# Genera assets/spritzer.ico (16..256 px) e PNG di anteprima disegnando l'icona con GDI+.
# Icona: calice da spritz con liquido arancione, fetta d'arancia, cannuccia e prompt ">_".
# Uso: pwsh -File tools/make-icon.ps1
param([string]$OutDir = (Join-Path $PSScriptRoot '..\assets'))

Add-Type -AssemblyName System.Drawing
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $OutDir | Out-Null

function C([string]$hex, [int]$a = 255) {
    $h = $hex.TrimStart('#')
    [System.Drawing.Color]::FromArgb($a, [Convert]::ToInt32($h.Substring(0,2),16), [Convert]::ToInt32($h.Substring(2,2),16), [Convert]::ToInt32($h.Substring(4,2),16))
}

function New-RoundRect([float]$x, [float]$y, [float]$w, [float]$h, [float]$r) {
    $p = [System.Drawing.Drawing2D.GraphicsPath]::new()
    $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90)
    $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    $p
}

function New-Pen($color, [float]$width) {
    $pen = [System.Drawing.Pen]::new($color, $width)
    $pen.StartCap = 'Round'; $pen.EndCap = 'Round'; $pen.LineJoin = 'Round'
    $pen
}

# Disegna su una tela 256x256 logica, scalata a $size.
function Draw-Icon([int]$size) {
    $bmp = [System.Drawing.Bitmap]::new($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $g.Clear([System.Drawing.Color]::Transparent)
    $s = $size / 256.0
    $g.ScaleTransform($s, $s)
    $small = $size -le 24
    $lw = if ($small) { 1.6 } else { 1.0 }   # tratti piu' spessi alle taglie piccole

    # Sfondo: quadrato arrotondato scuro
    $bg = New-RoundRect 8 8 240 240 52
    $bgBrush = [System.Drawing.Drawing2D.LinearGradientBrush]::new([System.Drawing.PointF]::new(0,8), [System.Drawing.PointF]::new(0,248), (C '#2A2540'), (C '#15121F'))
    $g.FillPath($bgBrush, $bg)

    # Cannuccia (dietro al bicchiere)
    $g.DrawLine((New-Pen (C '#F0506E') (11 * $lw)), 150, 150, 186, 22)

    # Coppa del calice
    $bowl = [System.Drawing.Drawing2D.GraphicsPath]::new()
    $bowl.StartFigure()
    $bowl.AddLine(62, 50, 194, 50)
    $bowl.AddBezier(194, 50, 194, 128, 166, 172, 128, 174)
    $bowl.AddBezier(128, 174, 90, 172, 62, 128, 62, 50)
    $bowl.CloseFigure()

    # Vetro (leggera velatura) + liquido arancione clippato nella coppa
    $g.FillPath([System.Drawing.SolidBrush]::new((C '#FFFFFF' 28)), $bowl)
    $state = $g.Save()
    $g.SetClip($bowl)
    $liq = [System.Drawing.Drawing2D.LinearGradientBrush]::new([System.Drawing.PointF]::new(0,78), [System.Drawing.PointF]::new(0,176), (C '#FFA126'), (C '#E8480C'))
    $g.FillRectangle($liq, 50, 78, 160, 110)
    # Superficie del liquido
    $g.FillRectangle([System.Drawing.SolidBrush]::new((C '#FFD08A' 200)), 50, 76, 160, 6)
    if (-not $small) {
        $bub = [System.Drawing.SolidBrush]::new((C '#FFFFFF' 150))
        foreach ($b in @(@(160,104,7), @(150,130,5), @(170,124,4), @(84,96,4))) { $g.FillEllipse($bub, $b[0]-$b[2], $b[1]-$b[2], 2*$b[2], 2*$b[2]) }
    }
    $g.Restore($state)

    # Prompt ">_" nel liquido
    $prompt = New-Pen (C '#FFFFFF') (13 * $lw)
    $g.DrawLines($prompt, [System.Drawing.PointF[]]@([System.Drawing.PointF]::new(92,98), [System.Drawing.PointF]::new(116,117), [System.Drawing.PointF]::new(92,136)))
    $g.DrawLine($prompt, 126, 138, 152, 138)

    # Contorno del calice, stelo e base
    $glass = New-Pen (C '#F4F1FF') (7 * $lw)
    $g.DrawPath($glass, $bowl)
    $g.DrawLine($glass, 128, 176, 128, 212)
    $g.DrawLine($glass, 94, 214, 162, 214)

    # Fetta d'arancia sul bordo (cerchio con spicchi)
    $cx = 66; $cy = 52; $r = 30
    $g.FillEllipse([System.Drawing.SolidBrush]::new((C '#FFF3D6')), $cx-$r, $cy-$r, 2*$r, 2*$r)
    $ri = $r - 6
    $g.FillEllipse([System.Drawing.SolidBrush]::new((C '#FF9A1F')), $cx-$ri, $cy-$ri, 2*$ri, 2*$ri)
    if (-not $small) {
        $seg = New-Pen (C '#FFE2A8') 3
        for ($i = 0; $i -lt 8; $i++) {
            $a = $i * [Math]::PI / 4
            $g.DrawLine($seg, $cx, $cy, $cx + $ri * [Math]::Cos($a), $cy + $ri * [Math]::Sin($a))
        }
    }
    $g.DrawEllipse((New-Pen (C '#F08A12') (3 * $lw)), $cx-$r, $cy-$r, 2*$r, 2*$r)

    $g.Dispose()
    $bmp
}

$sizes = 16, 20, 24, 32, 40, 48, 64, 256
$pngs = foreach ($sz in $sizes) {
    $bmp = Draw-Icon $sz
    $ms = [System.IO.MemoryStream]::new()
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    if ($sz -eq 256) { $bmp.Save((Join-Path $OutDir 'spritzer-256.png'), [System.Drawing.Imaging.ImageFormat]::Png) }
    $bmp.Dispose()
    [pscustomobject]@{ Size = $sz; Bytes = $ms.ToArray() }
}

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
foreach ($sz in $sizes) { $prevW += $sz + 8 }
$prev = [System.Drawing.Bitmap]::new($prevW, 272)
$pg = [System.Drawing.Graphics]::FromImage($prev)
$pg.Clear((C '#FFFFFF'))
$x = 8
foreach ($p in $pngs) {
    $img = [System.Drawing.Image]::FromStream([System.IO.MemoryStream]::new($p.Bytes))
    $pg.DrawImage($img, $x, 8, $p.Size, $p.Size)
    $x += $p.Size + 8
}
$prev.Save((Join-Path $OutDir 'spritzer-preview.png'), [System.Drawing.Imaging.ImageFormat]::Png)
"ok: $(Join-Path $OutDir 'spritzer.ico')"
