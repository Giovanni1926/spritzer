<#
.SYNOPSIS
  Controlla il sito (site/) e i README: link interni, ancore, immagini, parita' it/en.
.DESCRIPTION
  Esce con codice 1 e l'elenco "file: problema" se trova problemi, 0 altrimenti.
  Funziona con Windows PowerShell 5.1 e pwsh 7 (anche su Linux). Nessuna dipendenza esterna.
.PARAMETER Root
  Radice del repo (default: la cartella sopra scripts/).
#>
param([string]$Root = (Split-Path -Parent $PSScriptRoot))

$ErrorActionPreference = 'Stop'
$Root = [IO.Path]::GetFullPath($Root)
$siteDir = Join-Path $Root 'site'
$problems = New-Object System.Collections.Generic.List[string]
$script:idCache = @{}

function Rel([string]$path) {
    $p = [IO.Path]::GetFullPath($path)
    if ($p.StartsWith($Root)) { $p = $p.Substring($Root.Length).TrimStart('\', '/') }
    return ($p -replace '\\', '/')
}
function Add-Problem([string]$file, [string]$msg) { $problems.Add("$(Rel $file): $msg") }
function Read-Utf8([string]$path) { [IO.File]::ReadAllText($path, (New-Object Text.UTF8Encoding($false))) }

# Testo senza commenti e senza il contenuto di <code>/<pre> (esempi, non link veri).
function Strip-Html([string]$html) {
    $o = [Text.RegularExpressions.RegexOptions]'Singleline,IgnoreCase'
    $html = [regex]::Replace($html, '<!--.*?-->', '', $o)
    $html = [regex]::Replace($html, '<pre\b.*?</pre>', '', $o)
    $html = [regex]::Replace($html, '<code\b.*?</code>', '', $o)
    return $html
}
function Get-Attr([string]$tag, [string]$name) {
    $m = [regex]::Match($tag, '\s' + $name + '\s*=\s*"([^"]*)"', 'IgnoreCase')
    if ($m.Success) { return $m.Groups[1].Value }
    return $null
}
function Get-Ids([string]$file) {
    if (-not $script:idCache.ContainsKey($file)) {
        $text = [regex]::Replace((Read-Utf8 $file), '<!--.*?-->', '', 'Singleline')
        $ids = @{}
        foreach ($m in [regex]::Matches($text, '\s(?:id|name)\s*=\s*"([^"]*)"', 'IgnoreCase')) { $ids[$m.Groups[1].Value] = $true }
        $script:idCache[$file] = $ids
    }
    return $script:idCache[$file]
}

# Risolve un riferimento relativo; $null se esterno/da ignorare.
function Resolve-Ref([string]$file, [string]$ref) {
    $ref = $ref.Trim()
    if ($ref -eq '' -or $ref -match '^[A-Za-z][A-Za-z0-9+.\-]*:' -or $ref.StartsWith('//')) { return $null }
    $anchor = $null
    $i = $ref.IndexOf('#')
    if ($i -ge 0) { $anchor = $ref.Substring($i + 1); $ref = $ref.Substring(0, $i) }
    $i = $ref.IndexOf('?')
    if ($i -ge 0) { $ref = $ref.Substring(0, $i) }
    $ref = [Uri]::UnescapeDataString($ref)
    if ($ref -eq '') { $target = $file }
    elseif ($ref.StartsWith('/')) { $target = [IO.Path]::GetFullPath((Join-Path $siteDir $ref.TrimStart('/'))) }
    else { $target = [IO.Path]::GetFullPath((Join-Path (Split-Path -Parent $file) $ref)) }
    return @{ Target = $target; Anchor = $anchor; Trailing = ($ref.EndsWith('/') -or $ref -eq '') }
}
function Test-Target($r, [bool]$AllowDir = $false) {
    $t = $r.Target
    if (Test-Path -LiteralPath $t -PathType Container) {
        $idx = Join-Path $t 'index.html'
        if (Test-Path -LiteralPath $idx -PathType Leaf) { return $idx }
        if ($AllowDir) { return $t }
        return $null
    }
    if (Test-Path -LiteralPath $t -PathType Leaf) { return $t }
    return $null
}

# --- Pagine del sito ---
$pages = @()
if (Test-Path $siteDir) { $pages = @(Get-ChildItem -Path $siteDir -Recurse -File -Filter '*.html') }

foreach ($page in $pages) {
    $file = $page.FullName
    $text = Strip-Html (Read-Utf8 $file)

    foreach ($m in [regex]::Matches($text, '<(a|link|img|script|source|iframe)\b[^>]*>', 'IgnoreCase')) {
        $tag = $m.Value
        $kind = $m.Groups[1].Value.ToLower()
        $attrName = if ($kind -in 'a', 'link') { 'href' } else { 'src' }
        $ref = Get-Attr $tag $attrName

        if ($kind -eq 'img') {
            if ($null -eq $ref) { Add-Problem $file "<img> senza src"; continue }
            if ($null -eq (Get-Attr $tag 'alt')) { Add-Problem $file "immagine senza alt: $ref" }
            if ($null -eq (Get-Attr $tag 'width')) { Add-Problem $file "immagine senza width: $ref" }
            if ($null -eq (Get-Attr $tag 'height')) { Add-Problem $file "immagine senza height: $ref" }
        }
        if ($null -eq $ref) { continue }
        $r = Resolve-Ref $file $ref
        if ($null -eq $r) { continue }
        $dest = Test-Target $r
        if ($null -eq $dest) { Add-Problem $file "$kind $attrName non risolto: $ref"; continue }
        if ($r.Anchor -and $dest -like '*.html' -and $kind -eq 'a') {
            $ids = Get-Ids $dest
            if (-not $ids.ContainsKey([Uri]::UnescapeDataString($r.Anchor))) { Add-Problem $file "ancora mancante: $ref" }
        }
    }

    # Parita' it/en e link di cambio lingua
    $rel = (Rel $file)
    $m = [regex]::Match($rel, '^site/(it|en)/(.+)$')
    if ($m.Success) {
        $lang = $m.Groups[1].Value
        $other = if ($lang -eq 'it') { 'en' } else { 'it' }
        $twin = [IO.Path]::GetFullPath((Join-Path $siteDir "$other/$($m.Groups[2].Value)"))
        if (-not (Test-Path -LiteralPath $twin -PathType Leaf)) { Add-Problem $file "manca la gemella $(Rel $twin)" }

        $nav = [regex]::Match($text, '<nav\b[^>]*class="[^"]*\blang-switch\b[^"]*"[^>]*>.*?</nav>', 'Singleline,IgnoreCase')
        if ($text -match '<meta\s[^>]*http-equiv="refresh"') { continue }   # pagina di reindirizzamento\n        if (-not $nav.Success) { Add-Problem $file 'manca <nav class="lang-switch">'; continue }
        $sw = $null
        foreach ($a in [regex]::Matches($nav.Value, '<a\b[^>]*>', 'IgnoreCase')) {
            if ($null -ne (Get-Attr $a.Value 'hreflang')) { $sw = $a.Value; break }
        }
        if ($null -eq $sw) { Add-Problem $file 'lang-switch senza link hreflang'; continue }
        $href = Get-Attr $sw 'href'
        $r = if ($href) { Resolve-Ref $file $href } else { $null }
        if ($null -eq $r -or $r.Target.TrimEnd('\', '/') -ne $twin) { Add-Problem $file "il link di cambio lingua ($href) non punta alla gemella $(Rel $twin)" }
        if ((Get-Attr $sw 'hreflang') -ne $other) { Add-Problem $file "hreflang del cambio lingua diverso da '$other'" }
    }
}

# --- README ---
foreach ($name in 'README.md', 'README.it.md') {
    $file = Join-Path $Root $name
    if (-not (Test-Path -LiteralPath $file)) { continue }
    $text = Read-Utf8 $file
    $o = [Text.RegularExpressions.RegexOptions]'Singleline'
    $text = [regex]::Replace($text, '```.*?```', '', $o)
    $text = [regex]::Replace($text, '`[^`\n]*`', '')
    $text = [regex]::Replace($text, '<!--.*?-->', '', $o)
    $refs = New-Object System.Collections.Generic.List[object]
    foreach ($m in [regex]::Matches($text, '(!?)\[[^\]]*\]\(\s*<?([^)\s>]+)')) { $refs.Add(@{ Img = ($m.Groups[1].Value -eq '!'); Ref = $m.Groups[2].Value }) }
    foreach ($m in [regex]::Matches($text, '<(a|img)\b[^>]*>', 'IgnoreCase')) {
        $isImg = ($m.Groups[1].Value.ToLower() -eq 'img')
        $v = Get-Attr $m.Value $(if ($isImg) { 'src' } else { 'href' })
        if ($v) { $refs.Add(@{ Img = $isImg; Ref = $v }) }
    }
    foreach ($x in $refs) {
        $r = Resolve-Ref $file $x.Ref
        if ($null -eq $r) { continue }
        if ($r.Target -eq $file) { continue }   # ancora interna al README (titoli)
        $dest = Test-Target $r $true
        if ($null -eq $dest) {
            $what = if ($x.Img) { 'immagine locale non trovata' } else { 'link locale non trovato' }
            Add-Problem $file "${what}: $($x.Ref)"
        }
    }
}

if ($problems.Count -gt 0) {
    $problems | Sort-Object -Unique | ForEach-Object { Write-Output $_ }
    Write-Output ("check-site: {0} problemi" -f @($problems | Sort-Object -Unique).Count)
    exit 1
}
Write-Output "check-site: OK ($($pages.Count) pagine controllate)"
exit 0
