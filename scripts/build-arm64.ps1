# Compila spritzer per Windows ARM64 (aarch64-pc-windows-msvc).
# Uso: .\scripts\build-arm64.ps1            (release)
#      .\scripts\build-arm64.ps1 -Check     (solo cargo check, non serve il linker ARM64)
#
# Requisiti (una tantum):
#   rustup target add aarch64-pc-windows-msvc
#   Visual Studio Build Tools con il componente "MSVC ARM64 build tools" (linker e librerie ARM64),
#   necessario solo per la build completa, non per -Check.
# libghostty-vt viene compilata da Zig 0.15.2 (dev.ps1), che fa cross-compilazione da sola.
param([switch]$Check)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
. (Join-Path $root 'dev.ps1')
$target = 'aarch64-pc-windows-msvc'
if (-not (rustup target list --installed | Select-String -SimpleMatch $target)) {
    throw "Target $target non installato: rustup target add $target"
}
Push-Location $root
try {
    if ($Check) { cargo check --target $target }
    else        { cargo build --release --target $target }
    if ($LASTEXITCODE -ne 0) { throw "cargo fallito ($LASTEXITCODE)" }
    if (-not $Check) {
        $release = Join-Path $env:CARGO_TARGET_DIR "$target\release"
        $bins = @((Join-Path $release 'spritzer.exe'), (Join-Path $release 'spritzer-sql.exe'))
        foreach ($b in $bins) {
            if (-not (Test-Path $b)) { throw "$b non trovato." }
        }
        $bins
    }
} finally { Pop-Location }
