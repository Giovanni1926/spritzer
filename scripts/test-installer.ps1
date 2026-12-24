# Prova dell'installer in locale, senza rete ne' registro di Windows: verifica che installazione
# e aggiornamento sostituiscano solo i file del programma e lascino intatti dati utente e indici.
#
# Uso, dopo `. .\dev.ps1`:
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\test-installer.ps1
#
# L'installer viene eseguito con LOCALAPPDATA/APPDATA temporanei e con Invoke-WebRequest
# sostituita da una copia locale; SPRITZER_NO_SHORTCUT/NO_PATH/NO_UNINSTALL_ENTRY saltano
# collegamenti, PATH e registro.
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$base = Join-Path ([IO.Path]::GetTempPath()) ("spritzer-installer-test-" + [Guid]::NewGuid().ToString('N'))
$dist = Join-Path $base 'dist'
$appData = Join-Path $base 'AppData'
$localData = Join-Path $base 'LocalAppData'

function Assert-True($cond, [string]$msg) {
    if (-not $cond) { throw "Prova fallita: $msg" }
}

function Write-Spx([string]$Path, [uint16]$Version) {
    $b = New-Object byte[] 32
    $magic = [Text.Encoding]::ASCII.GetBytes('SPX1')
    [Array]::Copy($magic, 0, $b, 0, 4)
    $b[4] = [byte]($Version -band 0xFF)
    $b[5] = [byte](($Version -shr 8) -band 0xFF)
    [IO.File]::WriteAllBytes($Path, $b)
}

function New-Package([string]$version, [string]$marker) {
    $stage = Join-Path $base "stage-$version"
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    Set-Content -Path (Join-Path $stage 'spritzer.exe') -Value "exe-$marker" -NoNewline -Encoding Ascii
    Set-Content -Path (Join-Path $stage 'uninstall.ps1') -Value "# uninstall-$marker" -NoNewline -Encoding Ascii
    $zipName = "spritzer-$version-x86_64-pc-windows-msvc.zip"
    $zip = Join-Path $dist $zipName
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -Force
    $hash = (Get-FileHash -Path $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    return "$hash  $zipName"
}

function Get-DataSnapshot([string]$appDir, [string]$appName, [string]$localDir, [string]$localName) {
    $h = @{}
    foreach ($r in @(@($appDir, $appName), @($localDir, $localName))) {
        $d = Join-Path $r[0] $r[1]
        if (Test-Path $d) {
            Get-ChildItem -Path $d -Recurse -File | ForEach-Object {
                $rel = $_.FullName.Substring($base.Length).ToLowerInvariant()
                $h[$rel] = (Get-FileHash -Path $_.FullName -Algorithm SHA256).Hash
            }
        }
    }
    return $h
}

function Compare-Snapshot([hashtable]$a, [hashtable]$b, [string]$when) {
    Assert-True ($a.Count -eq $b.Count) "${when}: numero di file dati cambiato ($($a.Count) -> $($b.Count))"
    foreach ($k in $a.Keys) {
        Assert-True ($b.ContainsKey($k)) "${when}: file dati sparito $k"
        Assert-True ($a[$k] -eq $b[$k]) "${when}: contenuto di $k cambiato"
    }
}

try {
    New-Item -ItemType Directory -Path $dist -Force | Out-Null

    # Due pacchetti: uno per l'installazione, uno per l'aggiornamento.
    $sums = @(
        (New-Package '1.0.0' '1.0.0'),
        (New-Package '1.0.1' '1.0.1')
    )
    Set-Content -Path (Join-Path $dist 'SHA256SUMS.txt') -Value $sums -Encoding Ascii

    # Dati utente e indici finti gia' presenti prima dell'installazione (come in un aggiornamento).
    $installDir = Join-Path $localData 'Programs\spritzer'
    New-Item -ItemType Directory -Path $installDir -Force | Out-Null
    Set-Content -Path (Join-Path $installDir 'spritzer.exe') -Value 'exe-vecchia' -NoNewline -Encoding Ascii
    $roaming = Join-Path $appData 'spritzer'
    $local = Join-Path $localData 'spritzer'
    $indexDir = Join-Path $local 'index'
    New-Item -ItemType Directory -Path $roaming, $indexDir -Force | Out-Null
    Set-Content -Path (Join-Path $roaming 'config.toml') -Value "[update]`nupdate_check = true`n" -Encoding Ascii
    Set-Content -Path (Join-Path $roaming 'layout.json') -Value '{"workspaces":[]}' -Encoding Ascii
    Set-Content -Path (Join-Path $local 'mcp.json') -Value '{"port":0}' -Encoding Ascii
    # Formato .spx compatibile (SPX1, versione 2) e checkpoint .spx.part.
    Write-Spx (Join-Path $indexDir '0123456789abcdef.spx') 2
    Write-Spx (Join-Path $indexDir 'fedcba9876543210.spx.part') 2

    $harness = Join-Path $base 'run-install.ps1'
    @'
param([string]$Root, [string]$Dist, [string]$Local, [string]$App, [string]$Version)
$ErrorActionPreference = 'Stop'
$env:LOCALAPPDATA = $Local
$env:APPDATA = $App
$env:SPRITZER_BASE_URL = 'http://test.invalid'
$env:SPRITZER_VERSION = $Version
$env:SPRITZER_NO_SHORTCUT = '1'
$env:SPRITZER_NO_PATH = '1'
$env:SPRITZER_NO_UNINSTALL_ENTRY = '1'
function Invoke-WebRequest {
    param($Uri, $OutFile, [switch]$UseBasicParsing)
    $name = Split-Path $Uri -Leaf
    Copy-Item -Path (Join-Path $Dist $name) -Destination $OutFile -Force
}
& (Join-Path $Root 'install.ps1')
'@ | Set-Content -Path $harness -Encoding Ascii

    function Run-Install([string]$version) {
        & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $harness -Root $root -Dist $dist -Local $localData -App $appData -Version $version
        if ($LASTEXITCODE -ne 0) { throw "installazione $version fallita (codice $LASTEXITCODE)" }
    }

    $before = Get-DataSnapshot $appData 'spritzer' $localData 'spritzer'
    Run-Install '1.0.0'
    $exe = Join-Path $installDir 'spritzer.exe'
    Assert-True ((Get-Content -Path $exe -Raw).Trim() -eq 'exe-1.0.0') 'installazione: spritzer.exe non sostituito'
    Assert-True ((Get-Content -Path (Join-Path $installDir 'uninstall.ps1') -Raw).Trim() -eq '# uninstall-1.0.0') 'installazione: uninstall.ps1 non copiato'
    Compare-Snapshot $before (Get-DataSnapshot $appData 'spritzer' $localData 'spritzer') 'installazione'

    # Aggiornamento: sostituisce solo il programma e lascia intatti dati, indice .spx e .part.
    Run-Install '1.0.1'
    Assert-True ((Get-Content -Path $exe -Raw).Trim() -eq 'exe-1.0.1') 'aggiornamento: spritzer.exe non aggiornato'
    Assert-True ((Get-Content -Path (Join-Path $installDir 'uninstall.ps1') -Raw).Trim() -eq '# uninstall-1.0.1') 'aggiornamento: uninstall.ps1 non aggiornato'
    Compare-Snapshot $before (Get-DataSnapshot $appData 'spritzer' $localData 'spritzer') 'aggiornamento'

    Write-Host 'Installer: installazione e aggiornamento lasciano intatti dati e indici.' -ForegroundColor Green
} finally {
    Remove-Item -Path $base -Recurse -Force -ErrorAction SilentlyContinue
}
