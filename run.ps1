# Compila e avvia spritzer. Uso: .\run.ps1          (release)
#                               .\run.ps1 -Debug   (build di debug)
param([switch]$Debug)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'dev.ps1')
Push-Location $PSScriptRoot
try {
    if ($Debug) { cargo build; $cfg = 'debug' }
    else        { cargo build --release; $cfg = 'release' }
    if ($LASTEXITCODE -ne 0) { throw "cargo build fallito ($LASTEXITCODE)" }
    $exe = Join-Path $env:CARGO_TARGET_DIR "$cfg\spritzer.exe"
    Start-Process $exe
} finally { Pop-Location }
