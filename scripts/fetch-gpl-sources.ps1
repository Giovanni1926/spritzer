# Scarica i sorgenti dei componenti GPL-2.0 inclusi in spritzer.exe (Linux sandbox, unkernel),
# da allegare a ogni release (GPL-2.0 §3(a)). Vedi NOTICE e assets/unkernel/README.md.
#
# Uso: .\scripts\fetch-gpl-sources.ps1 [-OutDir dist\gpl]
#
# Gli hash SHA-256 si fissano al primo scaricamento riuscito (scripts/gpl-sources.sha256): da lì
# in poi un file diverso fa fallire lo script. Quando si aggiorna unkernel, aggiornare gli URL
# qui sotto e cancellare le righe corrispondenti del file degli hash.
param([string]$OutDir = (Join-Path (Split-Path $PSScriptRoot) 'dist\gpl'))

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

# Commit di unkernel della versione inclusa (assets/unkernel/README.md: 0.3.0-261211-8c60aa6).
$unkernelCommit = '8c60aa6'
$sources = @(
    @{ Name = "unkernel-$unkernelCommit-src.tar.gz"; Url = "https://github.com/pithings/unkernel/archive/$unkernelCommit.tar.gz" },
    @{ Name = 'linux-7.3.8.tar.xz';                  Url = 'https://cdn.kernel.org/pub/linux/kernel/v7.x/linux-7.3.8.tar.xz' },
    @{ Name = 'busybox-1.37.0.tar.bz2';              Url = 'https://busybox.net/downloads/busybox-1.37.0.tar.bz2' }
)

$hashFile = Join-Path $PSScriptRoot 'gpl-sources.sha256'
$known = @{}
if (Test-Path $hashFile) {
    foreach ($l in Get-Content $hashFile) {
        if ($l -match '^([0-9a-f]{64})\s+(\S+)$') { $known[$Matches[2]] = $Matches[1] }
    }
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$changed = $false
foreach ($s in $sources) {
    $dest = Join-Path $OutDir $s.Name
    if (-not (Test-Path $dest)) {
        "scarico $($s.Url)"
        Invoke-WebRequest -Uri $s.Url -OutFile "$dest.part" -UseBasicParsing
        Move-Item "$dest.part" $dest -Force
    }
    $h = (Get-FileHash $dest -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($known.ContainsKey($s.Name)) {
        if ($known[$s.Name] -ne $h) {
            Remove-Item $dest -Force
            throw "SHA-256 di $($s.Name) diverso da quello fissato in $hashFile (atteso $($known[$s.Name]), ottenuto $h)."
        }
        "ok   $($s.Name)"
    } else {
        $known[$s.Name] = $h
        $changed = $true
        "nuovo $($s.Name) $h (fissato in $hashFile)"
    }
}
if ($changed) {
    ($known.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Value)  $($_.Name)" }) -join "`n" |
        Set-Content -Path $hashFile -Encoding ascii
}
