# Migra features/FEATURES.md sulle issue GitHub (modello in scripts/features-gh.ps1).
#
# Uso:
#   .\scripts\features-to-github.ps1            prova: stampa cosa farebbe, non chiama GitHub
#   .\scripts\features-to-github.ps1 -Apply     crea label, issue, sub-issue, dipendenze e stati
#   -OnlyOpen                                   solo le voci ancora da fare (niente [X] ne' scartate)
#
# Si puo' rilanciare: le issue gia' presenti (stesso titolo, label `feature`) si riusano, sub-issue
# e dipendenze gia' presenti si saltano. Serve `gh` autenticato con permesso di scrittura sulle issue.
#
# Corrispondenze:
#   ## Sezione                 -> label area:<sezione>
#   - [ ] Titolo               -> issue aperta (con `implementata` se ha discendenti gia' [X])
#   - [X] Titolo               -> issue chiusa (completed)
#   (da verificare)            -> label da-recensire
#   [ ] ~~Titolo~~ (scartata: motivo) -> issue chiusa (not planned) + commento col motivo
#   figlio indentato           -> sub-issue del padre
#   (dipende da: A; B)         -> "blocked by" A e B (per titolo)
#   - Dove: / - Come:          -> corpo della issue
#   (nota lunga in fondo)      -> «Nota» nel corpo
param(
    [switch]$Apply,
    [switch]$OnlyOpen,
    [string]$Path = (Join-Path (Split-Path $PSScriptRoot) 'features\FEATURES.md')
)
. (Join-Path $PSScriptRoot 'features-gh.ps1')

# ---------- lettura dell'albero ----------
$items = New-Object System.Collections.Generic.List[object]
$section = $null
$stack = @{}
foreach ($line in [IO.File]::ReadAllLines($Path, $script:FgUtf8)) {
    if ($line -match '^## (.+?)\s*$') { $section = $Matches[1]; $stack = @{}; continue }
    if (-not $section) { continue }
    if ($line -match '^(\s*)- \[( |x|X)\] (.+?)\s*$') {
        $level = [int]($Matches[1].Length / 2)
        $text = $Matches[3]
        $it = [pscustomobject]@{
            Title = $null; Section = $section; Level = $level; Done = ($Matches[2] -ne ' ')
            Verify = $false; Discard = $null; Deps = @(); Note = $null; Dove = $null; Come = $null
            Parent = $null; Children = (New-Object System.Collections.Generic.List[object])
            Number = $null; Id = $null; Exists = $false; HasDoneDesc = $false
        }
        if ($text -match '\s*\(da verificare\)$') { $it.Verify = $true; $text = $text -replace '\s*\(da verificare\)$', '' }
        if ($text -match '^~~(.+?)~~\s*\(scartata:\s*(.+)\)$') { $text = $Matches[1]; $it.Discard = $Matches[2] }
        if ($text -match '\s*\(dipende da:\s*((?:[^()]|\([^()]*\))+)\)') {
            $it.Deps = @($Matches[1] -split ';\s*' | ForEach-Object { $_.Trim() } | Where-Object { $_ })
            $text = ($text -replace '\s*\(dipende da:\s*(?:[^()]|\([^()]*\))+\)', '')
        }
        # Parentesi lunga in fondo al titolo: e' una nota, non parte del titolo.
        if ($text -match '^(.+?)\s*\(([^()]{40,})\)$') { $text = $Matches[1]; $it.Note = $Matches[2] }
        $it.Title = $text.Trim()
        if ($level -gt 0) {
            $p = $stack[$level - 1]
            if (-not $p) { throw "Voce senza padre (rientro sbagliato): $($it.Title)" }
            $it.Parent = $p; $p.Children.Add($it)
        }
        $stack[$level] = $it
        foreach ($k in @($stack.Keys)) { if ($k -gt $level) { $stack.Remove($k) } }
        $items.Add($it)
        continue
    }
    if ($line -match '^(\s*)- (Dove|Come): (.+)$') {
        $owner = $stack[[int](($Matches[1].Length - 2) / 2)]
        if ($owner) { if ($Matches[2] -eq 'Dove') { $owner.Dove = $Matches[3] } else { $owner.Come = $Matches[3] } }
    }
}

# Controlli: titoli unici, dipendenze risolte, discendenti fatti.
$byTitle = @{}
$problems = @()
foreach ($it in $items) {
    if ($byTitle.ContainsKey($it.Title)) { $problems += "Titolo ripetuto: $($it.Title)" } else { $byTitle[$it.Title] = $it }
    if ($it.Title.Length -gt 250) { $problems += "Titolo oltre 250 caratteri: $($it.Title.Substring(0, 60))..." }
}
foreach ($it in $items) {
    foreach ($d in $it.Deps) { if (-not $byTitle.ContainsKey($d)) { $problems += "Dipendenza non trovata in «$($it.Title)»: $d" } }
    if ($it.Done) { $p = $it.Parent; while ($p) { $p.HasDoneDesc = $true; $p = $p.Parent } }
}

# -OnlyOpen: solo le voci da fare; le dipendenze verso voci fatte o scartate sono gia' soddisfatte.
if ($OnlyOpen -and -not $problems) {
    $items = New-Object System.Collections.Generic.List[object] (, [object[]]@($items | Where-Object { -not $_.Done -and -not $_.Discard }))
    foreach ($it in $items) {
        $it.Deps = @($it.Deps | Where-Object { $t = $byTitle[$_]; -not $t.Done -and -not $t.Discard })
        if ($it.Parent -and ($it.Parent.Done -or $it.Parent.Discard)) { $it.Parent = $null }
    }
}

function Get-Labels($it) {
    $l = @('feature', (Get-AreaSlug $it.Section))
    if ($it.Verify) { $l += 'da-recensire' }
    if (-not $it.Done -and -not $it.Discard -and $it.HasDoneDesc) { $l += 'implementata' }
    return $l
}

function Get-Body($it) {
    $b = @()
    if ($it.Dove) { $b += "**Dove:** $($it.Dove)"; $b += '' }
    if ($it.Come) { $b += "**Come:** $($it.Come)"; $b += '' }
    if ($it.Note) { $b += "**Nota:** $($it.Note)"; $b += '' }
    $b += '---'
    $b += "_Migrata da ``features/FEATURES.md``, sezione «$($it.Section)»._"
    return ($b -join "`n")
}

function Get-StateText($it) {
    if ($it.Discard) { return "scartata ($($it.Discard))" }
    if ($it.Done) { return 'chiusa' }
    return 'aperta'
}

# ---------- prova ----------
if (-not $Apply) {
    foreach ($it in $items) {
        $deps = if ($it.Deps) { '  <- bloccata da: ' + ($it.Deps -join '; ') } else { '' }
        '{0}- {1}  [{2}] {{{3}}}{4}' -f ('  ' * $it.Level), $it.Title, (Get-StateText $it), ((Get-Labels $it) -join ', '), $deps
    }
    ''
    $areas = @($items | ForEach-Object { Get-AreaSlug $_.Section } | Sort-Object -Unique)
    'Issue: {0} (aperte {1}, chiuse {2}, scartate {3}); sub-issue: {4}; dipendenze: {5}; aree: {6}' -f $items.Count,
        @($items | Where-Object { -not $_.Done -and -not $_.Discard }).Count, @($items | Where-Object { $_.Done }).Count,
        @($items | Where-Object { $_.Discard }).Count, @($items | Where-Object { $_.Parent }).Count,
        (($items | ForEach-Object { $_.Deps.Count } | Measure-Object -Sum).Sum), ($areas -join ', ')
    if ($problems) { ''; 'Problemi da sistemare prima di -Apply:'; $problems | ForEach-Object { "  - $_" }; exit 1 }
    ''
    'Nessuna modifica fatta. Rilancia con -Apply per creare le issue.'
    exit 0
}

# ---------- applicazione ----------
if ($problems) { $problems | ForEach-Object { "  - $_" }; throw 'Sistema i problemi elencati prima di -Apply.' }
$repo = Get-FeatureRepo
"Repository: $repo"
Initialize-FeatureLabels $repo @($items | ForEach-Object { Get-AreaSlug $_.Section })

$existing = @{}
foreach ($i in Get-FeatureIssues $repo) { if (-not $existing.ContainsKey($i.title)) { $existing[$i.title] = $i } }

foreach ($it in $items) {
    if ($existing.ContainsKey($it.Title)) {
        $e = $existing[$it.Title]; $it.Number = $e.number; $it.Id = $e.id; $it.Exists = $true
        "= #$($it.Number) $($it.Title)"
        continue
    }
    $r = New-FeatureIssue $repo $it.Title (Get-Body $it) (Get-Labels $it)
    $it.Number = $r.number; $it.Id = $r.id
    "+ #$($it.Number) $($it.Title)"
    Start-Sleep -Milliseconds 700   # limite secondario di GitHub sulla creazione di contenuti
}

foreach ($it in $items | Where-Object { $_.Parent }) {
    Add-SubIssue $repo $it.Parent.Number $it.Id
    "  #$($it.Number) sotto #$($it.Parent.Number)"
}
foreach ($it in $items | Where-Object { $_.Deps }) {
    foreach ($d in $it.Deps) {
        Add-BlockedBy $repo $it.Number $byTitle[$d].Id
        "  #$($it.Number) bloccata da #$($byTitle[$d].Number)"
    }
}

# Stati per ultimi, dai figli verso i padri.
foreach ($it in ($items | Sort-Object Level -Descending)) {
    if ($it.Exists) { continue }
    if ($it.Discard) { Close-Feature $repo $it.Number -Discard $it.Discard; "  #$($it.Number) scartata"; continue }
    if ($it.Done) {
        Invoke-Gh @('api', "repos/$repo/issues/$($it.Number)", '-X', 'PATCH') -Body @{ state = 'closed'; state_reason = 'completed' } | Out-Null
        "  #$($it.Number) chiusa"
    }
}
''
'Migrazione completata. Albero su GitHub:'
Show-FeatureTree $repo
