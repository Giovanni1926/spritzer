# Prepara la release GitHub di un modello dell'analisi della prosa (serve `gh` autenticato).
#
#   .\scripts\publish-model.ps1 CARTELLA            controlla i file e stampa le righe per models.rs
#   .\scripts\publish-model.ps1 CARTELLA -Draft     crea anche la bozza, con i file e la scheda
#   .\scripts\publish-model.ps1 CARTELLA -Publish   rende pubblica la bozza
#
# CARTELLA ha model.json, config.json, tokenizer.json e model.safetensors; il resto non si carica.
# Il tag e' il `name` di model.json e la scheda e' docs\legal\modelli\<name>.md. Una release gia'
# pubblica non si modifica mai: le versioni di Spritzer in giro ne controllano gli SHA-256. Un
# modello migliore ha un nome nuovo.
param(
    [Parameter(Mandatory = $true)][string]$Dir,
    [switch]$Draft,
    [switch]$Publish
)
$ErrorActionPreference = 'Stop'
$repo = 'Giovanni1926/spritzer'
$root = Split-Path $PSScriptRoot -Parent
$names = [ordered]@{ PROFILE = 'model.json'; CONFIG = 'config.json'; TOKENIZER = 'tokenizer.json'; WEIGHTS = 'model.safetensors' }

function Get-Sha([string]$Path) { (Get-FileHash $Path -Algorithm SHA256).Hash.ToLowerInvariant() }

function Get-Release([string]$Tag) {
    # Le bozze non hanno ancora il tag: si cercano nell'elenco.
    $all = gh release list --repo $repo --limit 200 --json 'tagName,isDraft'
    if ($LASTEXITCODE -ne 0) { throw 'gh non riesce a leggere le release' }
    $all | ConvertFrom-Json | ForEach-Object { $_ } | Where-Object { $_.tagName -eq $Tag }
}

$files = foreach ($file in $names.Values) {
    $path = Join-Path $Dir $file
    if (-not (Test-Path $path -PathType Leaf)) { throw "In $Dir manca $file" }
    (Resolve-Path $path).Path
}
$name = (Get-Content (Join-Path $Dir 'model.json') -Raw -Encoding utf8 | ConvertFrom-Json).name
# Un tag che comincia per v farebbe partire la pipeline di rilascio dell'app.
if ($name -cnotmatch '^[a-uw-z0-9][a-z0-9.-]*$') { throw "Nome non valido per una release: '$name'" }

$sums = @{}
"pub const NAME: &str = `"$name`";"
"pub const BASE_URL: &str = `"https://github.com/$repo/releases/download/$name`";"
'pub const FILES: &[Item] = &['
foreach ($const in $names.Keys) {
    $path = Join-Path $Dir $names[$const]
    $sums[$names[$const]] = Get-Sha $path
    $bytes = (Get-Item $path).Length.ToString('#,0', [Globalization.CultureInfo]::InvariantCulture).Replace(',', '_')
    "    Item { name: $const, bytes: $bytes, sha256: `"$($sums[$names[$const]])`" },"
}
'];'
if (-not ($Draft -or $Publish)) { return }

function Test-Assets {
    # Quello che c'e' su GitHub deve essere quello che l'app si aspetta.
    $tmp = Join-Path ([IO.Path]::GetTempPath()) "spritzer-modello-$PID"
    New-Item -ItemType Directory $tmp | Out-Null
    try {
        gh release download $name --repo $repo --dir $tmp
        if ($LASTEXITCODE -ne 0) { throw 'Non riesco a riscaricare i file dalla release' }
        foreach ($file in $names.Values) {
            if ((Get-Sha (Join-Path $tmp $file)) -ne $sums[$file]) { throw "$file su GitHub e' diverso da quello in $Dir" }
        }
    } finally { Remove-Item $tmp -Recurse -Force }
    'File su GitHub: identici a quelli della cartella.'
}

$release = Get-Release $name
if ($Draft) {
    if ($release) { throw "La release $name c'e' gia'" }
    $card = Join-Path $root "docs\legal\modelli\$name.md"
    if (-not (Test-Path $card)) { throw "Manca la scheda $card (origine, dati, licenze)" }
    gh release create $name --repo $repo --draft --latest=false --title "Modello $name" --notes-file $card @files
    if ($LASTEXITCODE -ne 0) { throw 'gh release create non riuscito' }
    Test-Assets
    "Bozza pronta: la vede solo chi puo' scrivere nel repository."
}
if ($Publish) {
    $release = Get-Release $name
    if (-not $release) { throw "La bozza $name non c'e': prima -Draft" }
    if (-not $release.isDraft) { throw "La release $name e' gia' pubblica" }
    Test-Assets
    $before = gh api "repos/$repo/releases/latest" --jq .tag_name
    # install.ps1 e il controllo degli aggiornamenti leggono releases/latest: deve restare l'app.
    gh release edit $name --repo $repo --draft=false --latest=false
    if ($LASTEXITCODE -ne 0) { throw 'gh release edit non riuscito' }
    $after = gh api "repos/$repo/releases/latest" --jq .tag_name
    if ($after -ne $before) { throw "releases/latest e' passata da $before a ${after}: rimettila con gh release edit $before --latest" }
    "Pubblicata. releases/latest e' ancora $after."
}
