# Pulizia dei worktree temporanei di implementazione (..\spritzer-worktree\), da fare a fine
# review (la chiama la skill review-features). Per ogni worktree:
# - se il suo HEAD e' gia' raggiungibile da develop o main e il worktree e' pulito, lo rimuove
#   (`git worktree remove`), cancella il suo branch (`git branch -D`, solo dopo il controllo di
#   merge) e la sua CARGO_TARGET_DIR dedicata (C:\dev\target\<nome-worktree>, il grosso dello
#   spazio; vedi dev.ps1);
# - altrimenti (branch non mergiato, modifiche non committate o worktree bloccato) lo salta e
#   avvisa: niente viene perso senza avviso.
# Non tocca i worktree fuori da ..\spritzer-worktree\ (C:\dev\spritzer-*, .claude/worktrees e'
# gitignorato). Uso: . .\scripts\cleanup-worktrees.ps1
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false

function Get-WorktreeDir {
    # Cartella dei worktree temporanei: sorella del repository.
    $root = (git rev-parse --show-toplevel).Trim().Replace('/', '\')
    return (Join-Path (Split-Path $root -Parent) 'spritzer-worktree')
}

function Get-AgentWorktrees {
    # Worktree sotto ..\spritzer-worktree\ da `git worktree list --porcelain`.
    $dir = Get-WorktreeDir
    $wt = @()
    $cur = $null
    foreach ($line in git worktree list --porcelain) {
        if ($line -match '^worktree (.+)$') {
            $path = $Matches[1].Replace('/', '\')
            if ($path.StartsWith($dir + '\', [StringComparison]::OrdinalIgnoreCase)) {
                $cur = [pscustomobject]@{ Path = $path; Head = $null; Branch = $null; Locked = $false }
                $wt += $cur
            } else { $cur = $null }
        } elseif ($cur) {
            if ($line -match '^HEAD (\S+)') { $cur.Head = $Matches[1] }
            elseif ($line -match '^branch refs/heads/(\S+)') { $cur.Branch = $Matches[1] }
            elseif ($line -eq 'locked') { $cur.Locked = $true }
        }
    }
    return @($wt)
}

function Test-Merged([string]$Head) {
    foreach ($ref in @('develop', 'main')) {
        git merge-base --is-ancestor $Head $ref 2>$null
        if ($LASTEXITCODE -eq 0) { return $true }
    }
    return $false
}

function Remove-TargetDir([string]$WorktreePath, [ref]$FreedMb) {
    $leaf = Split-Path $WorktreePath -Leaf
    $target = "C:\dev\target\$leaf"
    if (-not (Test-Path (Join-Path $target '.rustc_info.json'))) { return $false }
    $size = [long]((Get-ChildItem $target -Recurse -File | Measure-Object Length -Sum).Sum / 1MB)
    Remove-Item $target -Recurse -Force
    $FreedMb.Value += $size
    return $true
}

$worktrees = Get-AgentWorktrees
if (-not $worktrees) {
    'Nessun worktree temporaneo in ..\spritzer-worktree: niente da pulire.'
    return
}

$freed = [long]0
$skipped = @()
foreach ($w in $worktrees) {
    $leaf = Split-Path $w.Path -Leaf
    if ($w.Locked) { $skipped += "$leaf (bloccato)"; continue }
    if (-not (Test-Merged $w.Head)) { $skipped += "$leaf (branch `"$($w.Branch)`" non mergiato in develop o main)"; continue }
    $dirty = (git -C $w.Path status --porcelain)
    if ($dirty) { $skipped += "$leaf (modifiche non committate)"; continue }
    try {
        git worktree remove $w.Path
        if ($LASTEXITCODE -ne 0) { throw "git worktree remove fallito ($LASTEXITCODE)" }
        if ($w.Branch) { git branch -D $w.Branch | Out-Null }
        $removed = Remove-TargetDir $w.Path ([ref]$freed)
        "Rimosso $leaf" + $(if ($removed) { " (+ target dir)" } else { ' (senza target dir dedicata)' })
    } catch {
        $skipped += "$leaf (rimozione fallita: $($_.Exception.Message))"
    }
}
git worktree prune | Out-Null
$dir = Get-WorktreeDir
if ((Test-Path $dir) -and -not (Get-ChildItem $dir -Force)) { Remove-Item $dir -Force }
''
if ($freed -gt 0) { "Spazio liberato: $([math]::Round($freed / 1024, 1)) GB" }
if ($skipped) {
    "Saltati (da verificare a mano, nessuna perdita):"
    $skipped | ForEach-Object { "  - $_" }
} else {
    'Nessun worktree saltato.'
}
