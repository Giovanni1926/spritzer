# Ambiente di sviluppo per spritzer. Uso: . .\dev.ps1 ; poi cargo build / cargo test / cargo run
# - Zig 0.15.2: richiesto dal commit di Ghostty fissato da libghostty-vt-sys 0.2.2 (herdr-core usa 0.16, non serve qui).
# - CARGO_TARGET_DIR fuori da OneDrive per evitare lentezza e lock della sincronizzazione.
$zig = Join-Path $env:LOCALAPPDATA 'Programs\zig\zig-x86_64-windows-0.15.2'
$cargo = Join-Path $env:USERPROFILE '.cargo\bin'
$env:Path = "$cargo;$zig;" + (($env:Path -split ';' | Where-Object { $_ -notmatch '\\zig\\zig-' }) -join ';')
$env:CARGO_TARGET_DIR = 'C:\dev\target\spritzer'
"zig $(zig version) | $(cargo --version) | target $env:CARGO_TARGET_DIR"
