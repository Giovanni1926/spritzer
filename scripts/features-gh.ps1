# Funzioni per gestire le feature di Spritzer come issue GitHub (label `feature`) con gli stati
# nativi delle issue (PlanningStatus: Todo, In progress, In review, Done; Not planned per scartate).
# Uso: . .\scripts\features-gh.ps1   (poi le funzioni qui sotto; serve `gh` autenticato)
#
# Modello (vedi .agents/skills/implements-features/SKILL.md):
# - una feature = una issue con label `feature` e `area:<sezione>`; corpo con **Dove:** e **Come:**;
# - difficolta' obbligatoria (assegnata in create-update-features, l'utente puo' cambiarla):
#   label `difficulty:easy`, `difficulty:medium`, `difficulty:hard` o `difficulty:very-hard`;
# - lo stato e' quello nativo della issue (campo `status` di GitHub):
#   Draft = bozza da analizzare (create-update-features la trasforma in feature);
#   Todo = da fare; In progress = pianificata/in lavorazione; In review = fatta, in attesa di
#   recensione visiva (issue aperta); Done = recensita, o non serve review visiva (issue chiusa);
#   Not planned = scartata (issue chiusa), motivo nel commento;
# - figlio = sub-issue del padre (il padre e' prerequisito del figlio);
# - legame fra rami = dipendenza "blocked by";
# - review: il corpo dice «**Review visiva:** si» (cambia cio' che l'utente vede) o «**Review
#   visiva:** no» (nessun modo visivo di provarla: si chiude direttamente, fidandosi dei test
#   automatici unitari e orchestration). Senza la riga vale il default: review visiva.
# Tutte le chiamate passano da `gh api` con JSON in un file: niente problemi di virgolette o
# accenti negli argomenti di PowerShell 5.1.

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
$script:FgUtf8 = New-Object System.Text.UTF8Encoding $false

$script:FeatureStatuses = @('Todo', 'In progress', 'In review', 'Done')
$script:FeatureOpenStatuses = @('Todo', 'In progress', 'In review')
$script:FeatureDiscardStatus = 'Not planned'
$script:FeatureDifficultySlugs = @('easy', 'medium', 'hard', 'very-hard')
$script:FgStatusIdCache = @{}

$FeatureLabels = @(
    @{ name = 'feature'; color = '1d76db'; description = 'Feature di Spritzer' },
    @{ name = 'difficulty:easy'; color = '0e8a16'; description = 'Difficolta feature: easy (Flash in OpenCode, Sonnet in Claude Code)' },
    @{ name = 'difficulty:medium'; color = 'fbca04'; description = 'Difficolta feature: medium (Flash in OpenCode, Sonnet in Claude Code)' },
    @{ name = 'difficulty:hard'; color = 'd93f0b'; description = 'Difficolta feature: hard (Claude Opus)' },
    @{ name = 'difficulty:very-hard'; color = 'b60205'; description = 'Difficolta feature: very hard (Claude Opus)' }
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

function Invoke-FeatureGraphQL {
    # Chiamata GraphQL (gh api graphql).
    param([string]$Query, $Variables)
    if ($null -eq $Variables) { $Variables = @{} }
    $scopeMsg = 'gh non ha gli scope necessari per gli stati delle issue: esegui `gh auth refresh -s project` e riprova.'
    try {
        $r = Invoke-Gh @('api', 'graphql', '-X', 'POST') -Body @{ query = $Query; variables = $Variables }
    } catch {
        if ("$($_.Exception.Message)" -match 'INSUFFICIENT_SCOPES|read:project|missing required scopes') { throw $scopeMsg }
        throw
    }
    $obj = $r | ConvertFrom-Json
    if ($obj.errors) {
        $msg = ($obj.errors | ForEach-Object { $_.message }) -join '; '
        if ($msg -match 'INSUFFICIENT_SCOPES|read:project') { throw $scopeMsg }
        throw "GraphQL: $msg"
    }
    return $obj.data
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

function Get-FeatureNodeId([string]$Repo, [int]$Number) {
    # Id di nodo GraphQL della issue.
    return (Invoke-Gh @('api', "repos/$Repo/issues/$Number", '--jq', '.node_id')).Trim()
}

function Get-PlanningStatusIds {
    # Hashtable nome -> id degli stati nativi delle issue del repo (Todo, In progress, In review,
    # Done, Not planned, Backlog, Draft, Duplicate).
    param([string]$Repo)
    if ($script:FgStatusIdCache.ContainsKey($Repo)) { return $script:FgStatusIdCache[$Repo] }
    $parts = $Repo -split '/', 2
    $d = Invoke-FeatureGraphQL @'
query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    planningStatuses(first: 50) { nodes { id name } }
  }
}
'@ @{ owner = $parts[0]; name = $parts[1] }
    $map = @{}
    foreach ($s in @($d.repository.planningStatuses.nodes)) { $map[$s.name] = $s.id }
    $script:FgStatusIdCache[$Repo] = $map
    return $map
}

function Get-FeatureStatusMap {
    # Hashtable numero issue -> nome dello stato nativo, per tutte le issue del repo.
    param([string]$Repo)
    $parts = $Repo -split '/', 2
    $map = @{}
    $cursor = $null
    while ($true) {
        $d = Invoke-FeatureGraphQL @'
query($owner: String!, $name: String!, $cursor: String) {
  repository(owner: $owner, name: $name) {
    issues(first: 100, after: $cursor, states: [OPEN, CLOSED]) {
      pageInfo { hasNextPage endCursor }
      nodes { number status { name } }
    }
  }
}
'@ @{ owner = $parts[0]; name = $parts[1]; cursor = $cursor }
        $conn = $d.repository.issues
        foreach ($n in @($conn.nodes)) {
            if ($n.status -and $n.status.name) { $map[[int]$n.number] = $n.status.name }
        }
        if (-not $conn.pageInfo.hasNextPage) { break }
        $cursor = $conn.pageInfo.endCursor
    }
    return $map
}

function Get-FeatureStatus {
    # Stato nativo attuale della issue (es. Todo, In progress, In review, Done, Not planned).
    param([string]$Repo, [int]$Number)
    $m = Get-FeatureStatusMap $Repo
    if ($m.ContainsKey($Number)) { return $m[$Number] }
    return $null
}

function Set-FeatureStatus {
    # Imposta lo stato nativo della issue: `Todo`, `In progress`, `In review`, `Done` o `Not planned`.
    # In review lascia la issue aperta (la riapre se era chiusa); Done la chiude completata;
    # Not planned la chiude come non pianificata.
    param([string]$Repo, [int]$Number, [string]$Status)
    $ids = Get-PlanningStatusIds $Repo
    if (-not $ids.ContainsKey($Status)) { throw "Stato nativo sconosciuto: $Status (ammessi: $($ids.Keys -join ', '))" }
    $nodeId = Get-FeatureNodeId $Repo $Number
    $r = Invoke-FeatureGraphQL @'
mutation($issueId: ID!, $statusId: ID!) {
  setIssueStatus(input: { issueId: $issueId, statusId: $statusId }) {
    issue { state stateReason status { name } }
  }
}
'@ @{ issueId = $nodeId; statusId = $ids[$Status] }
    $iss = $r.setIssueStatus.issue
    if ($Status -eq 'Done' -and $iss.state -ne 'CLOSED') {
        Invoke-Gh @('api', "repos/$Repo/issues/$Number", '-X', 'PATCH') -Body @{ state = 'closed'; state_reason = 'completed' } | Out-Null
    } elseif ($Status -eq $script:FeatureDiscardStatus -and $iss.state -ne 'CLOSED') {
        Invoke-Gh @('api', "repos/$Repo/issues/$Number", '-X', 'PATCH') -Body @{ state = 'closed'; state_reason = 'not_planned' } | Out-Null
    } elseif (($script:FeatureOpenStatuses -contains $Status) -and $iss.state -eq 'CLOSED') {
        Invoke-Gh @('api', "repos/$Repo/issues/$Number", '-X', 'PATCH') -Body @{ state = 'open' } | Out-Null
    }
}

function Get-FeatureIssues([string]$Repo) {
    # Tutte le issue `feature` (aperte e chiuse): number, id, title, state, state_reason, labels, status.
    $lines = Invoke-Gh @('api', '--paginate', "repos/$Repo/issues?state=all&labels=feature&per_page=100",
        '--jq', '.[] | select(.pull_request == null) | {number, id, title, state, state_reason, labels: [.labels[].name]} | @json')
    if (-not $lines) { return @() }
    $statuses = Get-FeatureStatusMap $Repo
    return @($lines -split "`n" | Where-Object { $_ } | ForEach-Object {
        $i = $_ | ConvertFrom-Json
        $st = $null
        if ($statuses.ContainsKey([int]$i.number)) { $st = $statuses[[int]$i.number] }
        $i | Add-Member -NotePropertyName status -NotePropertyValue $st -Force
        $i
    })
}

function Get-DraftIssues([string]$Repo) {
    # Issue aperte (di qualunque label) in stato nativo `Draft`: bozze da analizzare con
    # create-update-features per trasformarle in feature. Restituisce number, id, title, body, labels.
    $statuses = Get-FeatureStatusMap $Repo
    $draftNums = @($statuses.GetEnumerator() | Where-Object { $_.Value -eq 'Draft' } | ForEach-Object { [int]$_.Key })
    if ($draftNums.Count -eq 0) { return @() }
    $lines = Invoke-Gh @('api', '--paginate', "repos/$Repo/issues?state=open&per_page=100",
        '--jq', '.[] | select(.pull_request == null) | {number, id, title, body, labels: [.labels[].name]} | @json')
    if (-not $lines) { return @() }
    return @($lines -split "`n" | Where-Object { $_ } | ForEach-Object {
        $i = $_ | ConvertFrom-Json
        if ($draftNums -contains [int]$i.number) {
            $i | Add-Member -NotePropertyName status -NotePropertyValue 'Draft' -Force
            $i
        }
    } | Sort-Object number)
}

function Show-DraftIssues([string]$Repo) {
    # Elenca le issue in stato `Draft` (bozze da analizzare): una riga per issue.
    $drafts = @(Get-DraftIssues $Repo)
    if ($drafts.Count -eq 0) { 'Nessuna issue in stato Draft.'; return }
    $drafts | ForEach-Object { '#{0} {1}' -f $_.number, $_.title }
}

function Convert-DraftToFeature {
    # Trasforma una issue in stato `Draft` nella feature corrispondente: la stessa issue riceve
    # corpo, label (feature + area:*), difficolta' e passa allo stato `Todo` (numero e storico
    # restano). -Areas: sezioni dell'area (es. 'sql' o 'area:sql'); -Difficulty: easy, medium,
    # hard, very hard.
    param([string]$Repo, [int]$Number, [string]$Body, [string]$Difficulty, [string[]]$Areas)
    if (-not $Body) { throw 'Il corpo della feature (Dove, Come, Review visiva) e obbligatorio.' }
    $labels = @('feature')
    foreach ($a in @($Areas)) {
        if (-not $a) { continue }
        $labels += if ($a -like 'area:*') { $a } else { Get-AreaSlug $a }
    }
    Set-FeatureBody $Repo $Number $Body
    Set-FeatureLabels $Repo $Number @($labels | Select-Object -Unique) @()
    if ($Difficulty) { Set-FeatureDifficulty $Repo $Number $Difficulty }
    Set-FeatureStatus $Repo $Number 'Todo'
}

function New-FeatureIssue {
    # Crea la issue, le mette lo stato `Todo` e restituisce {number, id}.
    param([string]$Repo, [string]$Title, [string]$Body, [string[]]$Labels)
    $r = Invoke-Gh @('api', "repos/$Repo/issues", '-X', 'POST', '--jq', '{number, id} | @json') -Body @{ title = $Title; body = $Body; labels = $Labels }
    $issue = $r | ConvertFrom-Json
    Set-FeatureStatus $Repo ([int]$issue.number) 'Todo'
    return $issue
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

function ConvertTo-FeatureDifficulty([string[]]$Labels) {
    # Ricava la difficolta' dalle label difficulty:* (easy, medium, hard, very hard); $null se assente.
    $d = @($Labels | Where-Object { $_ -like 'difficulty:*' } | Select-Object -First 1)
    if ($d.Count -eq 0) { return $null }
    $slug = $d[0].Substring('difficulty:'.Length)
    if ($slug -eq 'very-hard') { return 'very hard' }
    if ($script:FeatureDifficultySlugs -contains $slug) { return $slug }
    return $null
}

function Set-FeatureDifficulty {
    # Imposta la difficolta' della feature: easy, medium, hard, very hard; -Clear la toglie.
    param([string]$Repo, [int]$Number, [string]$Difficulty, [switch]$Clear)
    $all = @($script:FeatureDifficultySlugs | ForEach-Object { "difficulty:$_" })
    $add = @()
    if (-not $Clear) {
        $slug = ($Difficulty.Trim().ToLowerInvariant() -replace '\s+', '-')
        if ($slug -notin $script:FeatureDifficultySlugs) {
            throw "Difficolta' sconosciuta: $Difficulty (ammesse: easy, medium, hard, very hard)"
        }
        $add = @("difficulty:$slug")
    }
    Set-FeatureLabels $Repo $Number $add @($all | Where-Object { $add -notcontains $_ })
}

function Get-FeatureNeedsReview([string]$Repo, [int]$Number) {
    # True se la feature va recensita visivamente: il corpo non dice «**Review visiva:** no».
    $body = Invoke-Gh @('api', "repos/$Repo/issues/$Number", '--jq', '.body')
    return -not ($body -match '(?im)^\s*\*{0,2}review visiva:\*{0,2}\s*no\b')
}

function Close-Feature {
    # Chiude come completata (stato Done) o come scartata (stato Not planned, motivo nel commento).
    param([string]$Repo, [int]$Number, [switch]$Discard)
    if ($Discard) {
        Add-FeatureComment $Repo $Number "Scartata: $Discard"
        Set-FeatureStatus $Repo $Number $script:FeatureDiscardStatus
        return
    }
    Set-FeatureStatus $Repo $Number 'Done'
}

function Get-FeatureTree([string]$Repo) {
    # Issue `feature` con padre, figli, blocchi e stato risolti; calcola quali sono implementabili ora.
    $issues = Get-FeatureIssues $Repo
    $byNum = @{}
    foreach ($i in $issues) {
        $byNum[$i.number] = [pscustomobject]@{
            Number = $i.number; Id = $i.id; Title = $i.title; State = $i.state; Reason = $i.state_reason
            Labels = @($i.labels); Status = $i.status; Difficulty = (ConvertTo-FeatureDifficulty @($i.labels))
            Parent = $null; Children = @(); BlockedBy = @(); Ready = $false
        }
    }
    foreach ($f in $byNum.Values) {
        $f.Children = @(Get-SubIssueIds $Repo $f.Number | ForEach-Object { $_.number })
        foreach ($c in $f.Children) { if ($byNum.ContainsKey($c)) { $byNum[$c].Parent = $f.Number } }
        if ($f.State -eq 'open') { $f.BlockedBy = @(Get-BlockedBy $Repo $f.Number | ForEach-Object { $_.number }) }
    }
    $done = { param($n) $x = $byNum[$n]; $null -eq $x -or $x.State -eq 'closed' -or $x.Status -eq 'In review' -or $x.Status -eq 'Done' }
    foreach ($f in $byNum.Values) {
        if ($f.State -ne 'open') { continue }
        if ($f.Status -eq 'Draft' -or $f.Status -eq 'In progress' -or $f.Status -eq 'In review' -or $f.Status -eq 'Done') { continue }
        $parentOk = ($null -eq $f.Parent) -or (& $done $f.Parent)
        $blocksOk = -not ($f.BlockedBy | Where-Object { -not (& $done $_) })
        $f.Ready = $parentOk -and $blocksOk
    }
    return $byNum.Values | Sort-Object Number
}

function Show-FeatureTree([string]$Repo, [switch]$ReadyOnly, [switch]$InProgress, [switch]$InReview) {
    # Stampa l'albero, o solo le feature implementabili ora (-ReadyOnly), o quelle In progress
    # (-InProgress), o quelle In review (-InReview).
    $tree = @(Get-FeatureTree $Repo)
    $byNum = @{}; foreach ($f in $tree) { $byNum[$f.Number] = $f }
    $mark = {
        param($f)
        if ($f.State -eq 'closed') {
            if ($f.Reason -eq 'not_planned') { '[~]' } else { '[X]' }
        }
        elseif ($f.Status -eq 'In review') { '[?]' }
        elseif ($f.Status -eq 'In progress') { '[*]' }
        elseif ($f.Status -eq 'Draft') { '[D]' }
        elseif ($f.Status -eq 'Done') { '[X]' }
        elseif ($f.Ready) { '[>]' } else { '[ ]' }
    }
    $diffText = { param($f) if ($f.Difficulty) { " [$($f.Difficulty)]" } else { '' } }
    if ($InProgress) {
        $tree | Where-Object { $_.State -eq 'open' -and $_.Status -eq 'In progress' } | ForEach-Object { '#{0} {1}{2}' -f $_.Number, $_.Title, (& $diffText $_) }
        return
    }
    if ($InReview) {
        $tree | Where-Object { $_.Status -eq 'In review' } | ForEach-Object { '#{0} {1}{2}' -f $_.Number, $_.Title, (& $diffText $_) }
        return
    }
    if ($ReadyOnly) {
        $tree | Where-Object Ready | ForEach-Object { '#{0} {1}{2}' -f $_.Number, $_.Title, (& $diffText $_) }
        return
    }
    $walk = {
        param($n, $depth)
        $f = $byNum[$n]
        $extra = if ($f.BlockedBy) { '  (bloccata da ' + (($f.BlockedBy | ForEach-Object { "#$_" }) -join ', ') + ')' } else { '' }
        '{0}{1} #{2} {3}{4}{5}' -f ('  ' * $depth), (& $mark $f), $f.Number, $f.Title, (& $diffText $f), $extra
        foreach ($c in $f.Children) { if ($byNum.ContainsKey($c)) { & $walk $c ($depth + 1) } }
    }
    foreach ($f in $tree | Where-Object { $null -eq $_.Parent }) { & $walk $f.Number 0 }
    ''
    'Legenda: [>] implementabile ora  [*] In progress  [?] In review  [ ] Todo in attesa  [D] Draft  [X] Done  [~] scartata'
    'Difficolta: [easy] [medium] [hard] [very hard]  (assente = non assegnata)'
}

function Start-Feature {
    # Porta in `In progress` le feature pianificate per questa sessione di implementazione, prima
    # di cominciarne una. -Numbers: tutte quelle pianificate (anche quelle che si faranno piu' tardi).
    param([string]$Repo, [int[]]$Numbers)
    foreach ($n in $Numbers) { Set-FeatureStatus $Repo $n 'In progress' }
}

function Stop-Feature {
    # Riporta a `Todo` una feature che non si completa in questa sessione (fatta in parte, non
    # realizzabile, rinviata); -Reason finisce in un commento.
    param([string]$Repo, [int]$Number, [string]$Reason)
    if ($Reason) { Add-FeatureComment $Repo $Number $Reason }
    Set-FeatureStatus $Repo $Number 'Todo'
}

function Complete-Feature {
    # Da chiamare a implementazione compilata e testata: se serve recensione visiva (il corpo non
    # dice «**Review visiva:** no») mette la feature `In review` (issue aperta); altrimenti la
    # mette `Done` (issue chiusa). -Comment: riepilogo (branch, commit, come provare a mano).
    param([string]$Repo, [int]$Number, [string]$Comment)
    if ($Comment) { Add-FeatureComment $Repo $Number $Comment }
    if (Get-FeatureNeedsReview $Repo $Number) { Set-FeatureStatus $Repo $Number 'In review' }
    else { Set-FeatureStatus $Repo $Number 'Done' }
}

function Approve-FeatureReview {
    # Recensione visiva passata: mette lo stato `Done` (issue chiusa) e annota l'esito.
    # -Note: cosa ha detto l'utente.
    param([string]$Repo, [int]$Number, [string]$Note)
    Add-FeatureComment $Repo $Number ("Recensita dall'utente: ok" + $(if ($Note) { " ($Note)" } else { '' }))
    Set-FeatureStatus $Repo $Number 'Done'
}

function Reject-FeatureReview {
    # Recensione visiva non passata: rimette lo stato `Todo` (issue riaperta, torna da fare) e
    # annota cosa non va. -Problem: cosa risulta all'utente in interfaccia.
    param([string]$Repo, [int]$Number, [string]$Problem)
    Add-FeatureComment $Repo $Number ("Recensione non passata: " + $(if ($Problem) { $Problem } else { 'non specificato' }))
    Set-FeatureStatus $Repo $Number 'Todo'
}

function Convert-FeatureLabelsToStatuses {
    # Migrazione una tantum dalle vecchie label di stato (da-recensire, in-corso, implementata,
    # da-verificare) allo stato nativo della issue; poi cancella le vecchie label.
    param([string]$Repo)
    Initialize-FeatureLabels $Repo @()
    $issues = @(Get-FeatureIssues $Repo)
    foreach ($i in $issues) {
        if ($i.state_reason -eq 'not_planned') { continue }
        $l = @($i.labels)
        $legacy = @($l | Where-Object { $_ -in @('da-recensire', 'in-corso', 'implementata', 'da-verificare') }).Count -gt 0
        if (-not $legacy -and $i.status -and $i.status -ne 'Backlog') { continue }
        $status = if ($l -contains 'da-recensire' -or $l -contains 'da-verificare') { 'In review' }
                  elseif ($l -contains 'in-corso') { 'In progress' }
                  elseif ($l -contains 'implementata') { 'Done' }
                  else { 'Todo' }
        Set-FeatureStatus $Repo $i.number $status
        "Migrata #$($i.number) -> $status"
    }
    foreach ($l in @('in-corso', 'da-recensire', 'implementata', 'da-verificare')) {
        Invoke-Gh @('label', 'delete', $l, '--repo', $Repo, '--yes') -AllowFail | Out-Null
    }
    'Migrazione completata: stato nativo delle issue.'
}
