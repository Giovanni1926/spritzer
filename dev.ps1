# Ambiente di sviluppo per spritzer. Uso: . .\dev.ps1 ; poi cargo build / cargo test / cargo run
# - Zig 0.15.2: richiesto dal commit di Ghostty fissato da libghostty-vt-sys 0.2.2 (herdr-core usa 0.16, non serve qui).
# - CARGO_TARGET_DIR fuori da OneDrive per evitare lentezza e lock della sincronizzazione,
#   e diverso per ogni worktree (C:\dev\target\<nome-worktree>): build parallele su worktree
#   diversi non si contendono il lock di cargo ne' si sovrascrivono l'eseguibile.
# - sccache (RUSTC_WRAPPER): cache di compilazione condivisa fra tutti i worktree (SCCACHE_DIR),
#   così le dipendenze pesanti (windows, merman, rusqlite, oracledb, ...) si compilano una volta
#   sola per tutta la macchina. Il crate spritzer usa invece la compilazione incrementale (non
#   passa dalla cache): CARGO_INCREMENTAL non va impostata, cargo la attiva da solo per il codice
#   del repository e mai per le dipendenze, e sccache rifiuta CARGO_INCREMENTAL=1.
# - base comune: se la target del worktree non esiste ancora, si copia C:\dev\target\_base
#   (la compila scripts\build-base.ps1), così un worktree nuovo ricompila solo spritzer.
# - nei worktree secondari (agenti in parallelo) 3 job e priorità bassa: 4 agenti stanno nei
#   12 thread e la macchina resta usabile. Nel repository principale 8 job.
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
    # Il default (10G) si riempie con le dipendenze di piu' worktree: le voci vecchie vengono
    # buttate fuori e le dipendenze (opt-level 2) si ricompilano. Letto all'avvio del server:
    # dopo una modifica serve `sccache --stop-server`.
    $env:SCCACHE_CACHE_SIZE = '40G'
} else {
    Write-Warning 'sccache non trovato: build senza cache condivisa (winget install Mozilla.sccache)'
}
$root = (git -C $PSScriptRoot rev-parse --show-toplevel 2>$null)
if (-not $root) { $root = $PSScriptRoot }
$wt = Split-Path $root -Leaf
$env:CARGO_TARGET_DIR = "C:\dev\target\$wt"
# Shell che avevano caricato il dev.ps1 di prima (incrementale spento).
Remove-Item Env:CARGO_INCREMENTAL -ErrorAction SilentlyContinue

function Get-SpritzerBaseKey([string]$Root) {
    # Da cosa dipende la base: dipendenze, opzioni di compilazione e versione di Rust.
    $text = (Get-Content "$Root\Cargo.lock", "$Root\.cargo\config.toml") -join "`n"
    $sha = [Security.Cryptography.SHA256]::Create()
    $hash = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($text))) -replace '-'
    "$hash $(rustc --version)"
}

$gitDir = (git -C $root rev-parse --git-dir 2>$null)
$isWorktree = $gitDir -and ($gitDir -ne (git -C $root rev-parse --git-common-dir 2>$null))
if ($isWorktree) {
    $env:CARGO_BUILD_JOBS = '3'
    # I processi figli (cargo, rustc, link) ereditano la priorità.
    try { (Get-Process -Id $PID).PriorityClass = 'BelowNormal' } catch {}
} else {
    $env:CARGO_BUILD_JOBS = '8'
}

if ($isWorktree -and -not $SpritzerNoSeed -and -not (Test-Path $env:CARGO_TARGET_DIR)) {
    $baseDir = 'C:\dev\target\_base'
    if (Test-Path "$baseDir\.ready") {
        if ((Get-Content "$baseDir\.ready" -Raw).Trim() -ne (Get-SpritzerBaseKey $root)) {
            Write-Warning 'Base comune non aggiornata: parte delle dipendenze si ricompila (scripts\build-base.ps1 la rifa).'
        }
        # Copia in una cartella provvisoria e rinomina: una copia interrotta non lascia una target a meta'.
        $seed = "$env:CARGO_TARGET_DIR.seed-$PID"
        robocopy $baseDir $seed /E /COPY:DAT /DCOPY:DAT /MT:8 /R:2 /W:1 /XF .ready .lock /NFL /NDL /NJH /NJS /NP | Out-Null
        if ($LASTEXITCODE -lt 8 -and (Test-Path "$baseDir\.ready")) {
            try { [IO.Directory]::Move($seed, $env:CARGO_TARGET_DIR) } catch {}
        } else {
            Write-Warning 'Copia della base comune non riuscita: si parte da una target vuota.'
        }
        if (Test-Path $seed) { Remove-Item $seed -Recurse -Force }
        $global:LASTEXITCODE = 0   # robocopy usa 1-7 anche quando riesce
    } else {
        Write-Warning 'Base comune assente: si compilano anche le dipendenze (scripts\build-base.ps1).'
    }
}
if ($env:RUSTC_WRAPPER) {
    "zig $(zig version) | $(cargo --version) | sccache $(sccache --version) | worktree $wt | target $env:CARGO_TARGET_DIR | cache $env:SCCACHE_DIR ($env:SCCACHE_CACHE_SIZE) | jobs $env:CARGO_BUILD_JOBS"
} else {
    "zig $(zig version) | $(cargo --version) | sccache assente | worktree $wt | target $env:CARGO_TARGET_DIR | jobs $env:CARGO_BUILD_JOBS"
}
