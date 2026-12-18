# Ambiente di sviluppo per spritzer. Uso: . .\dev.ps1 ; poi cargo build / cargo test / cargo run
# - Zig 0.15.2: richiesto dal commit di Ghostty fissato da libghostty-vt-sys 0.2.2 (herdr-core usa 0.16, non serve qui).
# - CARGO_TARGET_DIR fuori da OneDrive per evitare lentezza e lock della sincronizzazione,
#   e diverso per ogni worktree (C:\dev\target\<nome-worktree>): build parallele su worktree
#   diversi non si contendono il lock di cargo ne' si sovrascrivono l'eseguibile.
# - sccache (RUSTC_WRAPPER): cache di compilazione condivisa fra tutti i worktree (SCCACHE_DIR),
#   così le dipendenze pesanti (windows, merman, rusqlite, oracledb, ...) si compilano una volta
#   sola per tutta la macchina. Costa la compilazione incrementale del crate root (sccache la
#   richiede: con l'incrementale le compilazioni non sono cacheabili): in dev spritzer si
#   ricompila intero a ogni edit, le dipendenze invece mai piu'.
$zig = Join-Path $env:LOCALAPPDATA 'Programs\zig\zig-x86_64-windows-0.15.2'
$cargo = Join-Path $env:USERPROFILE '.cargo\bin'
$env:Path = "$cargo;$zig;" + (($env:Path -split ';' | Where-Object { $_ -notmatch '\\zig\\zig-' }) -join ';')
$sccacheDir = $null
$sccacheCmd = Get-Command sccache -ErrorAction SilentlyContinue
if ($sccacheCmd) {
    $sccacheDir = Split-Path $sccacheCmd.Source
} else {
    # Shell nate prima dell'installazione winget: cerca l'eseguibile nel pacchetto.
    $sccacheExe = Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\Mozilla.sccache_Microsoft.Winget.Source_8wekyb3d8bbwe" -Recurse -Filter sccache.exe -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($sccacheExe) { $sccacheDir = $sccacheExe.DirectoryName }
}
if ($sccacheDir) {
    $env:Path = "$sccacheDir;" + $env:Path
    $env:RUSTC_WRAPPER = 'sccache'
    $env:SCCACHE_DIR = 'C:\dev\sccache'
    # Senza, cargo chiede a rustc la compilazione incrementale e sccache non cachea nulla.
    $env:CARGO_INCREMENTAL = '0'
} else {
    Write-Warning 'sccache non trovato: build senza cache condivisa (winget install Mozilla.sccache)'
}
$root = (git -C $PSScriptRoot rev-parse --show-toplevel 2>$null)
if (-not $root) { $root = $PSScriptRoot }
$wt = Split-Path $root -Leaf
$env:CARGO_TARGET_DIR = "C:\dev\target\$wt"
if ($env:RUSTC_WRAPPER) {
    "zig $(zig version) | $(cargo --version) | sccache $(sccache --version) | worktree $wt | target $env:CARGO_TARGET_DIR | cache $env:SCCACHE_DIR"
} else {
    "zig $(zig version) | $(cargo --version) | sccache assente | worktree $wt | target $env:CARGO_TARGET_DIR"
}
