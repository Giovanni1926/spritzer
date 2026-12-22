# Prepara gli asset di una release in dist\ (gli stessi passi di .github/workflows/release.yml):
#   test, regole fra i livelli, build release, THIRD-PARTY-NOTICES.md, zip, SHA256SUMS.txt,
#   install.ps1 e (con -GplSources) i sorgenti GPL.
#
# Uso, dopo `. .\dev.ps1`:
#   .\scripts\package.ps1 [-SkipTests] [-GplSources]
# Prova dell'installer in locale:
#   python -m http.server 8000 -d dist
#   $env:SPRITZER_BASE_URL='http://127.0.0.1:8000'; .\install.ps1
param(
    [switch]$SkipTests,
    [switch]$GplSources
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root

function Invoke-Native([string]$what, [scriptblock]$cmd) {
    & $cmd
    if ($LASTEXITCODE -ne 0) { throw "$what fallito (codice $LASTEXITCODE)" }
}

# --- Versione: Cargo.toml e VERSIONINFO devono coincidere (e col tag, se c'è) ----------------
$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$rc = Get-Content assets\spritzer.rc -Raw
if ($rc -notmatch ('VALUE "ProductVersion", "' + [regex]::Escape($version) + '"')) {
    throw "assets\spritzer.rc (VERSIONINFO) non riporta la versione $version di Cargo.toml."
}
$tag = $env:GITHUB_REF_NAME
if ($tag -and $tag -like 'v*' -and $tag -ne "v$version") {
    throw "Il tag $tag non corrisponde alla versione $version di Cargo.toml."
}
"spritzer $version"

# --- Test, livelli, build -------------------------------------------------------------------
if (-not $SkipTests) {
    Invoke-Native 'cargo test' { cargo test --locked }
}
Invoke-Native 'check-layers' { pwsh -NoProfile -File scripts\check-layers.ps1 }
Invoke-Native 'cargo build' { cargo build --release --locked }

$targetDir = $env:CARGO_TARGET_DIR
if (-not $targetDir) { $targetDir = Join-Path $root 'target' }
$exe = Join-Path $targetDir 'release\spritzer.exe'
if (-not (Test-Path $exe)) { throw "$exe non trovato." }
$sqlExe = Join-Path $targetDir 'release\spritzer-sql.exe'
if (-not (Test-Path $sqlExe)) { throw "$sqlExe non trovato." }

# Il runtime C deve essere statico (.cargo/config.toml): niente vcruntime140.dll.
$dumpbin = Get-Command dumpbin -ErrorAction SilentlyContinue
if (-not $dumpbin) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path $vswhere) {
        $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        $cand = Get-ChildItem -Path (Join-Path $vs 'VC\Tools\MSVC') -Recurse -Filter dumpbin.exe -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -like '*Hostx64\x64*' } | Select-Object -First 1
        if ($cand) { $dumpbin = $cand.FullName }
    }
} else { $dumpbin = $dumpbin.Source }
if ($dumpbin) {
    foreach ($bin in @($exe, $sqlExe)) {
        $binName = Split-Path $bin -Leaf
        $deps = & $dumpbin /nologo /dependents $bin | Where-Object { $_ -match '^\s+\S+\.dll\s*$' } | ForEach-Object { $_.Trim() }
        "${binName}: DLL importate: $($deps -join ', ')"
        $bad = $deps | Where-Object { $_ -match '^(vcruntime|msvcp|ucrtbase|api-ms-win-crt)' }
        if ($bad) { throw "$binName dipende dal runtime C dinamico: $($bad -join ', ')" }
    }
} else {
    Write-Warning 'dumpbin non trovato: controllo del runtime C statico saltato.'
}

# --- Avvisi di terze parti --------------------------------------------------------------------
$dist = Join-Path $root 'dist'
if (Test-Path $dist) { Remove-Item $dist -Recurse -Force }
New-Item -ItemType Directory -Path $dist | Out-Null
$crates = Join-Path $dist 'crates.md'
Invoke-Native 'cargo about' { cargo about generate --locked --fail --target x86_64-pc-windows-msvc -o $crates about.hbs }
$notices = (Get-Content docs\legal\THIRD-PARTY-EXTRA.md -Raw -Encoding utf8).TrimEnd() + "`n`n" + (Get-Content $crates -Raw -Encoding utf8)
# Si tiene una copia nella radice del repo (link di README e NOTICE), uguale a quella dello zip.
[IO.File]::WriteAllText((Join-Path $root 'THIRD-PARTY-NOTICES.md'), $notices.Replace("`r`n", "`n"))
Remove-Item $crates

# --- Zip ---------------------------------------------------------------------------------------
$name = "spritzer-$version-x86_64-pc-windows-msvc"
$stage = Join-Path $dist $name
New-Item -ItemType Directory -Path $stage, (Join-Path $stage 'licenses\unkernel'), (Join-Path $stage 'licenses\dictionary-it') | Out-Null
Copy-Item $exe, $sqlExe, LICENSE, NOTICE, THIRD-PARTY-NOTICES.md, uninstall.ps1 -Destination $stage
Copy-Item assets\unkernel\LICENSE, assets\unkernel\LICENSE-MIT, assets\unkernel\THIRD-PARTY.md -Destination (Join-Path $stage 'licenses\unkernel')
Copy-Item assets\spell\README_it_IT.txt, assets\spell\AUTHORS_it_IT.txt -Destination (Join-Path $stage 'licenses\dictionary-it')
$zip = Join-Path $dist "$name.zip"
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
Remove-Item $stage -Recurse -Force
Copy-Item install.ps1 -Destination $dist

# --- Sorgenti GPL ----------------------------------------------------------------------------
if ($GplSources) {
    & (Join-Path $PSScriptRoot 'fetch-gpl-sources.ps1') -OutDir $dist
}

# --- SHA256SUMS.txt -------------------------------------------------------------------------
$sums = Get-ChildItem $dist -File | Where-Object Name -ne 'SHA256SUMS.txt' | Sort-Object Name | ForEach-Object {
    '{0}  {1}' -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $_.Name
}
[IO.File]::WriteAllText((Join-Path $dist 'SHA256SUMS.txt'), (($sums -join "`n") + "`n"))

''
"Asset in ${dist}:"
Get-ChildItem $dist -File | ForEach-Object { '  {0,-50} {1,10:N0} byte' -f $_.Name, $_.Length }
