# Compila la base comune delle target (C:\dev\target\_base): dev.ps1 la copia nella target di ogni
# worktree nuovo, che cosi' ricompila solo spritzer e non le dipendenze.
# Da lanciare prima di avviare agenti in parallelo; se la base e' gia' aggiornata non fa nulla.
# Va rifatta quando cambiano Cargo.lock, .cargo/config.toml o la versione di Rust (lo controlla
# da solo). Uso: .\scripts\build-base.ps1 [-Force]
param([switch]$Force)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$saved = @{}
foreach ($n in 'CARGO_TARGET_DIR', 'CARGO_BUILD_JOBS') { $saved[$n] = [Environment]::GetEnvironmentVariable($n) }
Push-Location $root
$lock = $null
try {
    $SpritzerNoSeed = $true   # dev.ps1: qui niente copia della base
    . (Join-Path $root 'dev.ps1')
    $base = 'C:\dev\target\_base'
    $ready = Join-Path $base '.ready'
    $key = Get-SpritzerBaseKey $root
    if (-not $Force -and (Test-Path $ready) -and ((Get-Content $ready -Raw).Trim() -eq $key)) {
        "Base gia' aggiornata: $base"
        return
    }
    New-Item -ItemType Directory -Force $base | Out-Null
    # Una sola compilazione della base per volta; il file si libera alla chiusura del processo.
    try { $lock = [IO.File]::Open((Join-Path $base '.lock'), 'OpenOrCreate', 'ReadWrite', 'None') }
    catch { throw "Un'altra build-base.ps1 e' in corso." }
    # Senza .ready dev.ps1 non copia: nessun worktree parte da una base a meta'.
    if (Test-Path $ready) { Remove-Item $ready -Force }
    $env:CARGO_TARGET_DIR = $base
    $env:CARGO_BUILD_JOBS = '8'
    foreach ($a in @(@('check', '--all-targets'), @('build'), @('test', '--no-run'))) {
        "cargo $a"
        & cargo @a --locked --quiet
        if ($LASTEXITCODE -ne 0) { throw "cargo $a fallito ($LASTEXITCODE): base non pronta" }
    }
    # Via tutto cio' che riguarda spritzer: con i suoi fingerprint cargo potrebbe credere gia'
    # compilati sorgenti diversi. Restano solo le dipendenze.
    $dbg = Join-Path $base 'debug'
    $dirs = @("$dbg\incremental", "$dbg\examples")
    $dirs += Get-ChildItem "$dbg\.fingerprint", "$dbg\build" -Directory -Filter 'spritzer-*' | ForEach-Object FullName
    $dirs | Where-Object { Test-Path $_ } | ForEach-Object { Remove-Item $_ -Recurse -Force }
    Get-ChildItem $dbg, "$dbg\deps" -File | Where-Object { $_.Name -match '^(lib)?spritzer' } | Remove-Item -Force
    Set-Content $ready $key -Encoding ascii
    $size = (Get-ChildItem $base -Recurse -File | Measure-Object Length -Sum).Sum / 1GB
    "Base pronta: $base ($([math]::Round($size, 1)) GB)"
} finally {
    if ($lock) { $lock.Dispose() }
    foreach ($n in $saved.Keys) { [Environment]::SetEnvironmentVariable($n, $saved[$n]) }
    Pop-Location
}
