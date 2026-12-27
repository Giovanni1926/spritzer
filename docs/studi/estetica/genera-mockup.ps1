<#
.SYNOPSIS
  Rifa i mockup del restyle (docs/studi/STUDIO-ESTETICA.md): temi.js da src/entity/theme.rs,
  controllo dei contrasti su tutti i temi e PNG con Edge headless.

.DESCRIPTION
  1. Legge i temi da src/entity/theme.rs e scrive temi.js (stessi colori dell'app).
  2. Apre livelli.html con Edge headless (--dump-dom) e controlla che i toni ricavati dalle
     formule di stile.js rispettino le soglie di contrasto su tutti i temi; se una soglia non
     passa, lo script esce con codice 1.
  3. Fotografa le pagine HTML con Edge headless (--screenshot) in png/<pagina>-<tema>.png.

  Le pagine usano solo Segoe UI, Segoe Fluent Icons (o Segoe MDL2 Assets) e Cascadia Mono,
  installati con Windows 11: nessuna dipendenza. Edge usa un profilo temporaneo.

.EXAMPLE
  .\docs\studi\estetica\genera-mockup.ps1
  .\docs\studi\estetica\genera-mockup.ps1 -Pagine finestra,dettagli -Temi mocha
  .\docs\studi\estetica\genera-mockup.ps1 -SoloControllo
#>
param(
    # Pagine da fotografare (default: tutte). Nomi: vedi $Scatti.
    [string[]]$Pagine,
    # Temi per le pagine che li prevedono (default: mocha, latte, darcula).
    [string[]]$Temi = @('mocha', 'latte', 'darcula'),
    # Solo temi.js e controllo dei contrasti, senza PNG.
    [switch]$SoloControllo
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$here = $PSScriptRoot
$repo = (Resolve-Path (Join-Path $here '..\..\..')).Path
$themeRs = Join-Path $repo 'src\entity\theme.rs'
$outDir = Join-Path $here 'png'
$utf8 = New-Object System.Text.UTF8Encoding($false)

# Pagina, file, query, larghezza, altezza (CSS px), scala, per tema.
$Scatti = @(
    @{ Nome = 'finestra';     File = 'finestra.html';   Query = '';                     W = 1600; H = 1000; Scala = 1; PerTema = $true },
    @{ Nome = 'cerca';        File = 'finestra.html';   Query = 'overlay=cerca';        W = 1600; H = 1000; Scala = 1; PerTema = $true },
    @{ Nome = 'impostazioni'; File = 'finestra.html';   Query = 'overlay=impostazioni'; W = 1600; H = 1000; Scala = 1; PerTema = $true },
    @{ Nome = 'dettagli';     File = 'dettagli.html';   Query = '';                     W = 820;  H = 960; Scala = 2; PerTema = $true },
    @{ Nome = 'icone';        File = 'icone.html';      Query = '';                     W = 720;  H = 1180; Scala = 2; PerTema = $false },
    @{ Nome = 'animazioni';   File = 'animazioni.html'; Query = '';                     W = 820;  H = 370;  Scala = 2; PerTema = $false },
    @{ Nome = 'livelli';      File = 'livelli.html';    Query = '';                     W = 1200; H = 1410; Scala = 1; PerTema = $false },
    @{ Nome = 'chat-nuova'; File = 'chat-agenti.html'; Query = 'stato=nuova&foto=1'; W = 1600; H = 1000; Scala = 1; PerTema = $false },
    @{ Nome = 'chat-ragiona'; File = 'chat-agenti.html'; Query = 'stato=ragiona&foto=1'; W = 1600; H = 1000; Scala = 1; PerTema = $false },
    @{ Nome = 'chat-lavoro'; File = 'chat-agenti.html'; Query = 'stato=lavoro&foto=1'; W = 1600; H = 1000; Scala = 1; PerTema = $false },
    @{ Nome = 'chat-permesso'; File = 'chat-agenti.html'; Query = 'stato=permesso&foto=1'; W = 1600; H = 1000; Scala = 1; PerTema = $true },
    @{ Nome = 'chat-finito'; File = 'chat-agenti.html'; Query = 'stato=finito&foto=1'; W = 1600; H = 1000; Scala = 1; PerTema = $false },
    @{ Nome = 'chat-delega'; File = 'chat-agenti.html'; Query = 'stato=delega&foto=1'; W = 1600; H = 1000; Scala = 1; PerTema = $false }
)

if ($Pagine) {
    $Pagine = @($Pagine | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
    foreach ($p in $Pagine) { if (-not ($Scatti | Where-Object { $_.Nome -eq $p })) { throw "Pagina sconosciuta: $p" } }
}
$Temi = @($Temi | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })

# ---------- 1. temi.js da theme.rs ----------

function Write-Temi {
    $src = [IO.File]::ReadAllText($themeRs, $utf8)
    $start = $src.IndexOf('pub const THEMES')
    $end = $src.IndexOf('impl Theme')
    if ($start -lt 0 -or $end -lt $start) { throw "THEMES non trovato in $themeRs" }
    $body = $src.Substring($start, $end - $start)
    $blocks = [regex]::Matches($body, 'Theme\s*\{(.*?)\n\s*\},', 'Singleline')
    $out = New-Object System.Collections.Generic.List[string]
    foreach ($b in $blocks) {
        $t = $b.Groups[1].Value
        $name = [regex]::Match($t, 'name:\s*"([^"]+)"').Groups[1].Value
        $fields = @()
        foreach ($f in 'bg', 'fg', 'cursor', 'base', 'mantle', 'surface', 'muted', 'accent', 'ok', 'warn', 'err') {
            $m = [regex]::Match($t, "\b$($f):\s*0x([0-9a-fA-F]{6})")
            if (-not $m.Success) { throw "Campo $f mancante nel tema $name" }
            $fields += "$($f): 0x$($m.Groups[1].Value.ToLower())"
        }
        $ansi = [regex]::Match($t, 'ansi:\s*\[([^\]]+)\]', 'Singleline').Groups[1].Value
        $ansiVals = @([regex]::Matches($ansi, '0x([0-9a-fA-F]{6})') | ForEach-Object { '0x' + $_.Groups[1].Value.ToLower() })
        if ($ansiVals.Count -ne 16) { throw "Tema $name : $($ansiVals.Count) colori ANSI invece di 16" }
        $js = $name.Replace('\', '\\').Replace("'", "\'")
        $out.Add("  { name: '$js', $($fields -join ', '),`n    ansi: [$($ansiVals -join ', ')] },")
    }
    if ($out.Count -lt 3) { throw "Trovati solo $($out.Count) temi in $themeRs" }
    $text = "// Generato da genera-mockup.ps1 leggendo src/entity/theme.rs: non modificare a mano.`n" +
        "window.TEMI = [`n" + ($out -join "`n") + "`n];`n"
    [IO.File]::WriteAllText((Join-Path $here 'temi.js'), $text, $utf8)
    Write-Host "temi.js: $($out.Count) temi"
}

# ---------- Edge headless ----------

function Get-Edge {
    $cands = @(
        (Join-Path ${env:ProgramFiles(x86)} 'Microsoft\Edge\Application\msedge.exe'),
        (Join-Path $env:ProgramFiles 'Microsoft\Edge\Application\msedge.exe')
    )
    foreach ($c in $cands) { if ($c -and (Test-Path $c)) { return $c } }
    $cmd = Get-Command msedge -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    throw 'msedge.exe non trovato'
}

$edge = Get-Edge
$edgeProfile = Join-Path ([IO.Path]::GetTempPath()) 'spritzer-estetica-edge'
New-Item -ItemType Directory -Force -Path $edgeProfile | Out-Null

function Get-Url([string]$file, [string]$query) {
    $u = ([Uri](Join-Path $here $file)).AbsoluteUri
    if ($query) { $u += '?' + $query }
    return $u
}

function Invoke-Edge([string[]]$EdgeArgs) {
    $common = @('--headless=new', '--disable-gpu', '--hide-scrollbars', '--no-first-run',
        '--no-default-browser-check', '--disable-extensions', "--user-data-dir=$edgeProfile",
        '--virtual-time-budget=3000')
    $all = $common + $EdgeArgs
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $edge
    $psi.Arguments = ($all | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -join ' '
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.StandardOutputEncoding = $utf8
    $p = [Diagnostics.Process]::Start($psi)
    $stdout = $p.StandardOutput.ReadToEndAsync()
    $null = $p.StandardError.ReadToEndAsync()
    if (-not $p.WaitForExit(60000)) { $p.Kill(); throw "Edge non ha finito: $($psi.Arguments)" }
    return $stdout.Result
}

# ---------- 2. controllo dei contrasti ----------

function Test-Contrasti {
    $dom = Invoke-Edge @('--dump-dom', (Get-Url 'livelli.html' ''))
    $rows = [regex]::Matches($dom, 'data-esito="(ok|fallito)"[^>]*data-tema="([^"]*)"[^>]*data-dettaglio="([^"]*)"')
    if ($rows.Count -eq 0) { throw 'livelli.html non ha prodotto il controllo (Edge o JavaScript?)' }
    $bad = @($rows | Where-Object { $_.Groups[1].Value -eq 'fallito' })
    Write-Host "Contrasti: $($rows.Count) temi controllati, $($bad.Count) fuori soglia"
    foreach ($b in $bad) { Write-Host "  FALLITO $([Net.WebUtility]::HtmlDecode($b.Groups[2].Value)): $([Net.WebUtility]::HtmlDecode($b.Groups[3].Value))" }
    return $bad.Count -eq 0
}

# ---------- 3. PNG ----------

Add-Type -AssemblyName System.Drawing

function Save-Shot($s, [string]$tema) {
    $query = $s.Query
    $name = $s.Nome
    if ($s.PerTema) {
        $query = (@("tema=$tema", $query) | Where-Object { $_ }) -join '&'
        $name = "$name-$tema"
    }
    $png = Join-Path $outDir "$name.png"
    if (Test-Path $png) { Remove-Item $png }
    $null = Invoke-Edge @("--window-size=$($s.W),$($s.H)", "--force-device-scale-factor=$($s.Scala)",
        "--screenshot=$png", (Get-Url $s.File $query))
    if (-not (Test-Path $png)) { throw "Screenshot non creato: $png" }
    $img = [Drawing.Image]::FromFile($png)
    try { $size = "$($img.Width)x$($img.Height)" } finally { $img.Dispose() }
    $kb = [math]::Round((Get-Item $png).Length / 1KB)
    Write-Host ("  {0,-26} {1,-10} {2,5} KB" -f "$name.png", $size, $kb)
}

Write-Temi
$ok = Test-Contrasti
if (-not $SoloControllo) {
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null
    Write-Host "PNG in $outDir"
    foreach ($s in $Scatti) {
        if ($Pagine -and $Pagine -notcontains $s.Nome) { continue }
        if ($s.PerTema) { foreach ($t in $Temi) { Save-Shot $s $t } } else { Save-Shot $s '' }
    }
}
Remove-Item -Recurse -Force $edgeProfile -ErrorAction SilentlyContinue
if (-not $ok) { exit 1 }
