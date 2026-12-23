# Finto agente per gli screenshot (scripts/screenshots.ps1): disegna un'uscita nello stile di
# Claude Code o Codex, scrive transcript, sessione e statusLine finti nel profilo isolato e
# comunica lo stato a spritzer (Claude Code: `spritzer hook`; Codex: OSC 7501). Nessun account,
# nessuna rete. La scena si sceglie per pane in agents.json (SHOTS_ROOT), chiave SPRITZER_PANE.
param([string]$Agent = 'claude')

$ErrorActionPreference = 'Continue'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$out = [Console]::Out

if ($args -contains '--version' -or $Agent -eq '--version') {
    $out.WriteLine('2.1.0 (Claude Code)')
    exit 0
}

$lang = if ($env:SHOTS_LANG) { $env:SHOTS_LANG } else { 'en' }
$root = $env:SHOTS_ROOT
$paneId = $env:SPRITZER_PANE
$scenario = if ($Agent -eq 'codex') { 'codex-done' } else { 'claude-idle' }
if ($root -and (Test-Path (Join-Path $root 'agents.json'))) {
    $map = Get-Content (Join-Path $root 'agents.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    $p = $map.PSObject.Properties[[string]$paneId]
    if ($p) { $scenario = $p.Value }
}
$cwd = (Get-Location).Path

function T([string]$it, [string]$en) { if ($lang -eq 'it') { $it } else { $en } }

$E = [char]27
$reset = "$E[0m"; $bold = "$E[1m"; $dim = "$E[2m"
$orange = "$E[38;2;215;119;87m"; $green = "$E[38;2;78;186;101m"; $red = "$E[38;2;255;107;128m"
$grey = "$E[38;2;153;153;153m"; $blue = "$E[38;2;177;185;249m"; $white = "$E[38;2;255;255;255m"
$yellow = "$E[38;2;255;193;7m"; $cyan = "$E[38;2;72;150;140m"

function Get-Width { $w = 80; try { $w = [Console]::WindowWidth } catch { }; [Math]::Max($w, 30) }
$script:boxW = 76

function W([string]$s) { $out.Write($s) }
function L([string]$s = '') { $out.Write($s + "`r`n") }
function Title([string]$t) { W "$E]0;$t$E\" }
function Pad([string]$s, [int]$n) { if ($s.Length -ge $n) { $s.Substring(0, $n) } else { $s + (' ' * ($n - $s.Length)) } }
function Box([string]$color, [string[]]$lines) {
    $inner = $script:boxW - 4
    L "$color╭$('─' * ($script:boxW - 2))╮$reset"
    foreach ($l in $lines) {
        $plain = $l -replace "$E\[[0-9;]*m", ''
        if ($plain.Length -gt $inner) { $l = $plain.Substring(0, $inner - 1) + '…'; $plain = $l }
        $padding = [Math]::Max(0, $inner - $plain.Length)
        L "$color│$reset $l$(' ' * $padding) $color│$reset"
    }
    L "$color╰$('─' * ($script:boxW - 2))╯$reset"
}
function InputBox() {
    L "$grey$('─' * $script:boxW)$reset"
    L "$white>$reset "
    L "$grey$('─' * $script:boxW)$reset"
    L "  ${grey}? for shortcuts$reset"
}

# ---------- dati finti: sessione, transcript, statusLine ----------

$claudeHome = Join-Path $env:USERPROFILE '.claude'
$sid = [guid]::NewGuid().ToString()
$enc = ($cwd.TrimEnd('\', '/').ToCharArray() | ForEach-Object { if ($_ -match '[A-Za-z0-9]') { $_ } else { '-' } }) -join ''
$projDir = Join-Path $claudeHome "projects\$enc"
$transcript = Join-Path $projDir "$sid.jsonl"
$utf8 = [System.Text.UTF8Encoding]::new($false)
$script:msg = 0

function Stamp([int]$secondsAgo) { [DateTime]::UtcNow.AddSeconds(-$secondsAgo).ToString('yyyy-MM-ddTHH:mm:ss.fffZ') }
function Append([string]$file, $obj) {
    $dir = Split-Path $file
    if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Force $dir | Out-Null }
    [System.IO.File]::AppendAllText($file, ($obj | ConvertTo-Json -Depth 12 -Compress) + "`n", $utf8)
}
function UserLine([string]$text, [int]$ago) {
    Append $transcript ([ordered]@{ type = 'user'; sessionId = $sid; cwd = $cwd; timestamp = (Stamp $ago); message = @{ role = 'user'; content = $text } })
}
function AssistantLine($content, [int]$ago, [string]$model = 'claude-opus-5-5', [int]$in = 6, [int]$cacheRead = 38000, [int]$cacheNew = 1800, [int]$outTok = 420) {
    $script:msg++
    Append $transcript ([ordered]@{
        type = 'assistant'; sessionId = $sid; cwd = $cwd; timestamp = (Stamp $ago)
        message = [ordered]@{
            id = "msg_demo_$($sid.Substring(0, 8))_$($script:msg)"; model = $model; role = 'assistant'; content = @($content)
            usage = [ordered]@{ input_tokens = $in; cache_creation_input_tokens = $cacheNew; cache_read_input_tokens = $cacheRead; output_tokens = $outTok }
        }
    })
}
function TaskUse([string]$id, [string]$kind, [string]$desc, [string]$prompt, [int]$ago) {
    AssistantLine @{ type = 'tool_use'; id = $id; name = 'Task'; input = [ordered]@{ description = $desc; subagent_type = $kind; prompt = $prompt } } $ago
}
function TaskResult([string]$id, [string]$agentId, [int]$ago) {
    Append $transcript ([ordered]@{
        type = 'user'; sessionId = $sid; timestamp = (Stamp $ago); toolUseResult = @{ agentId = $agentId; status = 'completed' }
        message = @{ role = 'user'; content = @(@{ type = 'tool_result'; tool_use_id = $id; content = 'done' }) }
    })
}
function SubFile([string]$agentId, [string]$prompt, $tools, [int]$ago) {
    $f = Join-Path $projDir "$sid\subagents\agent-$agentId.jsonl"
    Append $f ([ordered]@{ type = 'user'; timestamp = (Stamp $ago); message = @{ role = 'user'; content = $prompt } })
    $i = 0
    foreach ($t in $tools) {
        $i++
        Append $f ([ordered]@{ type = 'assistant'; timestamp = (Stamp ($ago - 5 * $i)); message = [ordered]@{
            id = "msg_sub_$($agentId)_$i"; model = 'claude-sonnet-5-5'; role = 'assistant'
            content = @(@{ type = 'tool_use'; id = "toolu_sub_$($agentId)_$i"; name = $t[0]; input = $t[1] })
            usage = [ordered]@{ input_tokens = 4; cache_creation_input_tokens = 900; cache_read_input_tokens = 21000; output_tokens = 180 }
        } })
    }
}
function Session() {
    $dir = Join-Path $claudeHome 'sessions'
    New-Item -ItemType Directory -Force $dir | Out-Null
    $json = [ordered]@{ pid = $PID; sessionId = $sid; cwd = $cwd; startedAt = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() } | ConvertTo-Json -Compress
    [System.IO.File]::WriteAllText((Join-Path $dir "$PID.json"), $json, $utf8)
}
function StatusLine([double]$cost, [int]$ctxIn, [double]$ctxPct) {
    $now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    $dir = Join-Path $env:LOCALAPPDATA 'spritzer\cc'
    New-Item -ItemType Directory -Force $dir | Out-Null
    $json = [ordered]@{
        session_id = $sid; cwd = $cwd; transcript_path = $transcript
        model = @{ id = 'claude-opus-5-5'; display_name = 'Opus 5.5' }
        workspace = @{ current_dir = $cwd; project_dir = $cwd }
        cost = @{ total_cost_usd = $cost }
        context_window = [ordered]@{ total_input_tokens = $ctxIn; total_output_tokens = 5200; context_window_size = 1000000; used_percentage = $ctxPct }
        rate_limits = [ordered]@{
            five_hour = @{ used_percentage = 42; resets_at = $now + 2 * 3600 + 17 * 60 }
            seven_day = @{ used_percentage = 63; resets_at = $now + 3 * 86400 + 5 * 3600 }
        }
    } | ConvertTo-Json -Depth 6 -Compress
    [System.IO.File]::WriteAllText((Join-Path $dir "$sid.json"), $json, $utf8)
}

# Stato a spritzer con lo stesso canale degli hook di Claude Code (`spritzer.exe hook`).
function Hook([string]$event) {
    $exe = $env:SHOTS_EXE
    if (-not $exe -or -not $env:SPRITZER_HWND) { return }
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $exe
    $psi.Arguments = 'hook'
    $psi.UseShellExecute = $false
    $psi.RedirectStandardInput = $true
    $psi.CreateNoWindow = $true
    $p = [System.Diagnostics.Process]::Start($psi)
    $p.StandardInput.Write((@{ hook_event_name = $event; session_id = $sid; cwd = $cwd } | ConvertTo-Json -Compress))
    $p.StandardInput.Close()
    [void]$p.WaitForExit(5000)
}

function Welcome() {
    Box $orange @(
        "$orange✻$reset Welcome to ${bold}Claude Code$reset!",
        '',
        "  $grey/help for help, /status for your current setup$reset",
        '',
        "  ${grey}cwd: $cwd$reset"
    )
    L
}

function AskLine([string]$text) { L "$grey>$reset $text"; L }
function Bullet([string]$color, [string]$text) { L "$color●$reset $text" }
function Sub([string]$text) { L "  $grey⎿  $text$reset" }

$render = { }
$after = { }
switch ($scenario) {
    'claude-working' {
        Session
        $ask = T 'Aggiungi i codici sconto al carrello, con i test' 'Add discount codes to the cart, with tests'
        UserLine $ask 260
        AssistantLine @{ type = 'text'; text = 'ok' } 250 'claude-opus-5-5' 12 9000 31000 380
        $p1 = T 'Trova dove si calcola il totale del carrello e chi lo usa' 'Find where the cart total is computed and who uses it'
        $p2 = T 'Scrivi i test di applyDiscount per percentuale e importo fisso' 'Write applyDiscount tests for percent and fixed codes'
        $p3 = T 'Controlla il flusso di checkout con un codice non valido' 'Check the checkout flow with an invalid code'
        TaskUse 'toolu_demo_1' 'Explore' (T 'Esplora il carrello' 'Explore cart code') $p1 240
        TaskUse 'toolu_demo_2' 'general-purpose' (T 'Test degli sconti' 'Discount tests') $p2 120
        TaskUse 'toolu_demo_3' 'code-reviewer' (T 'Rivedi il checkout' 'Review checkout') $p3 60
        SubFile 'a17f3c' $p1 @(@('Grep', @{ pattern = 'total\(' }), @('Read', @{ file_path = "$cwd\src\cart.ts" })) 238
        TaskResult 'toolu_demo_1' 'a17f3c' 150
        SubFile 'b52e90' $p2 @(@('Read', @{ file_path = "$cwd\src\discounts.ts" }), @('Write', @{ file_path = "$cwd\tests\discounts.test.ts" }), @('Bash', @{ command = 'npx vitest run tests/discounts.test.ts' })) 118
        SubFile 'c08d41' $p3 @(@('Read', @{ file_path = "$cwd\src\server.ts" }), @('Grep', @{ pattern = 'findDiscount' })) 58
        AssistantLine @{ type = 'text'; text = 'working' } 20 'claude-opus-5-5' 8 64000 2400 900
        StatusLine 1.84 148000 14.8
        $after = { Hook 'UserPromptSubmit' }
        $render = {
        Title '◐ Discount codes'
        Welcome
        AskLine $ask
        Bullet $white (T 'Parto dal carrello e da dove si calcola il totale.' "I'll start from the cart and where the total is computed.")
        L
        Bullet $green "${bold}Read$reset(src/cart.ts)"
        Sub (T 'Lette 52 righe' 'Read 52 lines')
        L
        Bullet $green "${bold}Task$reset($(T 'Esplora il carrello' 'Explore cart code'))"
        Sub (T 'Fatto (2 strumenti · 18,4k token · 1m 30s)' 'Done (2 tool uses · 18.4k tokens · 1m 30s)')
        L
        Bullet $green "${bold}Update$reset(src/cart.ts)"
        Sub (T 'Aggiornato src/cart.ts con 14 aggiunte e 2 rimozioni' 'Updated src/cart.ts with 14 additions and 2 removals')
        L "      $grey27$reset   export function total(cart: Cart): number {"
        L "      $grey28$reset     const gross = subtotal(cart);"
        L "      $green29 +   if (!cart.discount) {$reset"
        L "      $green30 +     return gross;$reset"
        L "      $green31 +   }$reset"
        L "      $green32 +   return Math.max(0, gross - applyDiscount(cart.discount, gross));$reset"
        L
        Bullet $green "${bold}Task$reset($(T 'Test degli sconti' 'Discount tests'))"
        Sub 'Bash(npx vitest run tests/discounts.test.ts)'
        Bullet $green "${bold}Task$reset($(T 'Rivedi il checkout' 'Review checkout'))"
        Sub 'Grep(findDiscount)'
        L
        L "$orange✶$reset $orange$(T 'Scrivo i test…' 'Writing tests…')$reset $grey(4m 21s · ↓ 6.1k tokens · esc to interrupt)$reset"
        L
        InputBox
        }
    }
    'claude-blocked' {
        Session
        $ask = T 'Lancia i test e sistema quelli che falliscono' 'Run the tests and fix the ones that fail'
        UserLine $ask 90
        AssistantLine @{ type = 'text'; text = 'ok' } 80 'claude-opus-5-5' 10 41000 2600 300
        StatusLine 0.62 52000 5.2
        $after = { Hook 'UserPromptSubmit'; Start-Sleep -Milliseconds 400; Hook 'PermissionRequest' }
        $render = {
        Title '✳ Fix failing tests'
        Welcome
        AskLine $ask
        Bullet $white (T 'Lancio prima la suite per vedere cosa fallisce.' "I'll run the suite first to see what fails.")
        L
        Bullet $green "${bold}Bash$reset(npm test -- --reporter=dot)"
        Sub ''
        Box $blue @(
            "${bold}Bash command$reset",
            '',
            "  npm test -- --reporter=dot",
            "  $grey$(T 'Esegue la suite dei test unitari' 'Run the unit test suite')$reset",
            '',
            'Do you want to proceed?',
            "$blue❯$reset ${blue}1. Yes$reset",
            "  2. Yes, and don't ask again for ${bold}npm test$reset commands",
            '  3. No, and tell Claude what to do differently (esc)'
        )
        L "  ${grey}esc to cancel$reset"
        }
    }
    'claude-done' {
        Session
        $ask = T 'Riassumi i TODO aperti nel README' 'Summarize the open TODOs in the README'
        UserLine $ask 400
        AssistantLine @{ type = 'text'; text = 'done' } 380 'claude-sonnet-5-5' 8 22000 1200 520
        StatusLine 0.21 26000 2.6
        $after = { Hook 'UserPromptSubmit'; Start-Sleep -Milliseconds 400; Hook 'Stop' }
        $render = {
        Title '✳ README todos'
        Welcome
        AskLine $ask
        Bullet $green "${bold}Read$reset(README.md)"
        Sub (T 'Lette 41 righe' 'Read 41 lines')
        L
        Bullet $white (T 'Nel README restano due attività aperte:' 'Two items are still open in the README:')
        L
        L (T '  1. Codici sconto — `src/discounts.ts` esiste ma il carrello non lo usa ancora.' '  1. Discount codes — `src/discounts.ts` exists but the cart does not use it yet.')
        L (T '  2. Ricevute via email — nessun codice ancora.' '  2. Email receipts — no code yet.')
        L
        L (T '  Vuoi che parta dai codici sconto?' '  Want me to start with the discount codes?')
        L
        InputBox
        }
    }
    'claude-idle' {
        Session
        $render = { Title '✳ Claude Code'; Welcome; InputBox }
    }
    'codex-done' {
        $render = {
        Title 'codex'
        W "$E]7501;state=working:app=codex$E\"
        L "$bold>_ OpenAI Codex$reset (v0.80.0)"
        L
        L "${grey}model:$reset     gpt-5.5 high"
        L "${grey}directory:$reset $cwd"
        L
        L "$cyan›$reset $(T 'Rendi stabile il test degli ordini che a volte fallisce' 'Make the flaky orders test reliable')"
        L
        L "$bold•$reset ${bold}Explored$reset"
        L "  $grey└ Read orders.ts, orders.test.ts$reset"
        L "$bold•$reset ${bold}Ran$reset npx vitest run tests/orders.test.ts"
        L "  $grey└ ✓ 12 passed (480ms)$reset"
        L
        L (T '• Il test dipendeva dall''ora di sistema: ora usa un orologio finto.' '• The test depended on the system clock; it now uses a fake timer.')
        L
        L "$grey─ $(T 'Lavorato per 1m 12s' 'Worked for 1m 12s') ─$reset"
        L
        L "$cyan›$reset ${grey}$(T 'Chiedi a Codex di fare qualcosa' 'Ask Codex to do anything')$reset"
        L
        L "  ${grey}⏎ send   ⇧⏎ newline   ⌃T transcript   ⌃C quit$reset"
        W "$E]7501;state=done:app=codex$E\"
        }
    }
    'codex-working' {
        $render = {
        Title 'codex'
        W "$E]7501;state=working:app=codex$E\"
        L "$bold>_ OpenAI Codex$reset (v0.80.0)"
        L
        L "${grey}model:$reset     gpt-5.5 high"
        L "${grey}directory:$reset $cwd"
        L
        L "$cyan›$reset $(T 'Aggiungi la paginazione a /api/orders' 'Add pagination to /api/orders')"
        L
        L "$bold•$reset ${bold}Explored$reset"
        L "  $grey└ Read server.ts, orders.ts$reset"
        L "$bold•$reset ${bold}Edited$reset src/orders.ts $green(+9$reset $red-2$reset)"
        L
        L "$cyan◦$reset $(T 'Aggiorno i test' 'Updating tests') $grey(38s • esc to interrupt)$reset"
        }
    }
}

# Disegna, comunica lo stato e ridisegna da capo quando il pane cambia larghezza (split, editor
# aperto accanto): i riquadri restano interi invece di andare a capo.
function Draw {
    $script:width = Get-Width
    $script:boxW = [Math]::Min($script:width - 2, 76)
    W "$E[2J$E[3J$E[H"
    & $render
}
W "$E[?2004h"
Draw
& $after
while ($true) {
    Start-Sleep -Milliseconds 300
    if ((Get-Width) -ne $script:width) { Start-Sleep -Milliseconds 200; Draw }
}
