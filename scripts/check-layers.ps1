# Controlla le regole di dipendenza del progetto (docs/ARCHITETTURA.md, «Regole di dipendenza»).
# Le regole stanno in .spritzer/constraints.json, versionato nel repository e letto anche da
# Spritzer: qui lo script le applica senza tenerne nessuna scritta dentro.
# Uso: .\scripts\check-layers.ps1     (codice di uscita 1 se una regola è violata)
#
# 1. forbidden_imports: nella cartella `folder` (tranne le sottocartelle in `except`) nessuna
#    riga di codice che non sia un commento `//` può corrispondere a `pattern` (espressione
#    regolare, con distinzione fra maiuscole e minuscole).
# 2. max_lines: avviso (non cambia il codice di uscita) per i file .rs di src/ oltre `limit`
#    righe, contate fino al blocco `#[cfg(test)]` di primo livello se `until_test_module` è vero.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$src = Join-Path $root 'src'
$constraintsPath = Join-Path $root '.spritzer\constraints.json'
if (-not (Test-Path -LiteralPath $constraintsPath)) {
    "File dei vincoli non trovato: $constraintsPath"
    exit 1
}
$cfg = Get-Content -Raw -Encoding UTF8 -LiteralPath $constraintsPath | ConvertFrom-Json

$bad = 0
foreach ($r in @($cfg.forbidden_imports)) {
    if ($null -eq $r) { continue }
    $name = [string]$r.name
    $dir = [string]$r.folder
    $pattern = [string]$r.pattern
    if (-not $dir -or -not $pattern) {
        throw "Regola di importazione senza folder o pattern in $constraintsPath"
    }
    $dirPath = Join-Path $root $dir
    if (-not (Test-Path -LiteralPath $dirPath)) { continue }
    $except = @($r.except | Where-Object { $_ } | ForEach-Object {
        ([string]$_).Replace('\', '/').TrimEnd('/').ToLowerInvariant()
    })
    $files = Get-ChildItem -LiteralPath $dirPath -Recurse -Filter *.rs
    foreach ($f in $files) {
        $rel = $f.FullName.Substring($root.Length + 1).Replace('\', '/')
        $relLower = $rel.ToLowerInvariant()
        $skip = $false
        foreach ($e in $except) {
            if ($relLower -eq $e -or $relLower.StartsWith($e + '/')) { $skip = $true; break }
        }
        if ($skip) { continue }
        $display = ($rel -replace '^src/', '').Replace('/', '\')
        foreach ($m in (Select-String -CaseSensitive -LiteralPath $f.FullName -Pattern $pattern)) {
            $line = $m.Line.Trim()
            # Commenti e documentazione possono citare i nomi.
            if ($line.StartsWith('//')) { continue }
            "[{0}] {1}:{2}: {3}" -f $name, $display, $m.LineNumber, $line
            $bad++
        }
    }
}

$max = $cfg.max_lines
if ($null -ne $max -and $null -ne $max.limit) {
    $maxLines = [int]$max.limit
    $untilTests = $true
    if ($null -ne $max.until_test_module) { $untilTests = [bool]$max.until_test_module }
    $big = foreach ($f in (Get-ChildItem -LiteralPath $src -Recurse -Filter *.rs)) {
        $n = 0
        foreach ($l in [IO.File]::ReadLines($f.FullName)) {
            if ($untilTests -and $l.StartsWith('#[cfg(test)]')) { break }
            $n++
        }
        if ($n -gt $maxLines) { [pscustomobject]@{ Lines = $n; File = $f.FullName.Substring($src.Length + 1) } }
    }
    if ($big) {
        "Avviso: file oltre $maxLines righe (test esclusi):"
        foreach ($b in ($big | Sort-Object Lines -Descending)) { "  {0,6}  {1}" -f $b.Lines, $b.File }
        ''
    }
}

if ($bad) {
    "`n$bad violazioni delle regole fra i livelli."
    exit 1
}
'Regole fra i livelli rispettate.'
