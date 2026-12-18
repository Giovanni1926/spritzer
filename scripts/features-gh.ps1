# Funzioni per gestire le feature di Spritzer come issue GitHub (label `feature`).
# Uso: . .\scripts\features-gh.ps1   (poi le funzioni qui sotto; serve `gh` autenticato)
#
# Modello (vedi .agents/skills/implements-features/SKILL.md):
# - una feature = una issue con label `feature` e `area:<sezione>`; corpo con **Dove:** e **Come:**;
# - figlio = sub-issue del padre (il padre e' prerequisito del figlio);
# - legame fra rami = dipendenza "blocked by";
# - stato: aperta = da fare; aperta + `implementata` = lavoro proprio del padre fatto, figli aperti;
#   chiusa (completed) + `da-recensire` = fatta, in attesa di recensione visiva; chiusa senza label =
#   recensita; chiusa (not planned) = scartata, motivo nel commento;
# - review: il corpo dice «**Review visiva:** si» (cambia cio' che l'utente vede) o «**Review visiva:** no»
#   (nessun modo visivo di provarla: si chiude direttamente, fidandosi dei test automatici unitari e
#   orchestration). Senza la riga vale il default: review visiva.
# Tutte le chiamate passano da `gh api` con JSON in un file: niente problemi di virgolette o
# accenti negli argomenti di PowerShell 5.1.

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
$script:FgUtf8 = New-Object System.Text.UTF8Encoding $false

$FeatureLabels = @(
    @{ name = 'feature'; color = '1d76db'; description = 'Feature di Spritzer' },
    @{ name = 'da-recensire'; color = 'fbca04'; description = 'Implementata, in attesa di recensione visiva' },
    @{ name = 'implementata'; color = '0e8a16'; description = 'Lavoro proprio fatto, sotto-feature ancora aperte' }
)

function Invoke-Gh {
    # Esegue gh con gli argomenti dati; con -Body invia l'oggetto come JSON (--input).
    param([string[]]$GhArgs, $Body, [switch]$AllowFail)
    $tmp = $null
    if ($null -ne $Body) {
        $tmp = [IO.Path]::GetTempFileName()
        [IO.File]::WriteAllText($tmp, ($Body | ConvertTo-Json -Depth 10 -Compress), $script:FgUtf8)
        $GhArgs = $GhArgs + @('--input', $tmp)
    }
    try {
        $prevEap = $ErrorActionPreference
        if ($AllowFail) { $ErrorActionPreference = 'Continue' }
        $out = & gh @GhArgs 2>&1
        $code = $LASTEXITCODE
    } finally {
        if ($AllowFail) { $ErrorActionPreference = $prevEap }
        if ($tmp) { Remove-Item $tmp -Force }
    }
    $text = ($out | ForEach-Object { "$_" }) -join "`n"
    if ($code -ne 0) {
        if ($AllowFail) { return $null }
        throw "gh $($GhArgs -join ' ') -> $text"
    }
    return $text
}

function Get-FeatureRepo {
    # owner/nome del repository di origin.
    if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
        throw 'GitHub CLI (gh) non trovata: installala con `winget install GitHub.cli` e poi `gh auth login`.'
    }
    return (Invoke-Gh @('repo', 'view', '--json', 'nameWithOwner', '--jq', '.nameWithOwner')).Trim()
}

function Get-AreaSlug([string]$section) {
    $s = $section.ToLowerInvariant().Normalize([Text.NormalizationForm]::FormD)
    $s = -join ($s.ToCharArray() | Where-Object { [Globalization.CharUnicodeInfo]::GetUnicodeCategory($_) -ne 'NonSpacingMark' })
    return 'area:' + (($s -replace '[^a-z0-9]+', '-').Trim('-'))
}

function Initialize-FeatureLabels([string]$Repo, [string[]]$Areas) {
    $all = @($FeatureLabels) + @($Areas | Sort-Object -Unique | ForEach-Object { @{ name = $_; color = 'c5def5'; description = 'Area delle feature' } })
    foreach ($l in $all) {
        Invoke-Gh @('label', 'create', $l.name, '--repo', $Repo, '--color', $l.color, '--description', $l.description, '--force') | Out-Null
    }
}

function Get-FeatureIssues([string]$Repo) {
    # Tutte le issue `feature` (aperte e chiuse): number, id, title, state, state_reason, labels.
    $lines = Invoke-Gh @('api', '--paginate', "repos/$Repo/issues?state=all&labels=feature&per_page=100",
        '--jq', '.[] | select(.pull_request == null) | {number, id, title, state, state_reason, labels: [.labels[].name]} | @json')
    if (-not $lines) { return @() }
    return @($lines -split "`n" | Where-Object { $_ } | ForEach-Object { $_ | ConvertFrom-Json })
}

function New-FeatureIssue {
    # Crea la issue e restituisce {number, id}.
    param([string]$Repo, [string]$Title, [string]$Body, [string[]]$Labels)
    $r = Invoke-Gh @('api', "repos/$Repo/issues", '-X', 'POST', '--jq', '{number, id} | @json') -Body @{ title = $Title; body = $Body; labels = $Labels }
    return $r | ConvertFrom-Json
}

function Get-FeatureId([string]$Repo, [int]$Number) {
    # Id interno della issue (diverso dal numero): serve a sub-issue e dipendenze.
    return [long](Invoke-Gh @('api', "repos/$Repo/issues/$Number", '--jq', '.id')).Trim()
}

function Set-FeatureBody([string]$Repo, [int]$Number, [string]$Body) {
    Invoke-Gh @('api', "repos/$Repo/issues/$Number", '-X', 'PATCH') -Body @{ body = $Body } | Out-Null
}

function Get-SubIssueIds([string]$Repo, [int]$Number) {
    $r = Invoke-Gh @('api', '--paginate', "repos/$Repo/issues/$Number/sub_issues?per_page=100", '--jq', '.[] | {number, id, state} | @json')
    if (-not $r) { return @() }
    return @($r -split "`n" | Where-Object { $_ } | ForEach-Object { $_ | ConvertFrom-Json })
}

function Add-SubIssue([string]$Repo, [int]$Parent, [long]$ChildId) {
    if ((Get-SubIssueIds $Repo $Parent | ForEach-Object { $_.id }) -contains $ChildId) { return }
    Invoke-Gh @('api', "repos/$Repo/issues/$Parent/sub_issues", '-X', 'POST') -Body @{ sub_issue_id = $ChildId } | Out-Null
}

function Get-BlockedBy([string]$Repo, [int]$Number) {
    $r = Invoke-Gh @('api', '--paginate', "repos/$Repo/issues/$Number/dependencies/blocked_by?per_page=100", '--jq', '.[] | {number, id, state} | @json')
    if (-not $r) { return @() }
    return @($r -split "`n" | Where-Object { $_ } | ForEach-Object { $_ | ConvertFrom-Json })
}

function Add-BlockedBy([string]$Repo, [int]$Number, [long]$BlockerId) {
    if ((Get-BlockedBy $Repo $Number | ForEach-Object { $_.id }) -contains $BlockerId) { return }
    Invoke-Gh @('api', "repos/$Repo/issues/$Number/dependencies/blocked_by", '-X', 'POST') -Body @{ issue_id = $BlockerId } | Out-Null
}

function Add-FeatureComment([string]$Repo, [int]$Number, [string]$Text) {
    Invoke-Gh @('api', "repos/$Repo/issues/$Number/comments", '-X', 'POST') -Body @{ body = $Text } | Out-Null
}

function Set-FeatureLabels([string]$Repo, [int]$Number, [string[]]$Add, [string[]]$Remove) {
    if ($Add) { Invoke-Gh @('api', "repos/$Repo/issues/$Number/labels", '-X', 'POST') -Body @{ labels = $Add } | Out-Null }
    foreach ($l in $Remove) { Invoke-Gh @('api', "repos/$Repo/issues/$Number/labels/$l", '-X', 'DELETE') -AllowFail | Out-Null }
}

function Get-FeatureNeedsReview([string]$Repo, [int]$Number) {
    # True se la feature va recensita visivamente: il corpo non dice «**Review visiva:** no».
    $body = Invoke-Gh @('api', "repos/$Repo/issues/$Number", '--jq', '.body')
    return -not ($body -match '(?im)^\s*\*{0,2}review visiva:\*{0,2}\s*no\b')
}

function Close-Feature {
    # Chiude come completata (con `da-recensire` se -Review) o come scartata (-Discard, motivo nel commento).
    param([string]$Repo, [int]$Number, [switch]$Review, [string]$Discard)
    if ($Discard) {
        Add-FeatureComment $Repo $Number "Scartata: $Discard"
        Invoke-Gh @('api', "repos/$Repo/issues/$Number", '-X', 'PATCH') -Body @{ state = 'closed'; state_reason = 'not_planned' } | Out-Null
        return
    }
    if ($Review) { Set-FeatureLabels $Repo $Number @('da-recensire') @() }
    else { Set-FeatureLabels $Repo $Number @() @('implementata') }
    Invoke-Gh @('api', "repos/$Repo/issues/$Number", '-X', 'PATCH') -Body @{ state = 'closed'; state_reason = 'completed' } | Out-Null
}

function Get-FeatureTree([string]$Repo) {
    # Issue `feature` con padre, figli e blocchi risolti; calcola quali sono implementabili ora.
    $issues = Get-FeatureIssues $Repo
    $byNum = @{}
    foreach ($i in $issues) {
        $byNum[$i.number] = [pscustomobject]@{
            Number = $i.number; Id = $i.id; Title = $i.title; State = $i.state; Reason = $i.state_reason
            Labels = @($i.labels); Parent = $null; Children = @(); BlockedBy = @(); Ready = $false
        }
    }
    foreach ($f in $byNum.Values) {
        $f.Children = @(Get-SubIssueIds $Repo $f.Number | ForEach-Object { $_.number })
        foreach ($c in $f.Children) { if ($byNum.ContainsKey($c)) { $byNum[$c].Parent = $f.Number } }
        if ($f.State -eq 'open') { $f.BlockedBy = @(Get-BlockedBy $Repo $f.Number | ForEach-Object { $_.number }) }
    }
    $done = { param($n) $x = $byNum[$n]; $null -eq $x -or $x.State -eq 'closed' -or $x.Labels -contains 'implementata' }
    foreach ($f in $byNum.Values) {
        if ($f.State -ne 'open' -or $f.Labels -contains 'implementata') { continue }
        $parentOk = ($null -eq $f.Parent) -or (& $done $f.Parent)
        $blocksOk = -not ($f.BlockedBy | Where-Object { -not (& $done $_) })
        $f.Ready = $parentOk -and $blocksOk
    }
    return $byNum.Values | Sort-Object Number
}

function Show-FeatureTree([string]$Repo, [switch]$ReadyOnly) {
    # Stampa l'albero (o solo le feature implementabili ora).
    $tree = @(Get-FeatureTree $Repo)
    $byNum = @{}; foreach ($f in $tree) { $byNum[$f.Number] = $f }
    $mark = {
        param($f)
        if ($f.State -eq 'closed') { if ($f.Reason -eq 'not_planned') { '[~]' } elseif ($f.Labels -contains 'da-recensire') { '[X?]' } else { '[X]' } }
        elseif ($f.Labels -contains 'implementata') { if ($f.Labels -contains 'da-recensire') { '[/?]' } else { '[/]' } }
        elseif ($f.Ready) { '[>]' } else { '[ ]' }
    }
    if ($ReadyOnly) {
        $tree | Where-Object Ready | ForEach-Object { '#{0} {1}' -f $_.Number, $_.Title }
        return
    }
    $walk = {
        param($n, $depth)
        $f = $byNum[$n]
        $extra = if ($f.BlockedBy) { '  (bloccata da ' + (($f.BlockedBy | ForEach-Object { "#$_" }) -join ', ') + ')' } else { '' }
        '{0}{1} #{2} {3}{4}' -f ('  ' * $depth), (& $mark $f), $f.Number, $f.Title, $extra
        foreach ($c in $f.Children) { if ($byNum.ContainsKey($c)) { & $walk $c ($depth + 1) } }
    }
    foreach ($f in $tree | Where-Object { $null -eq $_.Parent }) { & $walk $f.Number 0 }
    ''
    'Legenda: [>] implementabile ora  [ ] in attesa  [/] padre fatto, figli aperti  [/?] padre fatto, da recensire  [X?] da recensire  [X] recensita  [~] scartata'
}

function Complete-Feature {
    # Da chiamare a implementazione compilata e testata: chiude la feature (o la marca `implementata`
    # se ha sotto-feature aperte), con `da-recensire` se serve recensione visiva (il corpo non dice
    # «**Review visiva:** no»); poi chiude i padri `implementata` rimasti senza figli aperti.
    # -Comment: riepilogo (branch, commit, come provare a mano).
    param([string]$Repo, [int]$Number, [string]$Comment)
    if ($Comment) { Add-FeatureComment $Repo $Number $Comment }
    $n = $Number
    $first = $true
    while ($n) {
        $open = @(Get-SubIssueIds $Repo $n | Where-Object { $_.state -eq 'open' })
        if ($open.Count -gt 0) {
            if ($first) {
                if (Get-FeatureNeedsReview $Repo $n) {
                    Set-FeatureLabels $Repo $n @('implementata', 'da-recensire') @()
                } else {
                    Set-FeatureLabels $Repo $n @('implementata') @()
                }
            }
            break
        }
        $issue = (Invoke-Gh @('api', "repos/$Repo/issues/$n", '--jq', '{state, labels: [.labels[].name]} | @json')) | ConvertFrom-Json
        if (-not $first -and -not ($issue.labels -contains 'implementata')) { break }
        if ($issue.state -eq 'open') {
            if (Get-FeatureNeedsReview $Repo $n) { Close-Feature $Repo $n -Review } else { Close-Feature $Repo $n }
        }
        $first = $false
        $parent = Invoke-Gh @('api', "repos/$Repo/issues/$n/parent", '--jq', '.number') -AllowFail
        $n = if ($parent) { [int]$parent.Trim() } else { $null }
    }
}

function Approve-FeatureReview {
    # Recensione visiva passata: toglie `da-recensire` e annota l'esito. -Note: cosa ha detto l'utente.
    param([string]$Repo, [int]$Number, [string]$Note)
    Add-FeatureComment $Repo $Number ("Recensita dall'utente: ok" + $(if ($Note) { " ($Note)" } else { '' }))
    Set-FeatureLabels $Repo $Number @() @('da-recensire')
}

function Reject-FeatureReview {
    # Recensione visiva non passata: riapre l'issue, toglie `da-recensire` e `implementata`
    # (torna da fare) e annota cosa non va. -Problem: cosa risulta all'utente in interfaccia.
    param([string]$Repo, [int]$Number, [string]$Problem)
    Add-FeatureComment $Repo $Number ("Recensione non passata: " + $(if ($Problem) { $Problem } else { 'non specificato' }))
    Set-FeatureLabels $Repo $Number @() @('da-recensire', 'implementata')
    Invoke-Gh @('api', "repos/$Repo/issues/$Number", '-X', 'PATCH') -Body @{ state = 'open' } | Out-Null
}

function Convert-DaVerificare {
    # Migrazione da `da-verificare` a `da-recensire`: crea la nuova label, la mette al posto della
    # vecchia su tutte le issue che ce l'hanno e cancella la vecchia label.
    param([string]$Repo)
    Initialize-FeatureLabels $Repo @()
    $issues = @(Get-FeatureIssues $Repo | Where-Object { $_.labels -contains 'da-verificare' })
    foreach ($i in $issues) {
        Set-FeatureLabels $Repo $i.number @('da-recensire') @()
        "Migrata #$($i.number)"
    }
    Invoke-Gh @('label', 'delete', 'da-verificare', '--repo', $Repo, '--yes') | Out-Null
    'Label da-verificare cancellata.'
}
