# Controlla le regole di dipendenza Entity-Boundary-Control (docs/ARCHITETTURA.md).
# Uso: .\scripts\check-layers.ps1     (codice di uscita 1 se una regola è violata)
#
# 1. entity/ non usa control, boundary né API di sistema (windows, webview2).
# 2. control/ e boundary/ (tranne boundary/platform/) non usano API di sistema né il modulo
#    `win32`: passano dai moduli neutri riesportati da `boundary::platform`.
$ErrorActionPreference = 'Stop'
$src = Join-Path (Split-Path $PSScriptRoot) 'src'
$sys = 'windows::|webview2_com|webview2_windows|std::os::windows|platform::win32'
$rules = @(
    @{ Name = 'entity -> control/boundary/sistema'; Dir = 'entity'; Pattern = "crate::(control|boundary)|$sys" },
    @{ Name = 'control -> sistema'; Dir = 'control'; Pattern = $sys },
    @{ Name = 'boundary fuori da platform -> sistema'; Dir = 'boundary'; Pattern = $sys }
)
$bad = 0
foreach ($r in $rules) {
    $files = Get-ChildItem (Join-Path $src $r.Dir) -Recurse -Filter *.rs |
        Where-Object { $_.FullName -notlike '*\boundary\platform\*' }
    foreach ($f in $files) {
        $rel = $f.FullName.Substring($src.Length + 1)
        foreach ($m in (Select-String -CaseSensitive -Path $f.FullName -Pattern $r.Pattern)) {
            $line = $m.Line.Trim()
            # Commenti e documentazione possono citare i nomi.
            if ($line.StartsWith('//')) { continue }
            "[{0}] {1}:{2}: {3}" -f $r.Name, $rel, $m.LineNumber, $line
            $bad++
        }
    }
}
# Avviso (non cambia il codice di uscita): file di src/ oltre $maxLines righe, contate fino al
# blocco `#[cfg(test)]` di primo livello.
$maxLines = 1500
$big = foreach ($f in (Get-ChildItem $src -Recurse -Filter *.rs)) {
    $n = 0
    foreach ($l in [IO.File]::ReadLines($f.FullName)) {
        if ($l.StartsWith('#[cfg(test)]')) { break }
        $n++
    }
    if ($n -gt $maxLines) { [pscustomobject]@{ Lines = $n; File = $f.FullName.Substring($src.Length + 1) } }
}
if ($big) {
    "Avviso: file oltre $maxLines righe (test esclusi):"
    foreach ($b in ($big | Sort-Object Lines -Descending)) { "  {0,6}  {1}" -f $b.Lines, $b.File }
    ''
}
if ($bad) {
    "`n$bad violazioni delle regole fra i livelli."
    exit 1
}
'Regole fra i livelli rispettate.'
