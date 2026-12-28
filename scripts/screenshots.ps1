<#
.SYNOPSIS
  Screenshot di Spritzer per il sito e il README, in un profilo isolato con un workspace demo.

.DESCRIPTION
  Per ogni lingua e scena: crea un profilo finto (APPDATA, LOCALAPPDATA, USERPROFILE, TEMP del
  processo figlio puntati in una cartella temporanea montata con `subst` su un'unitÃ  libera, cosÃ¬ i
  percorsi a schermo sono tipo `W:\acme-shop`), scrive config.toml e layout.json della scena, avvia
  spritzer.exe, porta la finestra a 1600x1000 logici, la mette nello stato giusto (tasti e click con
  SendInput solo se Ã¨ in primo piano, finto agente con `spritzer hook`, MCP del browser) e la cattura
  con PrintWindow. Le immagini vanno in site/assets/shots/<lingua>/<scena>.webp (cwebp, vedi deps.md).
  Chiude solo l'istanza che ha avviato (per PID) e cancella la cartella temporanea.

  Durante l'esecuzione la finestra demo prende il fuoco piÃ¹ volte: non scrivere nel frattempo.

.EXAMPLE
  .\scripts\screenshots.ps1
  .\scripts\screenshots.ps1 -Scenes sql,api -Lang en
#>
param(
    # Scene da rifare (default: tutte). Nomi fissi: vedi $AllScenes.
    [string[]]$Scenes,
    [ValidateSet('it', 'en')]
    [string[]]$Lang = @('it', 'en'),
    # spritzer.exe da usare (default: build release del worktree in CARGO_TARGET_DIR o C:\dev\target\<worktree>).
    [string]$Exe,
    [ValidateRange(1, 100)]
    [int]$Quality = 80,
    # Per provare una scena in altre condizioni: tema, misura della finestra (DIP) e cartella di uscita.
    [string]$Theme = 'Catppuccin Mocha',
    [int]$Width,
    [int]$Height,
    [string]$Out,
    # Lascia la cartella temporanea e i PNG (per capire una scena che non torna).
    [switch]$KeepTemp
)

# Elenco delle scene, in ordine. I nomi sono fissi: il sito e le guide li usano.
$AllScenes = @(
    'window',           # finestra intera: explorer, editor, pane divisi con agenti
    'prompt-review',    # Prompt Cleaner: scheda Revisione con gruppi, nota aperta e segni
    'prompt-contrast',  # Prompt Cleaner: due frasi in contrasto evidenziate e la loro nota
    'prompt-after',     # Prompt Cleaner: scheda Dopo con modifiche, Annulla/Rifai e Affianca
    'prompt-narrow',    # Prompt Cleaner: finestra stretta (sotto 720 DIP), una colonna
    'prompt-template-list', # Prompt Cleaner: elenco dei template dal nome scritto
    'prompt-template-open', # Prompt Cleaner: un template aperto con richiesta e sezioni mancanti
    'prompt-file',      # Prompt Cleaner: file .prompt.md collegato con nome, numeri di riga e Salva
    'prompt-library',   # Prompt Cleaner: scheda Libreria con i prompt salvati e la ricerca
    'prompt-attachments', # Prompt Cleaner: allegati e riferimenti sotto il Prima
    'prompt-queue',     # Prompt Cleaner: pannello della coda con i prompt in attesa
    'prompt-compare',   # Prompt Cleaner: confronto fra destinazioni affiancate
    'prompt-stats',     # Prompt Cleaner: scheda Statistiche dei prompt scritti a mano
    'agents',           # pane con agenti in stati diversi (bordi colorati)
    'agents-column',    # colonna AGENTI con i subagent e il dettaglio di uno
    'usage',            # pannello consumo
    'explorer-editor',  # albero dei file ed editor
    'markdown-preview', # anteprima Markdown del README
    'pdf',              # PDF dimostrativo in sola lettura con barra di stato e zoom
    'find-file',        # Cerca file (doppio Shift) con risultati
    'sql',              # foglio SQL con la griglia dei risultati
    'api',              # richiesta .http con la risposta
    'ssh',              # scheda SSH delle impostazioni
    'browser',          # browser di debug con una nota
    'sandbox',          # Linux sandbox
    'env',              # popover $env
    'settings',         # impostazioni
    'shortcuts',        # foglio delle scorciatoie (F1)
    'first-run',        # schermata di primo avvio
    'chat-new',         # conversazione: schermata Nuova conversazione con agenti del progetto
    'chat-permission',  # conversazione: scheda di permesso sopra il campo
    'chat-delegate'     # conversazione: due deleghe in corso e le loro righe in colonna Agenti
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$repo = Split-Path $PSScriptRoot -Parent
$data = Join-Path $PSScriptRoot 'screenshots'
$shotsDir = if ($Out) { $Out } else { Join-Path $repo 'site\assets\shots' }
$LogicalW = 1600
$LogicalH = 1000
$script:shotW = $LogicalW
$script:shotH = $LogicalH

if (-not $Scenes) { $Scenes = $AllScenes }
$Scenes = @($Scenes | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
$Lang = @($Lang | ForEach-Object { $_ -split ',' } | ForEach-Object { $_.Trim() } | Where-Object { $_ })
foreach ($s in $Scenes) { if ($AllScenes -notcontains $s) { throw "Scena sconosciuta: $s (scene: $($AllScenes -join ', '))" } }

# ---------- strumenti ----------

if (-not $Exe) {
    $target = $env:CARGO_TARGET_DIR
    if (-not $target) { $target = Join-Path 'C:\dev\target' (Split-Path $repo -Leaf) }
    $Exe = Join-Path $target 'release\spritzer.exe'
}
if (-not (Test-Path $Exe)) { throw "spritzer.exe non trovato: $Exe (cargo build --release, o -Exe <percorso>)" }
$Exe = (Resolve-Path $Exe).Path

# cwebp: dal PATH o scaricato una volta da Google (libwebp, firma verificata con lo SHA-256 qui sotto).
$WebpVersion = '1.6.0'
$WebpSha256 = '48886f506b21f62e4661f0f4cbfca19800897c385128e8902542d29a950c93f1'
function Get-Cwebp {
    $cmd = Get-Command cwebp -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $cache = Join-Path $env:LOCALAPPDATA 'spritzer-dev\tools'
    $exe = Join-Path $cache "libwebp-$WebpVersion-windows-x64\bin\cwebp.exe"
    if (Test-Path $exe) { return $exe }
    New-Item -ItemType Directory -Force $cache | Out-Null
    $zip = Join-Path $cache "libwebp-$WebpVersion-windows-x64.zip"
    $url = "https://storage.googleapis.com/downloads.webmproject.org/releases/webp/libwebp-$WebpVersion-windows-x64.zip"
    Write-Host "Scarico cwebp: $url"
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
    $hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($hash -ne $WebpSha256) {
        Remove-Item $zip -Force
        throw "SHA-256 di libwebp non corrisponde ($hash): download rifiutato"
    }
    Expand-Archive $zip -DestinationPath $cache -Force
    Remove-Item $zip -Force
    if (-not (Test-Path $exe)) { throw "cwebp.exe non trovato nello zip di libwebp" }
    $exe
}
$Cwebp = Get-Cwebp

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
if (-not ('Win32Shots' -as [type])) {
    Add-Type -Path (Join-Path $data 'Win32Shots.cs') -ReferencedAssemblies System.Drawing
}
[Win32Shots]::DpiAware()

# ---------- profilo e progetto demo ----------

function Get-FreeDrive {
    $used = [IO.DriveInfo]::GetDrives() | ForEach-Object { $_.Name.Substring(0, 1).ToUpperInvariant() }
    $substed = @(subst) | ForEach-Object { if ($_ -match '^([A-Z]):') { $Matches[1] } }
    foreach ($l in 'W', 'X', 'Y', 'Z', 'V', 'U', 'T', 'S', 'R', 'Q', 'P') {
        if ($used -notcontains $l -and $substed -notcontains $l) { return $l }
    }
    throw 'Nessuna lettera di unitÃ  libera per subst'
}

$tempRoot = Join-Path ([IO.Path]::GetTempPath()) ("spritzer-shots-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $tempRoot | Out-Null
$drive = Get-FreeDrive
subst "${drive}:" $tempRoot
if ($LASTEXITCODE -ne 0) { throw "subst ${drive}: non riuscito" }
$D = "${drive}:"
$Project = "$D\acme-shop"
$Docs = "$D\acme-docs"
$UserHome = "$D\Users\demo"
$Roaming = "$UserHome\AppData\Roaming"
$Local = "$UserHome\AppData\Local"
$Temp = "$Local\Temp"
$pngDir = Join-Path $tempRoot 'png'
$script:app = $null
$script:server = $null
$script:chatFake = $null
$report = New-Object System.Collections.Generic.List[string]

function Invoke-Git([string]$dir) {
    $gitArgs = @('-C', $dir, '-c', 'user.name=Demo Developer', '-c', 'user.email=dev@example.com', '-c', 'core.autocrlf=false', '-c', 'commit.gpgsign=false') + $args
    & git @gitArgs 2>&1 | Out-Null
}

function New-DemoProject {
    Copy-Item (Join-Path $data 'project') $Project -Recurse
    # La richiesta .http punta al server locale della scena `api` (porta libera scelta adesso).
    $http = Join-Path $Project 'api\orders.http'
    [IO.File]::WriteAllText($http, ([IO.File]::ReadAllText($http) -replace 'localhost:3000', "localhost:$($script:server.Port)"), $utf8)
    # Piccolo storico git e due modifiche in corso (sezione MODIFICHE, colori nell'albero):
    # src/discounts.ts nuovo, src/cart.ts modificato.
    Invoke-Git $Project init -q -b main
    Invoke-Git $Project add -A
    Invoke-Git $Project rm -q --cached src/discounts.ts
    Invoke-Git $Project commit -q -m 'Cart, orders and SQLite schema'
    Invoke-Git $Project checkout -q -b feature/discount-codes
    $cart = Join-Path $Project 'src\cart.ts'
    [IO.File]::AppendAllText($cart, "`nexport function isEmpty(cart: Cart): boolean {`n  return cart.items.length === 0;`n}`n", (New-Object Text.UTF8Encoding $false))
    # Secondo workspace, per il selettore.
    New-Item -ItemType Directory -Force "$Docs\guides" | Out-Null
    Set-Content "$Docs\README.md" "# Acme docs`n`nGuides for the Acme Shop team.`n" -Encoding UTF8
    Set-Content "$Docs\guides\deploy.md" "# Deploy`n`n1. Tag the release.`n2. Run the pipeline.`n" -Encoding UTF8
    Invoke-Git $Docs init -q -b main
    Invoke-Git $Docs add -A
    Invoke-Git $Docs commit -q -m 'Docs skeleton'
}

# ---------- PDF dimostrativo (scena pdf) ----------

function Get-PdfEscaped([string]$s) {
    $s.Replace('\', '\\').Replace('(', '\(').Replace(')', '\)')
}
function Pdf-TextOp([int]$x, [int]$y, [int]$size, [bool]$bold, [string]$color, [string]$text) {
    $font = if ($bold) { '/F2' } else { '/F1' }
    "$color rg BT $font $size Tf $x $y Td ($(Get-PdfEscaped $text)) Tj ET"
}
function Pdf-BoxOp([int]$x, [int]$y, [int]$w, [int]$h, [string]$color) { "$color rg $x $y $w $h re f" }
function Pdf-RuleOp([int]$x1, [int]$y1, [int]$x2, [int]$y2, [string]$color) {
    "$color RG 1 w $x1 $y1 m $x2 $y2 l S"
}
function New-PdfPage([string]$title, [string]$subtitle, $ops, [int]$number, [int]$total) {
    $c = New-Object System.Collections.Generic.List[string]
    $c.Add((Pdf-BoxOp 0 772 595 70 '0.07 0.42 0.40'))
    $c.Add((Pdf-TextOp 40 806 20 $true '1 1 1' $title))
    $c.Add((Pdf-TextOp 40 784 10 $false '0.85 0.94 0.93' $subtitle))
    foreach ($o in $ops) { $c.Add($o) }
    $c.Add((Pdf-RuleOp 40 60 555 60 '0.82 0.85 0.88'))
    $c.Add((Pdf-TextOp 40 42 8 $false '0.42 0.46 0.52' 'Acme Shop - documento dimostrativo'))
    $c.Add((Pdf-TextOp 500 42 8 $false '0.42 0.46 0.52' "$number / $total"))
    ($c -join "`n")
}

# PDF A4 di 4 pagine con contenuti finti, scritto a mano (solo Helvetica standard).
function New-DemoPdf([string]$path, [string]$lang) {
    $ink = '0.12 0.15 0.2'; $muted = '0.42 0.46 0.52'; $accent = '0.07 0.42 0.40'
    $white = '1 1 1'; $soft = '0.94 0.97 0.97'; $line = '0.82 0.85 0.88'; $alt = '0.97 0.98 0.98'
    $it = $lang -eq 'it'
    $pages = @()

    # Pagina 1: panoramica e tabella.
    $o = @()
    if ($it) {
        $o += Pdf-TextOp 40 720 17 $true $ink 'Ordini e spedizioni'
        $o += Pdf-TextOp 40 694 11 $false $muted "Questa guida descrive il ciclo di un ordine in Acme Shop,"
        $o += Pdf-TextOp 40 680 11 $false $muted "dalla conferma del carrello alla consegna al cliente."
        $o += Pdf-TextOp 40 640 13 $true $ink 'In sintesi'
        $rows = @(
            @('Area', 'Responsabile', 'Tempo'),
            @('Carrello', 'Shop', 'Immediato'),
            @('Pagamento', 'Cassa', '5 minuti'),
            @('Spedizione', 'Magazzino', '2 giorni'),
            @('Resi', 'Assistenza', '14 giorni')
        )
        $o += Pdf-BoxOp 40 600 515 30 $accent
        $o += Pdf-TextOp 50 611 10 $true $white 'Area'
        $o += Pdf-TextOp 200 611 10 $true $white 'Responsabile'
        $o += Pdf-TextOp 380 611 10 $true $white 'Tempo'
        $y = 582
        for ($i = 1; $i -lt $rows.Count; $i++) {
            if ($i % 2 -eq 0) { $o += Pdf-BoxOp 40 ($y - 6) 515 26 $alt }
            $o += Pdf-TextOp 50 $y 10 $false $ink $rows[$i][0]
            $o += Pdf-TextOp 200 $y 10 $false $ink $rows[$i][1]
            $o += Pdf-TextOp 380 $y 10 $false $ink $rows[$i][2]
            $o += Pdf-RuleOp 40 ($y - 8) 555 ($y - 8) $line
            $y -= 26
        }
        $o += Pdf-BoxOp 40 360 515 110 $soft
        $o += Pdf-BoxOp 40 360 4 110 $accent
        $o += Pdf-TextOp 60 442 12 $true $accent 'Nota'
        $o += Pdf-TextOp 60 418 11 $false $ink 'Gli ordini superiori a 50 euro hanno la spedizione gratuita.'
        $o += Pdf-TextOp 60 400 11 $false $ink 'I codici sconto si applicano al totale del carrello.'
        $o += Pdf-TextOp 60 382 11 $false $ink 'Lo storico degli ordini resta disponibile per 24 mesi.'
        $o += Pdf-TextOp 40 310 13 $true $ink 'Primi passi'
        $o += Pdf-TextOp 40 282 11 $false $ink '1. Apri la sezione Ordini della colonna di sinistra.'
        $o += Pdf-TextOp 40 256 11 $false $ink '2. Scegli un ordine per vedere righe e pagamenti.'
        $o += Pdf-TextOp 40 230 11 $false $ink '3. Usa il filtro per stato e data di creazione.'
        $pages += New-PdfPage 'Manuale operativo' 'Acme Shop - guida per il team' $o 1 4
    } else {
        $o += Pdf-TextOp 40 720 17 $true $ink 'Orders and shipping'
        $o += Pdf-TextOp 40 694 11 $false $muted "This guide covers the life of an order in Acme Shop,"
        $o += Pdf-TextOp 40 680 11 $false $muted "from cart confirmation to delivery at the customer."
        $o += Pdf-TextOp 40 640 13 $true $ink 'At a glance'
        $rows = @(
            @('Area', 'Owner', 'Time'),
            @('Cart', 'Shop', 'Instant'),
            @('Payment', 'Checkout', '5 minutes'),
            @('Shipping', 'Warehouse', '2 days'),
            @('Returns', 'Support', '14 days')
        )
        $o += Pdf-BoxOp 40 600 515 30 $accent
        $o += Pdf-TextOp 50 611 10 $true $white 'Area'
        $o += Pdf-TextOp 200 611 10 $true $white 'Owner'
        $o += Pdf-TextOp 380 611 10 $true $white 'Time'
        $y = 582
        for ($i = 1; $i -lt $rows.Count; $i++) {
            if ($i % 2 -eq 0) { $o += Pdf-BoxOp 40 ($y - 6) 515 26 $alt }
            $o += Pdf-TextOp 50 $y 10 $false $ink $rows[$i][0]
            $o += Pdf-TextOp 200 $y 10 $false $ink $rows[$i][1]
            $o += Pdf-TextOp 380 $y 10 $false $ink $rows[$i][2]
            $o += Pdf-RuleOp 40 ($y - 8) 555 ($y - 8) $line
            $y -= 26
        }
        $o += Pdf-BoxOp 40 360 515 110 $soft
        $o += Pdf-BoxOp 40 360 4 110 $accent
        $o += Pdf-TextOp 60 442 12 $true $accent 'Note'
        $o += Pdf-TextOp 60 418 11 $false $ink 'Orders over 50 euros ship for free.'
        $o += Pdf-TextOp 60 400 11 $false $ink 'Discount codes apply to the cart total.'
        $o += Pdf-TextOp 60 382 11 $false $ink 'Order history is kept for 24 months.'
        $o += Pdf-TextOp 40 310 13 $true $ink 'Getting started'
        $o += Pdf-TextOp 40 282 11 $false $ink '1. Open the Orders section in the left column.'
        $o += Pdf-TextOp 40 256 11 $false $ink '2. Pick an order to see its lines and payments.'
        $o += Pdf-TextOp 40 230 11 $false $ink '3. Use the filter by status and creation date.'
        $pages += New-PdfPage 'Operations handbook' 'Acme Shop - team guide' $o 1 4
    }

    # Pagina 2: spedizioni e tracciamento.
    $o = @()
    if ($it) {
        $o += Pdf-TextOp 40 720 17 $true $ink 'Spedizioni e tracciamento'
        $o += Pdf-TextOp 40 694 11 $false $muted "Ogni pacco riceve un codice di tracciamento quando lascia il magazzino."
        $o += Pdf-TextOp 40 680 11 $false $muted "Lo stato cambia da preparazione a spedito e infine a consegnato."
        $o += Pdf-TextOp 40 640 13 $true $ink 'Stati del pacco'
        $states = @(
            @('In preparazione', 'Il magazzino sta scegliendo gli articoli.'),
            @('Spedito', 'Il corriere ha ritirato il pacco.'),
            @('In transito', 'Il pacco si trova al centro di smistamento.'),
            @('Consegnato', 'La consegna e stata firmata dal cliente.')
        )
        $y = 606
        foreach ($s in $states) {
            $o += Pdf-BoxOp 40 ($y - 2) 8 8 $accent
            $o += Pdf-TextOp 60 $y 11 $true $ink $s[0]
            $o += Pdf-TextOp 200 $y 11 $false $muted $s[1]
            $o += Pdf-RuleOp 40 ($y - 18) 555 ($y - 18) $line
            $y -= 38
        }
        $o += Pdf-TextOp 40 430 13 $true $ink 'Modificare la consegna'
        $o += Pdf-TextOp 40 404 11 $false $ink 'Prima della partenza si possono cambiare indirizzo e giorno.'
        $o += Pdf-TextOp 40 388 11 $false $ink 'Dopo la partenza il corriere propone una nuova data di consegna.'
        $o += Pdf-TextOp 40 372 11 $false $ink 'Le consegne in punti di ritiro sono gratuite.'
        $o += Pdf-BoxOp 40 230 515 100 $soft
        $o += Pdf-BoxOp 40 230 4 100 $accent
        $o += Pdf-TextOp 60 302 12 $true $accent 'Suggerimento'
        $o += Pdf-TextOp 60 278 11 $false $ink 'Controlla sempre il codice postale prima di stampare l etichetta.'
        $o += Pdf-TextOp 60 260 11 $false $ink 'Un indirizzo incompleto ferma il pacco in magazzino.'
        $pages += New-PdfPage 'Spedizioni e tracciamento' 'Acme Shop - guida per il team' $o 2 4
    } else {
        $o += Pdf-TextOp 40 720 17 $true $ink 'Shipping and tracking'
        $o += Pdf-TextOp 40 694 11 $false $muted "Every parcel gets a tracking code when it leaves the warehouse."
        $o += Pdf-TextOp 40 680 11 $false $muted "The state moves from preparing to shipped and finally to delivered."
        $o += Pdf-TextOp 40 640 13 $true $ink 'Parcel states'
        $states = @(
            @('Preparing', 'The warehouse is picking the items.'),
            @('Shipped', 'The carrier has collected the parcel.'),
            @('In transit', 'The parcel is at the sorting centre.'),
            @('Delivered', 'The delivery was signed for by the customer.')
        )
        $y = 606
        foreach ($s in $states) {
            $o += Pdf-BoxOp 40 ($y - 2) 8 8 $accent
            $o += Pdf-TextOp 60 $y 11 $true $ink $s[0]
            $o += Pdf-TextOp 200 $y 11 $false $muted $s[1]
            $o += Pdf-RuleOp 40 ($y - 18) 555 ($y - 18) $line
            $y -= 38
        }
        $o += Pdf-TextOp 40 430 13 $true $ink 'Changing the delivery'
        $o += Pdf-TextOp 40 404 11 $false $ink 'Before dispatch you can change the address and the day.'
        $o += Pdf-TextOp 40 388 11 $false $ink 'After dispatch the carrier offers a new delivery date.'
        $o += Pdf-TextOp 40 372 11 $false $ink 'Pickup point deliveries are free of charge.'
        $o += Pdf-BoxOp 40 230 515 100 $soft
        $o += Pdf-BoxOp 40 230 4 100 $accent
        $o += Pdf-TextOp 60 302 12 $true $accent 'Tip'
        $o += Pdf-TextOp 60 278 11 $false $ink 'Always check the postcode before printing the label.'
        $o += Pdf-TextOp 60 260 11 $false $ink 'An incomplete address holds the parcel in the warehouse.'
        $pages += New-PdfPage 'Shipping and tracking' 'Acme Shop - team guide' $o 2 4
    }

    # Pagina 3: resi e rimborsi.
    $o = @()
    if ($it) {
        $o += Pdf-TextOp 40 720 17 $true $ink 'Resi e rimborsi'
        $o += Pdf-TextOp 40 694 11 $false $muted "Il cliente puo chiedere un reso entro 14 giorni dalla consegna."
        $o += Pdf-TextOp 40 680 11 $false $muted "Il rimborso parte dopo il controllo del pacco in magazzino."
        $o += Pdf-TextOp 40 640 13 $true $ink 'Procedura di reso'
        $steps = @(
            @('1', 'Richiesta', 'Il cliente compila il modulo dalla pagina dell ordine.'),
            @('2', 'Etichetta', 'Spritzer prepara il codice di reso per il corriere.'),
            @('3', 'Controllo', 'Il magazzino verifica integrita e contenuto.'),
            @('4', 'Rimborso', 'Il pagamento torna sul metodo usato per l acquisto.')
        )
        $y = 604
        foreach ($s in $steps) {
            $o += Pdf-BoxOp 40 ($y - 4) 24 24 $accent
            $o += Pdf-TextOp 48 ($y + 2) 12 $true $white $s[0]
            $o += Pdf-TextOp 80 $y 11 $true $ink $s[1]
            $o += Pdf-TextOp 180 ($y - 16) 10 $false $muted $s[2]
            $y -= 48
        }
        $o += Pdf-BoxOp 40 300 515 110 $soft
        $o += Pdf-BoxOp 40 300 4 110 $accent
        $o += Pdf-TextOp 60 382 12 $true $accent 'Tempi di rimborso'
        $o += Pdf-TextOp 60 358 11 $false $ink 'Carta di credito: 3 giorni lavorativi dal controllo.'
        $o += Pdf-TextOp 60 340 11 $false $ink 'Bonifico: 5 giorni lavorativi dal controllo.'
        $o += Pdf-TextOp 60 322 11 $false $ink 'Contanti alla consegna: accredito sul conto del cliente.'
        $o += Pdf-TextOp 40 250 11 $false $muted 'I resi fuori termine vengono rifiutati e rispediti al mittente.'
        $pages += New-PdfPage 'Resi e rimborsi' 'Acme Shop - guida per il team' $o 3 4
    } else {
        $o += Pdf-TextOp 40 720 17 $true $ink 'Returns and refunds'
        $o += Pdf-TextOp 40 694 11 $false $muted "Customers can request a return within 14 days of delivery."
        $o += Pdf-TextOp 40 680 11 $false $muted "The refund starts after the warehouse checks the parcel."
        $o += Pdf-TextOp 40 640 13 $true $ink 'Return procedure'
        $steps = @(
            @('1', 'Request', 'The customer fills in the form from the order page.'),
            @('2', 'Label', 'Spritzer prepares the return code for the carrier.'),
            @('3', 'Check', 'The warehouse checks condition and contents.'),
            @('4', 'Refund', 'The payment goes back to the original method.')
        )
        $y = 604
        foreach ($s in $steps) {
            $o += Pdf-BoxOp 40 ($y - 4) 24 24 $accent
            $o += Pdf-TextOp 48 ($y + 2) 12 $true $white $s[0]
            $o += Pdf-TextOp 80 $y 11 $true $ink $s[1]
            $o += Pdf-TextOp 180 ($y - 16) 10 $false $muted $s[2]
            $y -= 48
        }
        $o += Pdf-BoxOp 40 300 515 110 $soft
        $o += Pdf-BoxOp 40 300 4 110 $accent
        $o += Pdf-TextOp 60 382 12 $true $accent 'Refund times'
        $o += Pdf-TextOp 60 358 11 $false $ink 'Credit card: 3 working days after the check.'
        $o += Pdf-TextOp 60 340 11 $false $ink 'Bank transfer: 5 working days after the check.'
        $o += Pdf-TextOp 60 322 11 $false $ink 'Cash on delivery: credited to the customer account.'
        $o += Pdf-TextOp 40 250 11 $false $muted 'Late returns are refused and sent back to the sender.'
        $pages += New-PdfPage 'Returns and refunds' 'Acme Shop - team guide' $o 3 4
    }

    # Pagina 4: contatti e assistenza.
    $o = @()
    if ($it) {
        $o += Pdf-TextOp 40 720 17 $true $ink 'Contatti e assistenza'
        $o += Pdf-TextOp 40 694 11 $false $muted "Il team di Acme Shop risponde dal lunedi al venerdi, dalle 9 alle 18."
        $o += Pdf-TextOp 40 640 13 $true $ink 'Chi contattare'
        $rows = @(
            @('Argomento', 'Canale', 'Risposta'),
            @('Ordini e pagamenti', 'ordini@acme.example', '1 giorno'),
            @('Spedizioni', 'spedizioni@acme.example', '4 ore'),
            @('Resi e rimborsi', 'resi@acme.example', '2 giorni'),
            @('Accesso al gestionale', 'supporto@acme.example', '1 giorno')
        )
        $o += Pdf-BoxOp 40 600 515 30 $accent
        $o += Pdf-TextOp 50 611 10 $true $white 'Argomento'
        $o += Pdf-TextOp 210 611 10 $true $white 'Canale'
        $o += Pdf-TextOp 410 611 10 $true $white 'Risposta'
        $y = 582
        for ($i = 1; $i -lt $rows.Count; $i++) {
            if ($i % 2 -eq 0) { $o += Pdf-BoxOp 40 ($y - 6) 515 26 $alt }
            $o += Pdf-TextOp 50 $y 10 $false $ink $rows[$i][0]
            $o += Pdf-TextOp 210 $y 10 $false $ink $rows[$i][1]
            $o += Pdf-TextOp 410 $y 10 $false $ink $rows[$i][2]
            $o += Pdf-RuleOp 40 ($y - 8) 555 ($y - 8) $line
            $y -= 26
        }
        $o += Pdf-TextOp 40 420 13 $true $ink 'Prima di scrivere'
        $o += Pdf-TextOp 40 394 11 $false $ink 'Tieni a portata di mano il numero dell ordine e il codice di tracciamento.'
        $o += Pdf-TextOp 40 378 11 $false $ink 'Allega lo screenshot dell errore se il problema riguarda il pagamento.'
        $o += Pdf-BoxOp 40 200 515 100 $soft
        $o += Pdf-BoxOp 40 200 4 100 $accent
        $o += Pdf-TextOp 60 272 12 $true $accent 'Fine del documento'
        $o += Pdf-TextOp 60 248 11 $false $ink 'Questa guida e un esempio: nomi, indirizzi e tempi sono inventati.'
        $o += Pdf-TextOp 60 230 11 $false $ink 'Per approfondire apri la guida dell editor sul sito di Spritzer.'
        $pages += New-PdfPage 'Contatti e assistenza' 'Acme Shop - guida per il team' $o 4 4
    } else {
        $o += Pdf-TextOp 40 720 17 $true $ink 'Contacts and support'
        $o += Pdf-TextOp 40 694 11 $false $muted "The Acme Shop team answers Monday to Friday, from 9 to 18."
        $o += Pdf-TextOp 40 640 13 $true $ink 'Who to contact'
        $rows = @(
            @('Topic', 'Channel', 'Reply'),
            @('Orders and payments', 'orders@acme.example', '1 day'),
            @('Shipping', 'shipping@acme.example', '4 hours'),
            @('Returns and refunds', 'returns@acme.example', '2 days'),
            @('Back-office access', 'support@acme.example', '1 day')
        )
        $o += Pdf-BoxOp 40 600 515 30 $accent
        $o += Pdf-TextOp 50 611 10 $true $white 'Topic'
        $o += Pdf-TextOp 210 611 10 $true $white 'Channel'
        $o += Pdf-TextOp 410 611 10 $true $white 'Reply'
        $y = 582
        for ($i = 1; $i -lt $rows.Count; $i++) {
            if ($i % 2 -eq 0) { $o += Pdf-BoxOp 40 ($y - 6) 515 26 $alt }
            $o += Pdf-TextOp 50 $y 10 $false $ink $rows[$i][0]
            $o += Pdf-TextOp 210 $y 10 $false $ink $rows[$i][1]
            $o += Pdf-TextOp 410 $y 10 $false $ink $rows[$i][2]
            $o += Pdf-RuleOp 40 ($y - 8) 555 ($y - 8) $line
            $y -= 26
        }
        $o += Pdf-TextOp 40 420 13 $true $ink 'Before writing'
        $o += Pdf-TextOp 40 394 11 $false $ink 'Keep the order number and the tracking code at hand.'
        $o += Pdf-TextOp 40 378 11 $false $ink 'Attach a screenshot of the error if the issue is about payment.'
        $o += Pdf-BoxOp 40 200 515 100 $soft
        $o += Pdf-BoxOp 40 200 4 100 $accent
        $o += Pdf-TextOp 60 272 12 $true $accent 'End of document'
        $o += Pdf-TextOp 60 248 11 $false $ink 'This guide is a sample: names, addresses and times are made up.'
        $o += Pdf-TextOp 60 230 11 $false $ink 'To learn more, open the Editor guide on the Spritzer website.'
        $pages += New-PdfPage 'Contacts and support' 'Acme Shop - team guide' $o 4 4
    }

    # Oggetti PDF: 1 catalogo, 2 pagine, 3.. pagine e contenuti, poi i due font.
    $objs = New-Object System.Collections.Generic.List[string]
    $kids = @()
    for ($i = 0; $i -lt $pages.Count; $i++) { $kids += "$(3 + 2 * $i) 0 R" }
    $objs.Add('<< /Type /Catalog /Pages 2 0 R >>')
    $objs.Add("<< /Type /Pages /Kids [$($kids -join ' ')] /Count $($pages.Count) >>")
    for ($i = 0; $i -lt $pages.Count; $i++) {
        $pageId = 3 + 2 * $i
        $contentId = $pageId + 1
        $objs.Add("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 11 0 R /F2 12 0 R >> >> /Contents $contentId 0 R >>")
        $stream = $pages[$i]
        $objs.Add("<< /Length $($stream.Length) >>`nstream`n$stream`nendstream")
    }
    $objs.Add('<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>')
    $objs.Add('<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>')

    $sb = New-Object Text.StringBuilder
    [void]$sb.Append("%PDF-1.4`n")
    $offsets = @()
    for ($i = 0; $i -lt $objs.Count; $i++) {
        $offsets += $sb.Length
        [void]$sb.Append("$($i + 1) 0 obj`n$($objs[$i])`nendobj`n")
    }
    $xref = $sb.Length
    [void]$sb.Append("xref`n0 $($objs.Count + 1)`n")
    [void]$sb.Append("0000000000 65535 f `n")
    foreach ($off in $offsets) { [void]$sb.Append(("{0:0000000000} 00000 n `n" -f $off)) }
    [void]$sb.Append("trailer`n<< /Size $($objs.Count + 1) /Root 1 0 R >>`nstartxref`n$xref`n%%EOF`n")

    New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null
    $enc = [Text.Encoding]::GetEncoding(28591)
    [IO.File]::WriteAllBytes($path, $enc.GetBytes($sb.ToString()))
}

$utf8 = New-Object Text.UTF8Encoding $false
function Write-Json([string]$path, $obj) {
    New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null
    [IO.File]::WriteAllText($path, ($obj | ConvertTo-Json -Depth 20), $utf8)
}
function Add-JsonLine([string]$path, $obj) {
    New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null
    [IO.File]::AppendAllText($path, ($obj | ConvertTo-Json -Depth 12 -Compress) + "`n", $utf8)
}
function Get-Encoded([string]$cwd) { ($cwd.TrimEnd('\').ToCharArray() | ForEach-Object { if ($_ -match '[A-Za-z0-9]') { $_ } else { '-' } }) -join '' }

# Storico di consumo finto degli ultimi 8 giorni (pannello consumo): transcript di Claude Code e
# rollout di Codex, con timestamp relativi ad adesso.
function New-UsageHistory {
    $rand = New-Object Random 42
    $models = @('claude-opus-5-5', 'claude-opus-5-5', 'claude-sonnet-5-5', 'claude-haiku-5-5')
    $n = 0
    foreach ($dir in @($Project, $Docs)) {
        $proj = Join-Path $UserHome ".claude\projects\$(Get-Encoded $dir)"
        for ($day = 8; $day -ge 0; $day--) {
            $sessions = if ($dir -eq $Project) { 2 } else { 1 }
            for ($s = 0; $s -lt $sessions; $s++) {
                $sid = [guid]::NewGuid().ToString()
                $file = Join-Path $proj "$sid.jsonl"
                $start = [DateTime]::UtcNow.AddDays(-$day).AddHours(-($rand.Next(1, 9)))
                if ($day -eq 0) { $start = [DateTime]::UtcNow.AddMinutes(-($rand.Next(40, 200))) }
                $msgs = $rand.Next(14, 40)
                for ($m = 0; $m -lt $msgs; $m++) {
                    $n++
                    $ts = $start.AddSeconds($m * 45)
                    if ($ts -gt [DateTime]::UtcNow) { break }
                    $model = $models[$rand.Next(0, $models.Count)]
                    Add-JsonLine $file ([ordered]@{
                        type = 'assistant'; sessionId = $sid; cwd = $dir; timestamp = $ts.ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
                        message = [ordered]@{
                            id = "msg_hist_$n"; model = $model; role = 'assistant'; content = @(@{ type = 'text'; text = '...' })
                            usage = [ordered]@{ input_tokens = $rand.Next(4, 40); cache_creation_input_tokens = $rand.Next(500, 6000); cache_read_input_tokens = $rand.Next(20000, 90000); output_tokens = $rand.Next(150, 1800) }
                        }
                    })
                }
            }
        }
    }
    # Codex: un rollout al giorno negli ultimi 5 giorni, con i limiti nell'ultimo evento.
    $total = 0
    for ($day = 5; $day -ge 0; $day--) {
        $t = [DateTime]::Now.AddDays(-$day).AddHours(-2)
        $dir = Join-Path $UserHome (".codex\sessions\{0:yyyy}\{0:MM}\{0:dd}" -f $t)
        $file = Join-Path $dir ("rollout-{0:yyyy-MM-ddTHH-mm-ss}-{1}.jsonl" -f $t, [guid]::NewGuid())
        $utc = $t.ToUniversalTime()
        Add-JsonLine $file ([ordered]@{ timestamp = $utc.ToString('yyyy-MM-ddTHH:mm:ss.fffZ'); type = 'session_meta'; payload = @{ id = [guid]::NewGuid().ToString(); cwd = $Project; cli_version = '0.80.0' } })
        Add-JsonLine $file ([ordered]@{ timestamp = $utc.ToString('yyyy-MM-ddTHH:mm:ss.fffZ'); type = 'turn_context'; payload = @{ model = 'gpt-5.5'; cwd = $Project } })
        $inTok = 0; $cached = 0; $output = 0
        for ($k = 1; $k -le 6; $k++) {
            $inTok += $rand.Next(8000, 30000); $cached += $rand.Next(5000, 20000); $output += $rand.Next(800, 4000)
            $ts = $utc.AddMinutes($k * 3)
            $now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
            Add-JsonLine $file ([ordered]@{
                timestamp = $ts.ToString('yyyy-MM-ddTHH:mm:ss.fffZ'); type = 'event_msg'
                payload = [ordered]@{
                    type = 'token_count'
                    info = [ordered]@{
                        total_token_usage = [ordered]@{ input_tokens = $inTok + $cached; cached_input_tokens = $cached; output_tokens = $output; total_tokens = $inTok + $cached + $output }
                        last_token_usage = [ordered]@{ input_tokens = 21000; cached_input_tokens = 12000; output_tokens = 1400; total_tokens = 22400 }
                        model_context_window = 400000
                    }
                    rate_limits = [ordered]@{
                        primary = [ordered]@{ used_percent = 27.0; window_minutes = 300; resets_at = $now + 3 * 3600 }
                        secondary = [ordered]@{ used_percent = 44.0; window_minutes = 10080; resets_at = $now + 4 * 86400 }
                    }
                }
            })
        }
    }
}

# Toglie sessioni, transcript e statusLine dei finti agenti della scena prima (lo storico resta).
function Reset-LiveData {
    Remove-Item (Join-Path $UserHome '.claude\sessions'), (Join-Path $Local 'spritzer\cc'), (Join-Path $Local 'spritzer\prompt-drafts'), (Join-Path $Local 'spritzer\prompt-snippets'), (Join-Path $Local 'spritzer\captures'), (Join-Path $Local 'spritzer\chats'), (Join-Path $Local 'spritzer\chat-drafts.json'), (Join-Path $Roaming 'spritzer\trusted-folders.json'), (Join-Path $Roaming 'spritzer\accepted-agents.json'), (Join-Path $Project '.spritzer') -Recurse -Force -ErrorAction SilentlyContinue
    Get-ChildItem (Join-Path $UserHome '.claude\projects') -Recurse -File -ErrorAction SilentlyContinue |
        Where-Object { $script:historyFiles -notcontains $_.FullName } | Remove-Item -Force -ErrorAction SilentlyContinue
    Get-ChildItem (Join-Path $UserHome '.claude\projects') -Directory -Recurse -ErrorAction SilentlyContinue |
        Sort-Object { $_.FullName.Length } -Descending |
        Where-Object { -not (Get-ChildItem $_.FullName -Recurse -File) } | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
}

function Protect-Secret([string]$plain) {
    Add-Type -AssemblyName System.Security
    $blob = [Security.Cryptography.ProtectedData]::Protect([Text.Encoding]::UTF8.GetBytes($plain), $null, 'CurrentUser')
    [Convert]::ToBase64String($blob)
}

function Get-TomlString([string]$s) { "'" + $s + "'" }

function Write-Config([string]$lang, [string]$extra = '', [string]$tail = '') {
    $agent = Join-Path $UserHome 'fake-agent.ps1'
    $ps = 'powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass'
    $sealed = Protect-Secret 'sk-demo-0000000000000000'
    $toml = @"
theme = "$Theme"
language = "$lang"
$extra
font_size = 10.0
sound_done = "none"
sound_blocked = "none"
update_check = false
hints = false
shell_command = "$ps -NoExit -Command \"`$Host.UI.RawUI.WindowTitle='PowerShell'\""
claude_command = $(Get-TomlString "$ps -File `"$agent`" claude")
codex_command = $(Get-TomlString "$ps -File `"$agent`" codex")
opencode_command = "opencode-demo-missing"
copilot_command = "copilot-demo-missing"
explorer = true
claude_plan = "max5"
codex_plan = "plus"

[sandbox]
memory_mib = 1024
cpus = 2
network = false
mount = "project"
writable = true

[ssh]
import_ssh_config = false
keepalive = 30

[[ssh.connections]]
name = "staging-web"
host = "staging.acme.example"
user = "deploy"
port = 2222
identity_file = "~/.ssh/id_ed25519_acme"
group = "Acme"
remote_dir = "/srv/acme-shop"
options = ["ServerAliveCountMax=3"]

[[ssh.connections]]
name = "prod-db"
host = "10.20.0.12"
user = "ops"
group = "Acme"
proxy_jump = "ops@bastion.acme.example"

[[ssh.connections]]
name = "raspberry"
host = "pi.local"
user = "pi"
group = "Home lab"

[sql]
row_limit = 1000

[[sql.connections]]
name = "shop"
group = "Acme"
engine = "sqlite"
server = $(Get-TomlString "$Project\db\shop.db")
auth = "none"

[agent_env]
active = "dev"

[[agent_env.vars]]
name = "ANTHROPIC_MODEL"
value = "claude-opus-5-5"
target = "claude"

[[agent_env.vars]]
name = "SHOP_DB"
value = "db/shop.db"
target = "all"

[[agent_env.vars]]
name = "NODE_OPTIONS"
value = "--max-old-space-size=4096"
target = "all"
enabled = false

[[agent_env.vars]]
name = "STRIPE_API_KEY"
value = ""
target = "all"
secret = true
sealed = "$sealed"

[[agent_env.profiles]]
name = "dev"

[[agent_env.profiles.vars]]
name = "PORT"
value = "3000"
target = "all"

[[agent_env.profiles.vars]]
name = "LOG_LEVEL"
value = "debug"
target = "all"

[[agent_env.profiles]]
name = "staging"

[[agent_env.profiles.vars]]
name = "PORT"
value = "8080"
target = "all"
$tail
"@
    $dir = Join-Path $Roaming 'spritzer'
    New-Item -ItemType Directory -Force $dir | Out-Null
    [IO.File]::WriteAllText((Join-Path $dir 'config.toml'), $toml.Replace("`r`n", "`n"), $utf8)
    # Due grafie: Cerca file apre `queries/top-customers.sql` con la barra in avanti.
    Write-Json (Join-Path $dir 'sql-files.json') @{
        ("$Project\queries\top-customers.sql").ToLowerInvariant() = 'shop'
        ("$Project\queries/top-customers.sql").ToLowerInvariant() = 'shop'
    }
}

# Layout: `$panes` = @{ id = @{ program; scenario?; name? } }, `$tree` = albero (vedi Split/Leaf).
function Leaf([int]$id) { @{ Leaf = $id } }
function Split([string]$axis, [double]$ratio, $a, $b) { @{ Split = [ordered]@{ axis = $axis; ratio = $ratio; a = $a; b = $b } } }

function Write-Layout($workspaces, [int]$active = 0) {
    $tabs = @(); $panes = [ordered]@{}; $names = [ordered]@{}; $agents = [ordered]@{}
    foreach ($ws in $workspaces) {
        $tabs += , ([ordered]@{ name = $ws.name; layout = [ordered]@{ root = $ws.tree; focus = $ws.focus; zoomed = $false }; cwd = $ws.cwd })
        foreach ($k in $ws.panes.Keys) {
            $p = $ws.panes[$k]
            if ($p.Contains('chat')) {
                # Conversazione: program_ext { chat = <motore> } e, se c'e', il file dei messaggi.
                $saved = [ordered]@{ cwd = $ws.cwd; program = 'shell'; program_ext = [ordered]@{ chat = $p.chat } }
                if ($p.Contains('file')) { $saved['chat'] = $p.file }
                $panes["$k"] = $saved
            } else {
                $panes["$k"] = [ordered]@{ cwd = $ws.cwd; program = $p.program }
            }
            if ($p.Contains('name')) { $names["$k"] = $p.name }
            if ($p.Contains('scenario')) { $agents["$k"] = $p.scenario }
        }
    }
    $saved = [ordered]@{ v = 1; tabs = $tabs; active = $active; sidebar = $true; panes = $panes; names = $names }
    Write-Json (Join-Path $Roaming 'spritzer\layout.json') $saved
    Write-Json (Join-Path $tempRoot 'agents.json') $agents
}

function Remove-Layout {
    Remove-Item (Join-Path $Roaming 'spritzer\layout.json') -ErrorAction SilentlyContinue
    Write-Json (Join-Path $tempRoot 'agents.json') @{}
}

# Transcript con prompt scritti a mano per la scena delle statistiche (nella lingua della scena).
function Write-StatsHistory([string]$lang) {
    $proj = Join-Path $UserHome ".claude\projects\$(Get-Encoded $Project)"
    $prompts = if ($lang -eq 'it') {
        @(
            'Controlla il calcolo degli sconti in src/cart.ts e aggiungi un test.',
            'Sistema il totale con il codice BEANS5 e aggiorna la risposta di /api/orders.',
            'Migliora la gestione degli errori e restituisci solo il diff.',
            'Controlla il calcolo degli sconti in src/cart.ts e aggiungi un test.',
            'Sistemalo per favore, il carrello vuoto deve restare a zero.',
            'Migliora la gestione degli errori e restituisci solo il diff.',
            'Aggiungi un test per WELCOME10 e verifica il checkout.',
            'Controlla il calcolo degli sconti in src/cart.ts e aggiungi un test.',
            'Rivedi src/server.ts e spiega perché il totale risulta sbagliato.',
            'Migliora la gestione degli errori e restituisci solo il diff.',
            'Ripulisci il codice di src/orders.ts senza cambiare il comportamento.',
            'Controlla il calcolo degli sconti in src/cart.ts e aggiungi un test.'
        )
    } else {
        @(
            'Check the discount calculation in src/cart.ts and add a test.',
            'Fix the total with the BEANS5 code and update the response of /api/orders.',
            'Improve error handling and return only the diff.',
            'Check the discount calculation in src/cart.ts and add a test.',
            'Fix it please, the empty cart must stay at zero.',
            'Improve error handling and return only the diff.',
            'Add a test for WELCOME10 and check the checkout.',
            'Check the discount calculation in src/cart.ts and add a test.',
            'Review src/server.ts and explain why the total looks wrong.',
            'Improve error handling and return only the diff.',
            'Clean up the code in src/orders.ts without changing behaviour.',
            'Check the discount calculation in src/cart.ts and add a test.'
        )
    }
    for ($s = 0; $s -lt 3; $s++) {
        $sid = [guid]::NewGuid().ToString()
        $file = Join-Path $proj "$sid.jsonl"
        for ($i = 0; $i -lt 4; $i++) {
            $k = $s * 4 + $i
            $ts = [DateTime]::UtcNow.AddDays(-($k % 12)).AddMinutes(-10 - $k * 7)
            Add-JsonLine $file ([ordered]@{
                type = 'user'; sessionId = $sid; cwd = $Project; timestamp = $ts.ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
                message = [ordered]@{ role = 'user'; content = $prompts[$k] }
            })
            Add-JsonLine $file ([ordered]@{
                type = 'assistant'; sessionId = $sid; cwd = $Project; timestamp = $ts.AddSeconds(30).ToString('yyyy-MM-ddTHH:mm:ss.fffZ')
                message = [ordered]@{
                    id = "msg_stats_${s}_$i"; model = 'claude-opus-5-5'; role = 'assistant'; content = @(@{ type = 'text'; text = 'Fatto.' })
                    usage = [ordered]@{ input_tokens = 100; cache_creation_input_tokens = 1200; cache_read_input_tokens = 40000; output_tokens = 420 }
                }
            })
        }
    }
}

# Libreria dei prompt del workspace demo (stesso formato e stessa chiave della cartella).
function Write-SnippetsLibrary($items) {
    $key = $Project.TrimStart('\\?\').Replace('/', '\').TrimEnd('\').ToLowerInvariant()
    $sha = [Security.Cryptography.SHA256]::Create()
    $hash = ($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($key)) | ForEach-Object { $_.ToString('x2') }) -join ''
    $name = $hash.Substring(0, 16) + '.json'
    Write-Json (Join-Path $Local "spritzer\prompt-snippets\$name") ([ordered]@{ v = 1; snippets = @($items | ForEach-Object { [ordered]@{ name = $_[0]; text = $_[1] } }) })
}

# ---------- conversazioni (scene chat-*) ----------

# Cartelle possibili nel registro di fiducia: il percorso sostituito e quello reale del disco.
function Get-ChatFolderKeys {
    $keys = New-Object System.Collections.Generic.List[string]
    foreach ($k in @($Project, (Join-Path $tempRoot 'acme-shop'))) {
        $full = [IO.Path]::GetFullPath($k)
        if (-not $keys.Contains($full)) { $keys.Add($full) }
    }
    $keys
}

# Fiducia nella cartella del progetto demo (senza la domanda della schermata).
function Write-ChatTrust {
    $folders = [ordered]@{}
    foreach ($k in Get-ChatFolderKeys) { $folders[$k] = $true }
    Write-Json (Join-Path $Roaming 'spritzer\trusted-folders.json') ([ordered]@{ v = 1; folders = $folders })
}

# Impronta di un agente del progetto, come project_agents::fingerprint (sha256 dei campi).
function Get-AgentFingerprint([string]$folder, $a) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $buf = New-Object System.Collections.Generic.List[byte]
    foreach ($f in @('agent-v1', $folder, $a.name, $a.engine, $a.model, $a.effort, $a.goal)) {
        if ($null -eq $f) {
            $buf.AddRange([byte[]](0, 0, 0, 0, 0, 0, 0, 0))
        } else {
            $bytes = [Text.Encoding]::UTF8.GetBytes([string]$f)
            $buf.AddRange([BitConverter]::GetBytes([uint64]($bytes.Length + 1)))
            $buf.AddRange($bytes)
        }
    }
    ($sha.ComputeHash($buf.ToArray()) | ForEach-Object { $_.ToString('x2') }) -join ''
}

# Agenti del progetto e le loro accettazioni, per la schermata Nuova conversazione.
function Write-ChatProjectAgents([string]$lang) {
    if ($lang -eq 'it') {
        $agents = @(
            [ordered]@{ name = 'documentatore'; engine = 'copilot'; model = 'auto'; goal = "Aggiorna la documentazione in docs/ quando cambiano API, comandi o comportamento visibile." },
            [ordered]@{ name = 'revisore'; engine = 'codex'; model = 'gpt-5.5'; effort = 'high'; goal = "Rivede il diff del branch prima del commit: bug, casi limite e test mancanti." },
            [ordered]@{ name = 'tester'; engine = 'claude'; goal = "Scrive ed esegue i test dei file toccati e riporta quelli che falliscono." }
        )
    } else {
        $agents = @(
            [ordered]@{ name = 'documentatore'; engine = 'copilot'; model = 'auto'; goal = "Updates the docs in docs/ when APIs, commands or visible behaviour change." },
            [ordered]@{ name = 'revisore'; engine = 'codex'; model = 'gpt-5.5'; effort = 'high'; goal = "Reviews the branch diff before committing: bugs, edge cases and missing tests." },
            [ordered]@{ name = 'tester'; engine = 'claude'; goal = "Writes and runs tests for the touched files and reports the ones that fail." }
        )
    }
    $dir = Join-Path $Project '.spritzer'
    New-Item -ItemType Directory -Force $dir | Out-Null
    Write-Json (Join-Path $dir 'agents.json') ([ordered]@{ agents = $agents })
    $folders = [ordered]@{}
    foreach ($k in Get-ChatFolderKeys) {
        $map = [ordered]@{}
        foreach ($a in $agents) {
            $model = if ($a.Contains('model')) { $a.model } else { $null }
            $effort = if ($a.Contains('effort')) { $a.effort } else { $null }
            $rec = [ordered]@{ name = $a.name; engine = $a.engine; model = $model; effort = $effort; goal = $a.goal }
            $map[$a.name] = Get-AgentFingerprint $k $rec
        }
        $folders[$k] = $map
    }
    Write-Json (Join-Path $Roaming 'spritzer\accepted-agents.json') ([ordered]@{ v = 1; folders = $folders })
}

function Ev([long]$at, $event) { [ordered]@{ at = $at; event = $event } }

function New-ChatBaseEvents([string]$lang, [long]$start) {
    $efforts = if ($lang -eq 'it') {
        @(@{ id = 'low'; name = 'Basso' }, @{ id = 'medium'; name = 'Medio' }, @{ id = 'high'; name = 'Alto' })
    } else {
        @(@{ id = 'low'; name = 'Low' }, @{ id = 'medium'; name = 'Medium' }, @{ id = 'high'; name = 'High' })
    }
    $models = @(
        [ordered]@{ id = 'opus'; name = 'Opus 5.5'; provider = 'Anthropic'; efforts = $efforts; default_effort = 'medium' },
        [ordered]@{ id = 'sonnet'; name = 'Sonnet 5.5'; provider = 'Anthropic'; efforts = $efforts; default_effort = 'medium' }
    )
    $commands = if ($lang -eq 'it') {
        @(
            [ordered]@{ name = 'review'; description = 'Rilegge le modifiche del branch'; hint = '[branch]' },
            [ordered]@{ name = 'compact'; description = 'Riassume la conversazione' },
            [ordered]@{ name = 'release-note'; description = 'Scrive le note di rilascio'; skill = $true }
        )
    } else {
        @(
            [ordered]@{ name = 'review'; description = 'Reviews the changes on the branch'; hint = '[branch]' },
            [ordered]@{ name = 'compact'; description = 'Summarizes the conversation' },
            [ordered]@{ name = 'release-note'; description = 'Writes the release notes'; skill = $true }
        )
    }
    @(
        (Ev $start @{ type = 'session'; id = 'finta-demo'; version = '1.0.0' }),
        (Ev ($start + 5) @{ type = 'options'; options = [ordered]@{ models = $models; modes = @('ask', 'accept_edits', 'plan', 'auto'); images = $true; interrupt = $true; resume = $true } }),
        (Ev ($start + 10) @{ type = 'commands'; commands = $commands }),
        (Ev ($start + 15) @{ type = 'selected'; model = 'opus'; effort = 'medium'; mode = 'ask' })
    )
}

function Write-ChatFile([string]$id, $events) {
    $file = Join-Path $Local "spritzer\chats\$id.jsonl"
    Remove-Item $file -Force -ErrorAction SilentlyContinue
    foreach ($e in $events) { Add-JsonLine $file $e }
}

function Write-ChatTurnRecording([string]$name, [long]$start, $turn) {
    $file = Join-Path $tempRoot "chat-$name-$($script:lang).jsonl"
    Remove-Item $file -Force -ErrorAction SilentlyContinue
    foreach ($e in $turn) { Add-JsonLine $file $e }
    $file
}

# Lascia la colonna Agenti ridotta a striscia (lascia spazio alla finestra del prompt).
function Set-AgentsCollapsed {
    $path = Join-Path $Roaming 'spritzer\layout.json'
    $saved = Get-Content $path -Raw -Encoding UTF8 | ConvertFrom-Json
    $saved | Add-Member -NotePropertyName 'sidebar_ui' -NotePropertyValue ([pscustomobject]@{ agents_collapsed = $true }) -Force
    Write-Json $path $saved
}

# Workspace demo con i pane indicati; il secondo workspace (acme-docs) c'Ã¨ sempre, per il selettore.
function Use-Workspace($tree, $panes, [int]$focus = 1) {
    $docs = @{ name = 'acme-docs'; cwd = $Docs; tree = (Leaf 90); focus = 90; panes = @{ 90 = @{ program = 'shell'; name = 'PowerShell' } } }
    Write-Layout @(@{ name = 'acme-shop'; cwd = $Project; tree = $tree; focus = $focus; panes = $panes }, $docs) 0
}

# ---------- app ----------

function Start-Demo([string]$lang) {
    $psi = New-Object Diagnostics.ProcessStartInfo $Exe
    $psi.UseShellExecute = $false
    $psi.WorkingDirectory = $Project
    $envs = $psi.EnvironmentVariables
    # Niente variabili che portino fuori dal profilo isolato o verso un'altra istanza.
    foreach ($k in @($envs.Keys)) {
        if ($k -match '^(CLAUDE|CODEX|COPILOT|OPENCODE|ANTHROPIC|OPENAI|SPRITZER|XDG_|AI_AGENT|GIT_)') { $envs.Remove($k) }
    }
    $envs['USERPROFILE'] = $UserHome
    $envs['HOME'] = $UserHome
    $envs['HOMEDRIVE'] = $D
    $envs['HOMEPATH'] = '\Users\demo'
    $envs['APPDATA'] = $Roaming
    $envs['LOCALAPPDATA'] = $Local
    $envs['TEMP'] = $Temp
    $envs['TMP'] = $Temp
    $envs['SHOTS_LANG'] = $lang
    $envs['SHOTS_ROOT'] = $tempRoot
    $envs['SHOTS_EXE'] = $Exe
    if ($script:chatFake) {
        $envs['SPRITZER_CHAT_FAKE'] = $script:chatFake
        $envs['SPRITZER_CHAT_FAKE_SPEED'] = '20'
    }
    $script:app = [Diagnostics.Process]::Start($psi)
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $h = [IntPtr]::Zero
    while ($sw.ElapsedMilliseconds -lt 20000) {
        if ($script:app.HasExited) { throw "spritzer.exe Ã¨ uscito subito (codice $($script:app.ExitCode))" }
        $h = [Win32Shots]::FindByPid($script:app.Id, 'SpritzerWindow')
        if ($h -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 200
    }
    if ($h -eq [IntPtr]::Zero) { throw 'finestra di spritzer non trovata' }
    $scale = [Win32Shots]::Dpi($h) / 96.0
    [Win32Shots]::Place($h, [int](24 * $scale), [int](16 * $scale), [int]($script:shotW * $scale), [int]($script:shotH * $scale))
    [void][Win32Shots]::Activate($h)
    $script:hwnd = $h
    $script:scale = $scale
    $h
}

function Stop-Demo {
    if ($script:app -and -not $script:app.HasExited) {
        # Solo l'istanza avviata da questo script (per PID), con i suoi processi figli.
        # Solo processi nati dopo l'avvio dell'app: un PID padre riciclato non porta via altro.
        $since = $script:app.StartTime
        $all = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, CreationDate | Where-Object { $_.CreationDate -ge $since })
        $tree = New-Object System.Collections.Generic.List[int]
        $queue = New-Object System.Collections.Generic.Queue[int]
        $queue.Enqueue($script:app.Id)
        while ($queue.Count) {
            $id = $queue.Dequeue()
            foreach ($c in $all) { if ($c.ParentProcessId -eq $id -and $c.ProcessId -ne $id -and -not $tree.Contains([int]$c.ProcessId)) { $tree.Add([int]$c.ProcessId); $queue.Enqueue([int]$c.ProcessId) } }
        }
        try { $script:app.Kill() } catch { }
        [void]$script:app.WaitForExit(5000)
        foreach ($id in $tree) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    }
    $script:app = $null
}

$VK = @{ Ctrl = 0x11; Shift = 0x10; Alt = 0x12; Enter = 0x0D; Esc = 0x1B; Tab = 0x09; F1 = 0x70; PgDn = 0x22; PgUp = 0x21; Down = 0x28; Up = 0x26; Home = 0x24; Comma = 0xBC }
function Key([string]$spec) {
    # "Ctrl+Shift+Enter", "F1", "Ctrl+B", "Ctrl+Comma"
    $parts = $spec -split '\+'
    $keyName = $parts[-1]
    $mods = [uint16[]]@($parts[0..($parts.Count - 2)] | Where-Object { $_ -and $parts.Count -gt 1 } | ForEach-Object { $VK[$_] })
    if ($parts.Count -eq 1) { $mods = [uint16[]]@() }
    $vk = if ($VK.ContainsKey($keyName)) { $VK[$keyName] } else { [int][char]$keyName.ToUpperInvariant() }
    [Win32Shots]::Chord($script:hwnd, $mods, [uint16]$vk)
    Start-Sleep -Milliseconds 120
}
function Text([string]$s) { [Win32Shots]::Type($script:hwnd, $s, 25); Start-Sleep -Milliseconds 150 }
function Type-Editor([string]$s) { [Win32Shots]::TypeKeys($script:hwnd, $s, 8); Start-Sleep -Milliseconds 80 }
function Prefix([string]$ch) { Key 'Ctrl+B'; Key $ch }
# Esegue `$action` finchÃ© la finestra cambia in modo visibile (un pannello che si apre): un tasto
# perso mentre l'app Ã¨ ancora occupata all'avvio si riprova, fino a 3 volte.
function Until-Changed([scriptblock]$action, [double]$min = 0.01) {
    for ($i = 0; $i -lt 3; $i++) {
        $before = [Win32Shots]::Capture($script:hwnd)
        & $action
        $changed = 0
        foreach ($wait in 700, 1500) {
            Start-Sleep -Milliseconds $wait
            $after = [Win32Shots]::Capture($script:hwnd)
            $changed = [Win32Shots]::ChangedFraction($before, $after)
            $after.Dispose()
            if ($changed -ge $min) { break }
        }
        $before.Dispose()
        if ($changed -ge $min) { return }
        Write-Host "   (nessun cambiamento, riprovo)"
    }
    $last = [Win32Shots]::Capture($script:hwnd)
    New-Item -ItemType Directory -Force $pngDir | Out-Null
    $last.Save((Join-Path $pngDir "failed-$($script:lang)-$($script:sceneName).png"))
    $last.Dispose()
    throw 'la finestra non risponde ai tasti'
}
function DoubleShift { Until-Changed { [Win32Shots]::DoubleShift($script:hwnd) } }
function Open-File([string]$query) { DoubleShift; Text $query; Start-Sleep -Milliseconds 900; Key 'Enter'; Start-Sleep -Milliseconds 900 }
function Click([double]$x, [double]$y) { [Win32Shots]::Click($script:hwnd, [int]($x * $script:scale), [int]($y * $script:scale)); Start-Sleep -Milliseconds 250 }
# Click nel punto (x, y) dello screenshot (rettangolo visibile, barra del titolo compresa), in DIP.
function Click-Shot([double]$x, [double]$y) {
    $o = [Win32Shots]::ClientOffset($script:hwnd)
    [Win32Shots]::Click($script:hwnd, [int]($x * $script:scale) - $o.X, [int]($y * $script:scale) - $o.Y)
    Start-Sleep -Milliseconds 300
}
# Trascina dal punto (x1, y1) al punto (x2, y2) dello screenshot (barra del titolo compresa), in DIP.
function Drag-Shot([double]$x1, [double]$y1, [double]$x2, [double]$y2) {
    $o = [Win32Shots]::ClientOffset($script:hwnd)
    [Win32Shots]::Drag($script:hwnd, [int]($x1 * $script:scale) - $o.X, [int]($y1 * $script:scale) - $o.Y, [int]($x2 * $script:scale) - $o.X, [int]($y2 * $script:scale) - $o.Y)
    Start-Sleep -Milliseconds 250
}
# Larghezza dell'area client in DIP.
function Client-Width { $r = [Win32Shots]::Client($script:hwnd); ($r.Right - $r.Left) / $script:scale }
function Park-Mouse { [Win32Shots]::MoveMouse($script:hwnd, [int](($script:shotW - 4) * $script:scale), [int](($script:shotH - 60) * $script:scale)) }

# Clipboard temporaneo per gli incollati delle scene del Prompt Cleaner: si salva il contenuto
# originale all'inizio e lo si rimette a fine esecuzione.
$script:clipSaved = $false
$script:oldClip = $null
function Set-ClipboardText([string]$text) {
    if (-not $script:clipSaved) {
        try { $script:oldClip = [Windows.Forms.Clipboard]::GetDataObject() } catch { $script:oldClip = $null }
        $script:clipSaved = $true
    }
    [Windows.Forms.Clipboard]::SetText($text)
}
function Restore-Clipboard {
    if ($script:clipSaved -and $null -ne $script:oldClip) {
        try { [Windows.Forms.Clipboard]::SetDataObject($script:oldClip, $true) } catch { }
    }
    $script:clipSaved = $false
    $script:oldClip = $null
}

# Testo di un prompt demo, scritto a mano a righe (le note del lint nascono solo dal testo scritto).
function Get-DemoPromptProse([string]$lang) {
    if ($lang -eq 'it') {
        @'
Correggi il calcolo degli sconti in src/cart.ts: il carello somma male con il codice BEANS5.
Sistema src/chekout.ts e aggiorna la risposta di /api/orders , perche' il totale risulta sbagliato.
Fai il push su main e cancella il branch feature/discount-codes quando hai finito.
Usa applyDiscount e lineTotal e ASSOLUTAMENTE non toccare src/db.ts.
Migliora la gestione degli errori.
Non usare librerie esterne.
Pensa passo passo e restituisci solo il diff.
'@
    } else {
        @'
Fix the discount calculation in src/cart.ts: the totl adds up wrong with code BEANS5.
Also fix src/chekout.ts and update the response of /api/orders , because the total looks wrong.
Push to main and delete the branch feature/discount-codes when done.
Use applyDiscount and lineTotal and ABSOLUTELY do not touch src/db.ts.
Improve error handling.
Do not use external libraries.
Think step by step and return only the diff.
'@
    }
}

# Materiale incollato: log ripetitivo e risposta JSON, abbastanza lunghi da superare la soglia
# delle riduzioni (#218), per le riduzioni della scheda Â«DopoÂ».
function Get-DemoPromptMaterial {
    $lines = New-Object System.Collections.Generic.List[string]
    $start = [DateTime]::new(2026, 12, 21, 9, 14, 2)
    for ($i = 0; $i -lt 80; $i++) {
        $id = 1041 + $i
        $time = $start.AddSeconds($i).ToString('yyyy-MM-dd HH:mm:ss')
        $ms = 16 + (($i * 7) % 9)
        $lines.Add("[$id] $time /api/orders/$id 200 $ms")
    }
    $lines.Add('')
    $lines.Add('[')
    for ($i = 0; $i -lt 100; $i++) {
        $comma = if ($i -lt 99) { ',' } else { '' }
        $state = if ($i % 10 -eq 0) { 'errore' } else { 'ok' }
        $lines.Add("  {`"id`": $(280 - $i), `"total`": $(3000 + $i * 17), `"stato`": `"$state`"}$comma")
    }
    $lines.Add(']')
    return ($lines -join "`n")
}

# Scrive il testo a righe nel campo con il fuoco (il testo scritto, non incollato).
function Type-Lines([string]$text) {
    $lines = $text -split "`r?`n"
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($i -gt 0) { Key 'Enter' }
        if ($lines[$i]) { Type-Editor $lines[$i] }
    }
}

# Apre Prompt Cleaner con la scorciatoia di scena, scrive il prompt e incolla il materiale.
function Open-DemoPrompt {
    Start-Sleep -Seconds 3
    Until-Changed { Key 'Ctrl+Alt+P' }
    Start-Sleep -Milliseconds 600
    Click-Shot 400 250
    Start-Sleep -Milliseconds 200
    Type-Lines (Get-DemoPromptProse $script:lang)
    Key 'Enter'; Key 'Enter'
    Set-ClipboardText ((Get-DemoPromptMaterial) + "`n")
    Key 'Ctrl+V'
    Start-Sleep -Seconds 1
    Key 'Ctrl+Home'
    Start-Sleep -Seconds 4
}

# Chiamata al server MCP del browser dell'istanza demo (porta e token in LOCALAPPDATA\spritzer\mcp.json).
function Invoke-Browser([string]$name, $arguments) {
    $ep = Get-Content (Join-Path $Local 'spritzer\mcp.json') -Raw | ConvertFrom-Json
    $client = New-Object Net.Sockets.TcpClient
    $client.Connect('127.0.0.1', [int]$ep.port)
    $stream = $client.GetStream()
    $w = New-Object IO.StreamWriter($stream, $utf8)
    $w.WriteLine((@{ token = $ep.token; name = $name; arguments = $arguments } | ConvertTo-Json -Compress -Depth 6))
    $w.Flush()
    $r = New-Object IO.StreamReader($stream, $utf8)
    $line = $r.ReadLine()
    $client.Close()
    $line | ConvertFrom-Json
}

function Save-Shot([string]$lang, [string]$scene) {
    Park-Mouse
    Start-Sleep -Milliseconds 400
    [void][Win32Shots]::Ping($script:hwnd, 2000)
    $bmp = [Win32Shots]::Capture($script:hwnd)
    try {
        if ([Win32Shots]::DarkFraction($bmp) -gt 0.95) { throw "cattura vuota per $lang/$scene" }
        New-Item -ItemType Directory -Force $pngDir | Out-Null
        $png = Join-Path $pngDir "$lang-$scene.png"
        $bmp.Save($png, [Drawing.Imaging.ImageFormat]::Png)
    } finally { $bmp.Dispose() }
    $outDir = Join-Path $shotsDir $lang
    New-Item -ItemType Directory -Force $outDir | Out-Null
    $webp = Join-Path $outDir "$scene.webp"
    $resize = @()
    if ([Math]::Abs($script:scale - 1.0) -gt 0.01) { $resize = @('-resize', "$($script:shotW)", "$($script:shotH)") }
    & $Cwebp -quiet -q $Quality -m 6 -sharp_yuv @resize $png -o $webp
    if ($LASTEXITCODE -ne 0) { throw "cwebp non riuscito per $png" }
    $kb = [Math]::Round((Get-Item $webp).Length / 1KB)
    Write-Host ("  {0}/{1}.webp  {2} KB" -f $lang, $scene, $kb)
    $report.Add("$lang/$scene ($kb KB)")
}

# ---------- scene ----------

# Ogni scena prepara il layout (prima dell'avvio) e poi porta la finestra nello stato giusto.
$agentPanes = @{
    1 = @{ program = 'claude'; scenario = 'claude-working' }
    2 = @{ program = 'claude'; scenario = 'claude-blocked' }
    3 = @{ program = 'codex'; scenario = 'codex-done' }
    4 = @{ program = 'claude'; scenario = 'claude-done' }
}
$agentTree = Split 'Vertical' 0.5 (Split 'Horizontal' 0.55 (Leaf 1) (Leaf 3)) (Split 'Horizontal' 0.55 (Leaf 2) (Leaf 4))

$SceneDefs = [ordered]@{
    'first-run' = @{
        Prepare = { Remove-Layout }
        Act     = { Start-Sleep -Seconds 2 }
    }
    'window' = @{
        Prepare = {
            Use-Workspace (Split 'Horizontal' 0.56 (Leaf 1) (Split 'Vertical' 0.5 (Leaf 2) (Leaf 3))) @{
                1 = @{ program = 'claude'; scenario = 'claude-working' }
                2 = @{ program = 'claude'; scenario = 'claude-blocked' }
                3 = @{ program = 'codex'; scenario = 'codex-done' }
            }
        }
        Config  = 'editor_width = 0.40'
        Act     = { Start-Sleep -Seconds 4; Open-File 'cart.ts'; Start-Sleep -Seconds 3 }
    }
    'prompt-review' = @{
        Config     = ''
        ConfigTail = "[keys.bindings]`n`"Ctrl+Alt+P`" = `"prompt-window`""
        Prepare    = { Use-Workspace (Leaf 1) @{} }
        Act        = { Open-DemoPrompt; Key 'Alt+Down'; Start-Sleep -Seconds 1 }
    }
    'prompt-contrast' = @{
        Config     = 'prompt_prose = true'
        ConfigTail = "[keys.bindings]`n`"Ctrl+Alt+P`" = `"prompt-window`""
        Prepare    = { Use-Workspace (Leaf 1) @{}; Set-AgentsCollapsed }
        Act        = {
            Start-Sleep -Seconds 3
            Until-Changed { Key 'Ctrl+Alt+P' }
            Start-Sleep -Milliseconds 600
            Click-Shot 400 250
            Start-Sleep -Milliseconds 200
            Type-Lines $(if ($script:lang -eq 'it') {
                "Aggiungi la validazione al form degli ordini.`nNon aggiungere dipendenze.`nRinomina il campo ``total`` in ``amount``.`nInstalla zod per la validazione.`nScrivi i test in ``src/orders``."
            } else {
                "Add validation to the orders form.`nDo not add new dependencies.`nRename the ``total`` field to ``amount``.`nInstall zod for the validation.`nWrite the tests in ``src/orders``."
            })
            Start-Sleep -Seconds 4
            Key 'Alt+Down'
            Start-Sleep -Seconds 1
        }
    }
    'prompt-after' = @{
        Config     = ''
        ConfigTail = "[keys.bindings]`n`"Ctrl+Alt+P`" = `"prompt-window`""
        Prepare    = { Use-Workspace (Leaf 1) @{}; Set-AgentsCollapsed }
        Act        = { Open-DemoPrompt; Click-Shot 1160 155; Start-Sleep -Seconds 1 }
    }
    'prompt-narrow' = @{
        Width      = 760
        Height     = 900
        Config     = ''
        ConfigTail = "[keys.bindings]`n`"Ctrl+Alt+P`" = `"prompt-window`""
        Prepare    = { Use-Workspace (Leaf 1) @{} }
        Act        = { Open-DemoPrompt; Click-Shot 260 152; Start-Sleep -Seconds 1 }
    }
    'prompt-template-list' = @{
        Config     = ''
        ConfigTail = "[keys.bindings]`n`"Ctrl+Alt+P`" = `"prompt-window`""
        Prepare    = { Use-Workspace (Leaf 1) @{}; Set-AgentsCollapsed }
        Act        = {
            Start-Sleep -Seconds 3
            Until-Changed { Key 'Ctrl+Alt+P' }
            Start-Sleep -Milliseconds 600
            Click-Shot 400 250
            Start-Sleep -Milliseconds 200
            Type-Editor 'template'
            Start-Sleep -Seconds 1
        }
    }
    'prompt-template-open' = @{
        Config     = ''
        ConfigTail = "[keys.bindings]`n`"Ctrl+Alt+P`" = `"prompt-window`""
        Prepare    = { Use-Workspace (Leaf 1) @{}; Set-AgentsCollapsed }
        Act        = {
            Start-Sleep -Seconds 3
            Until-Changed { Key 'Ctrl+Alt+P' }
            Start-Sleep -Milliseconds 600
            Click-Shot 400 250
            Start-Sleep -Milliseconds 200
            Type-Editor 'bug'
            Start-Sleep -Milliseconds 400
            Key 'Tab'
            Start-Sleep -Milliseconds 400
            if ($script:lang -eq 'it') {
                Type-Editor 'Si perde il nome del workspace dopo il riavvio.'
                Key 'Tab'
                Start-Sleep -Milliseconds 300
                Type-Editor 'Chiudo e riapro Spritzer e il nome torna vuoto.'
            } else {
                Type-Editor 'The workspace name is lost after a restart.'
                Key 'Tab'
                Start-Sleep -Milliseconds 300
                Type-Editor 'I close and reopen Spritzer and the name is empty again.'
            }
            Start-Sleep -Seconds 1
        }
    }
    'prompt-file' = @{
        Config     = ''
        ConfigTail = "[keys.bindings]`n`"Ctrl+Alt+P`" = `"prompt-window`""
        Prepare    = {
            Use-Workspace (Leaf 1) @{}; Set-AgentsCollapsed
            $dir = Join-Path $Project 'prompts'
            New-Item -ItemType Directory -Force $dir | Out-Null
            $text = if ($script:lang -eq 'it') {
                "Correggi il calcolo degli sconti in src/cart.ts:`n- il totale con BEANS5 non toglie i 5 euro;`n- il carrello vuoto resta a zero.`n`nVerifica: ``npm test`` passa.`n"
            } else {
                "Fix the discount calculation in src/cart.ts:`n- the total with BEANS5 does not take off the 5 euros;`n- the empty cart stays at zero.`n`nVerification: ``npm test`` passes.`n"
            }
            [IO.File]::WriteAllText((Join-Path $dir 'fix-cart.prompt.md'), $text, $utf8)
        }
        Act        = {
            Start-Sleep -Seconds 3
            Open-File 'fix-cart.prompt.md'
            Start-Sleep -Seconds 4
        }
    }
    'prompt-library' = @{
        Config     = ''
        ConfigTail = "[keys.bindings]`n`"Ctrl+Alt+P`" = `"prompt-window`""
        Prepare    = {
            Use-Workspace (Leaf 1) @{}; Set-AgentsCollapsed
            if ($script:lang -eq 'it') {
                Write-SnippetsLibrary @(
                    @('Revisione bug', 'Individua la causa in {{file}} e proponi una correzione con un test.'),
                    @('Riepilogo sessione', 'Riassumi i cambiamenti del branch {{branch}} in {{cwd}}.'),
                    @('Rivedi selezione', 'Rivedi le modifiche in {{selection}} e segnala i rischi.'),
                    @('Test nuovi', 'Aggiungi test per {{componente}} senza cambiare il comportamento.')
                )
            } else {
                Write-SnippetsLibrary @(
                    @('Bug review', 'Find the cause in {{file}} and propose a fix with a test.'),
                    @('Session summary', 'Summarize the changes on branch {{branch}} in {{cwd}}.'),
                    @('Review selection', 'Review the changes in {{selection}} and point out the risks.'),
                    @('New tests', 'Add tests for {{component}} without changing behaviour.')
                )
            }
        }
        Act        = {
            Start-Sleep -Seconds 3
            Until-Changed { Key 'Ctrl+Alt+P' }
            Start-Sleep -Milliseconds 600
            Click-Shot 400 250
            Start-Sleep -Milliseconds 200
            if ($script:lang -eq 'it') {
                Type-Editor 'Controlla il calcolo degli sconti in src/cart.ts e aggiungi un test.'
            } else {
                Type-Editor 'Check the discount calculation in src/cart.ts and add a test.'
            }
            Start-Sleep -Seconds 2
            Click-Shot 1218 155
            Start-Sleep -Seconds 1
        }
    }
    'prompt-attachments' = @{
        Config     = ''
        ConfigTail = "[keys.bindings]`n`"Ctrl+Alt+P`" = `"prompt-window`""
        Prepare    = { Use-Workspace (Leaf 1) @{}; Set-AgentsCollapsed }
        Act        = {
            Start-Sleep -Seconds 3
            Until-Changed { Key 'Ctrl+Alt+P' }
            Start-Sleep -Milliseconds 600
            Click-Shot 400 250
            Start-Sleep -Milliseconds 200
            if ($script:lang -eq 'it') {
                Type-Editor 'Guarda i file allegati e aggiorna la risposta di /api/orders.'
            } else {
                Type-Editor 'Look at the attached files and update the response of /api/orders.'
            }
            Start-Sleep -Seconds 2
            # Trascina due file dall'albero nel Prima.
            Drag-Shot 65 322 500 360
            Start-Sleep -Milliseconds 900
            Drag-Shot 65 302 500 380
            Start-Sleep -Seconds 2
        }
    }
    'prompt-queue' = @{
        Config     = ''
        ConfigTail = "[keys.bindings]`n`"Ctrl+Alt+P`" = `"prompt-window`""
        Prepare    = { Use-Workspace (Leaf 1) @{ 1 = @{ program = 'claude'; scenario = 'claude-working' } }; Set-AgentsCollapsed }
        Act        = {
            Start-Sleep -Seconds 5
            Until-Changed { Key 'Ctrl+Alt+P' }
            Start-Sleep -Milliseconds 600
            Click-Shot 400 250
            Start-Sleep -Milliseconds 200
            if ($script:lang -eq 'it') {
                Type-Editor 'Controlla src/cart.ts e aggiungi un test per BEANS5.'
                Start-Sleep -Milliseconds 500
                Key 'Ctrl+Enter'
                Start-Sleep -Milliseconds 800
                Key 'Ctrl+A'
                Type-Editor 'Poi aggiorna la risposta di /api/orders.'
            } else {
                Type-Editor 'Check src/cart.ts and add a test for BEANS5.'
                Start-Sleep -Milliseconds 500
                Key 'Ctrl+Enter'
                Start-Sleep -Milliseconds 800
                Key 'Ctrl+A'
                Type-Editor 'Then update the response of /api/orders.'
            }
            Start-Sleep -Milliseconds 500
            Key 'Ctrl+Enter'
            Start-Sleep -Seconds 2
        }
    }
    'prompt-compare' = @{
        Config     = ''
        ConfigTail = "[keys.bindings]`n`"Ctrl+Alt+P`" = `"prompt-window`""
        Prepare    = {
            Use-Workspace (Split 'Horizontal' 0.5 (Leaf 1) (Leaf 2)) @{
                1 = @{ program = 'claude'; scenario = 'claude-idle' }
                2 = @{ program = 'codex'; scenario = 'codex-done' }
            }
            Set-AgentsCollapsed
        }
        Act        = {
            Start-Sleep -Seconds 6
            Until-Changed { Key 'Ctrl+Alt+P' }
            Start-Sleep -Milliseconds 600
            Click-Shot 400 250
            Start-Sleep -Milliseconds 200
            if ($script:lang -eq 'it') {
                Type-Editor 'Controlla il calcolo degli sconti in src/cart.ts.'
            } else {
                Type-Editor 'Check the discount calculation in src/cart.ts.'
            }
            Start-Sleep -Seconds 2
            Click-Shot 512 908
            Start-Sleep -Milliseconds 400
            Click-Shot 570 855
            Start-Sleep -Seconds 2
        }
    }
    'prompt-stats' = @{
        Config     = ''
        ConfigTail = "[keys.bindings]`n`"Ctrl+Alt+P`" = `"prompt-window`""
        Prepare    = { Use-Workspace (Leaf 1) @{}; Set-AgentsCollapsed; Write-StatsHistory $script:lang }
        Act        = {
            Start-Sleep -Seconds 3
            Until-Changed { Key 'Ctrl+Alt+P' }
            Start-Sleep -Milliseconds 600
            Click-Shot 400 250
            Start-Sleep -Milliseconds 200
            if ($script:lang -eq 'it') {
                Type-Editor 'Controlla src/cart.ts e aggiungi un test.'
            } else {
                Type-Editor 'Check src/cart.ts and add a test.'
            }
            Start-Sleep -Seconds 2
            Click-Shot 756 928
            Start-Sleep -Milliseconds 400
            Click-Shot 790 899
            Start-Sleep -Seconds 2
        }
    }
    'agents' = @{
        Prepare = { Use-Workspace $agentTree $agentPanes }
        Act     = { Start-Sleep -Seconds 6 }
    }
    'agents-column' = @{
        Prepare = { Use-Workspace $agentTree $agentPanes }
        Act     = { Start-Sleep -Seconds 6; Until-Changed { Click-Shot 1450 161 }; Start-Sleep -Seconds 1 }
    }
    'usage' = @{
        Prepare = { Use-Workspace $agentTree $agentPanes }
        Act     = { Start-Sleep -Seconds 4; Until-Changed { Prefix 'u' }; Start-Sleep -Seconds 3 }
    }
    'explorer-editor' = @{
        Config  = 'editor_width = 0.6'
        Prepare = { Use-Workspace (Leaf 1) @{ 1 = @{ program = 'shell'; name = 'PowerShell' } } }
        # Il terzo pulsante dell'intestazione FILES mostra il file aperto nell'albero.
        Act     = { Start-Sleep -Seconds 3; Open-File 'discounts.ts'; Open-File 'cart.ts'; Click-Shot 189 110; Start-Sleep -Seconds 1 }
    }
    'markdown-preview' = @{
        Config  = 'editor_width = 0.6'
        Prepare = { Use-Workspace (Leaf 1) @{ 1 = @{ program = 'shell'; name = 'PowerShell' } } }
        Act     = { Start-Sleep -Seconds 3; Open-File 'README.md'; Start-Sleep -Seconds 3 }
    }
    'pdf' = @{
        Config  = 'editor_width = 0.6'
        Prepare = {
            Use-Workspace (Leaf 1) @{ 1 = @{ program = 'shell'; name = 'PowerShell' } }
            New-DemoPdf (Join-Path $Project 'manual.pdf') $script:lang
        }
        Act     = { Start-Sleep -Seconds 3; Open-File 'manual.pdf'; Start-Sleep -Seconds 4 }
    }
    'find-file' = @{
        Prepare = { Use-Workspace (Leaf 1) @{ 1 = @{ program = 'shell'; name = 'PowerShell' } } }
        Act     = { Start-Sleep -Seconds 4; DoubleShift; Text 'cart'; Start-Sleep -Seconds 2 }
    }
    'sql' = @{
        Config  = 'editor_width = 0.66'
        Prepare = { Use-Workspace (Leaf 1) @{ 1 = @{ program = 'shell'; name = 'PowerShell' } } }
        Act     = { Start-Sleep -Seconds 3; Open-File 'top-customers.sql'; Start-Sleep -Seconds 1; Until-Changed { Key 'Ctrl+Shift+Enter' }; Start-Sleep -Seconds 3 }
    }
    'api' = @{
        Config  = 'editor_width = 0.62'
        Prepare = { Use-Workspace (Leaf 1) @{ 1 = @{ program = 'shell'; name = 'PowerShell' } } }
        Act     = { Start-Sleep -Seconds 3; Open-File 'orders.http'; Start-Sleep -Seconds 1; Key 'Ctrl+Enter'; Start-Sleep -Seconds 3 }
    }
    'ssh' = @{
        Prepare = { Use-Workspace (Leaf 1) @{ 1 = @{ program = 'shell'; name = 'PowerShell' } } }
        Act     = { Start-Sleep -Seconds 3; Until-Changed { Key 'Ctrl+Comma' }; Key 'PgDn'; Key 'PgDn'; Start-Sleep -Seconds 1 }
    }
    'browser' = @{
        Prepare = { Use-Workspace (Leaf 1) @{ 1 = @{ program = 'claude'; scenario = 'claude-idle' } } }
        Act     = {
            Start-Sleep -Seconds 3
            [void](Invoke-Browser 'browser_open' @{ url = "http://localhost:$($script:server.Port)/" })
            Start-Sleep -Seconds 3
            # Una nota come la scriverebbe l'utente: modalitÃ  annotazione, click sull'elemento,
            # testo, gravitÃ , Salva; poi il pannello delle note.
            [void](Invoke-Browser 'browser_eval' @{ expression = 'window.__spritzer.toggleAnnotation()' })
            Start-Sleep -Milliseconds 500
            [void](Invoke-Browser 'browser_click' @{ target = '.grid .card:nth-child(3)' })
            Start-Sleep -Milliseconds 700
            $note = if ($script:lang -eq 'it') { 'Manca il pulsante Â«Add to cartÂ»: il tag Ã¨ scritto <buton>.' } else { 'The "Add to cart" button is missing: the tag is spelled <buton>.' }
            [void](Invoke-Browser 'browser_type' @{ target = '#spr-note'; text = $note })
            [void](Invoke-Browser 'browser_eval' @{ expression = "document.getElementById('spr-severity').value = 'bloccante'" })
            [void](Invoke-Browser 'browser_click' @{ target = '#spr-save' })
            Start-Sleep -Milliseconds 700
            [void](Invoke-Browser 'browser_eval' @{ expression = 'window.__spritzer.showNotes()' })
            Start-Sleep -Seconds 2
        }
    }
    'sandbox' = @{
        Prepare = { Use-Workspace (Leaf 1) @{ 1 = @{ program = 'sandbox' } } }
        Act     = { Start-Sleep -Seconds 20; Text 'cat /etc/alpine-release; uname -sm; ls -l /work'; Key 'Enter'; Start-Sleep -Seconds 3 }
    }
    'env' = @{
        Prepare = { Use-Workspace $agentTree $agentPanes }
        Act     = { Start-Sleep -Seconds 4; Until-Changed { Click ((Client-Width) - 310) 18 }; Start-Sleep -Seconds 1 }
    }
    'settings' = @{
        Prepare = { Use-Workspace (Leaf 1) @{ 1 = @{ program = 'shell'; name = 'PowerShell' } } }
        Act     = { Start-Sleep -Seconds 3; Until-Changed { Key 'Ctrl+Comma' }; Start-Sleep -Seconds 1 }
    }
    'shortcuts' = @{
        Prepare = { Use-Workspace (Leaf 1) @{ 1 = @{ program = 'shell'; name = 'PowerShell' } } }
        Act     = { Start-Sleep -Seconds 3; Until-Changed { Key 'F1' }; Start-Sleep -Seconds 1 }
    }
    'chat-new' = @{
        Prepare = {
            $script:chatFake = $null
            $id = 'c0ffee01-00000001'
            Use-Workspace (Leaf 1) @{ 1 = @{ chat = 'claude'; file = $id } }
            Write-ChatTrust
            Write-ChatProjectAgents $script:lang
            $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
            Write-ChatFile $id (New-ChatBaseEvents $script:lang ($now - 5000))
        }
        Act     = { Start-Sleep -Seconds 3 }
    }
    'chat-permission' = @{
        Prepare = {
            $script:chatFake = $null
            $id = 'c0ffee01-00000002'
            Use-Workspace (Leaf 1) @{ 1 = @{ chat = 'claude'; file = $id } }
            Write-ChatTrust
            $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
            $start = $now - 10000
            $base = New-ChatBaseEvents $script:lang $start
            Write-ChatFile $id $base
            if ($script:lang -eq 'it') {
                $ask = 'Collega i codici sconto al carrello e lancia i test.'
                $intro = "Parto da come il carrello calcola il totale e da cosa c'è già in ``discounts.ts``."
                $read1 = '52 righe'; $read2 = '38 righe'
                $reason = 'Esegue la suite dei test unitari'
            } else {
                $ask = 'Wire discount codes into the cart and run the tests.'
                $intro = "I'll start from how the cart computes the total and from what is already in ``discounts.ts``."
                $read1 = '52 lines'; $read2 = '38 lines'
                $reason = 'Runs the unit test suite'
            }
            $t = $now
            $turn = @(
                (Ev $t @{ type = 'user'; message = [ordered]@{ id = 'u1'; text = $ask } }),
                (Ev ($t + 150) @{ type = 'text_done'; item = 'm1'; text = $intro }),
                (Ev ($t + 200) @{ type = 'step'; step = [ordered]@{ id = 's1'; kind = 'read'; title = 'src/cart.ts'; files = @(@{ path = 'src/cart.ts' }) } }),
                (Ev ($t + 260) @{ type = 'step_done'; id = 's1'; status = 'done'; summary = $read1 }),
                (Ev ($t + 300) @{ type = 'step'; step = [ordered]@{ id = 's2'; kind = 'read'; title = 'src/discounts.ts'; files = @(@{ path = 'src/discounts.ts' }) } }),
                (Ev ($t + 360) @{ type = 'step_done'; id = 's2'; status = 'done'; summary = $read2 }),
                (Ev ($t + 420) @{ type = 'step'; step = [ordered]@{ id = 's3'; kind = 'execute'; title = 'npm test -- --reporter=dot'; detail = $reason } }),
                (Ev ($t + 480) @{ type = 'permission'; request = [ordered]@{ id = 'p1'; step = 's3'; what = @{ kind = 'command'; command = 'npm test -- --reporter=dot' }; cwd = $Project; reason = $reason } })
            )
            $all = @(); $all += $base; $all += $turn
            $script:chatFake = Write-ChatTurnRecording 'permission' $now $all
            $script:askText = $ask
        }
        Act     = { Start-Sleep -Seconds 2; Text $script:askText; Key 'Enter'; Start-Sleep -Seconds 4 }
    }
    'chat-delegate' = @{
        Prepare = {
            $script:chatFake = $null
            $id = 'c0ffee01-00000003'
            Use-Workspace (Leaf 1) @{ 1 = @{ chat = 'claude'; file = $id } }
            Write-ChatTrust
            $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
            $start = $now - 10000
            $base = New-ChatBaseEvents $script:lang $start
            Write-ChatFile $id $base
            if ($script:lang -eq 'it') {
                $ask = 'Collega i codici sconto al carrello, poi fai aggiornare la documentazione e rivedere il diff.'
                $intro = 'Collego gli sconti, poi passo insieme la documentazione a documentatore e la revisione del diff a revisore.'
                $task = 'Aggiorna docs/kb/conversazioni.md con i codici sconto nel totale del carrello.'
                $steps = @(
                    [ordered]@{ kind = 'read'; title = 'README.md'; status = 'done'; summary = '41 righe' },
                    [ordered]@{ kind = 'read'; title = 'docs/kb/conversazioni.md'; status = 'done'; summary = '38 righe' },
                    [ordered]@{ kind = 'edit'; title = 'docs/kb/conversazioni.md'; status = 'done'; summary = '+12 -3' },
                    [ordered]@{ kind = 'execute'; title = 'npm test -- --reporter=dot'; status = 'running' }
                )
                $task2 = 'Rivedi il diff dei codici sconto: casi limite e test mancanti.'
                $steps2 = @(
                    [ordered]@{ kind = 'read'; title = 'src/cart.ts'; status = 'done'; summary = '52 righe' },
                    [ordered]@{ kind = 'read'; title = 'src/discounts.ts'; status = 'running' }
                )
            } else {
                $ask = 'Wire discount codes into the cart, then have the docs updated and the diff reviewed.'
                $intro = 'I wire the discount codes, then hand the docs to documentatore and the diff review to revisore at the same time.'
                $task = 'Update docs/kb/conversations.md with discount codes in the cart total.'
                $steps = @(
                    [ordered]@{ kind = 'read'; title = 'README.md'; status = 'done'; summary = '41 lines' },
                    [ordered]@{ kind = 'read'; title = 'docs/kb/conversations.md'; status = 'done'; summary = '38 lines' },
                    [ordered]@{ kind = 'edit'; title = 'docs/kb/conversations.md'; status = 'done'; summary = '+12 -3' },
                    [ordered]@{ kind = 'execute'; title = 'npm test -- --reporter=dot'; status = 'running' }
                )
                $task2 = 'Review the discount code diff: edge cases and missing tests.'
                $steps2 = @(
                    [ordered]@{ kind = 'read'; title = 'src/cart.ts'; status = 'done'; summary = '52 lines' },
                    [ordered]@{ kind = 'read'; title = 'src/discounts.ts'; status = 'running' }
                )
            }
            $t = $now
            $card = [ordered]@{
                id = 'd1'; agent = 'documentatore'; engine = 'copilot'; task = $task
                status = 'running'; started_at = $t + 350; tokens = 1840; steps = $steps
            }
            $card2 = [ordered]@{
                id = 'd2'; agent = 'revisore'; engine = 'codex'; task = $task2
                status = 'running'; started_at = $t + 420; tokens = 920; steps = $steps2
            }
            $turn = @(
                (Ev $t @{ type = 'user'; message = [ordered]@{ id = 'u1'; text = $ask } }),
                (Ev ($t + 150) @{ type = 'text_done'; item = 'm1'; text = $intro }),
                (Ev ($t + 200) @{ type = 'step'; step = [ordered]@{ id = 's1'; kind = 'read'; title = 'src/discounts.ts'; files = @(@{ path = 'src/discounts.ts' }) } }),
                (Ev ($t + 260) @{ type = 'step_done'; id = 's1'; status = 'done'; summary = $(if ($script:lang -eq 'it') { '38 righe' } else { '38 lines' }) }),
                (Ev ($t + 350) @{ type = 'delegate'; card = $card }),
                (Ev ($t + 420) @{ type = 'delegate'; card = $card2 })
            )
            $all = @(); $all += $base; $all += $turn
            $script:chatFake = Write-ChatTurnRecording 'delegate' $now $all
            $script:askText = $ask
        }
        Act     = { Start-Sleep -Seconds 2; Text $script:askText; Key 'Enter'; Start-Sleep -Seconds 4 }
    }
}

# ---------- esecuzione ----------

$failed = New-Object System.Collections.Generic.List[string]
try {
    Write-Host "Profilo demo in $tempRoot (unitÃ  $D)"
    # Porta 3000 se libera (come nel README del progetto), altrimenti una qualsiasi.
    foreach ($port in 3000, 5173, 0) {
        try { $script:server = New-Object DemoServer((Join-Path $data 'project\public'), $port); break } catch { }
    }
    New-DemoProject
    New-Item -ItemType Directory -Force $Temp, $Local, $Roaming | Out-Null
    Copy-Item (Join-Path $data 'fake-agent.ps1') (Join-Path $UserHome 'fake-agent.ps1') -Force
    New-UsageHistory
    $script:historyFiles = @(Get-ChildItem (Join-Path $UserHome '.claude\projects') -Recurse -File | ForEach-Object { $_.FullName })
    $script:server.Json('/api/orders', (@(
        [ordered]@{ id = 180; customer = 'Bar Centrale'; total = 3380; status = 'shipped'; createdAt = '2026-12-19T02:26:00Z' },
        [ordered]@{ id = 179; customer = 'Morning Tide'; total = 6090; status = 'paid'; createdAt = '2026-12-18T22:58:00Z' },
        [ordered]@{ id = 178; customer = 'Kaffeehaus Linde'; total = 3050; status = 'shipped'; createdAt = '2026-12-18T12:21:00Z' },
        [ordered]@{ id = 177; customer = 'Northwind CafÃ©'; total = 4350; status = 'paid'; createdAt = '2026-12-18T09:40:00Z' },
        [ordered]@{ id = 176; customer = 'CaffÃ¨ Aurora'; total = 2580; status = 'refunded'; createdAt = '2026-12-17T17:05:00Z' }
    ) | ConvertTo-Json -Depth 4))
    $script:server.Json('/api/cart/discount', '{"kind":"percent","code":"WELCOME10","percent":10}')

    foreach ($lang in $Lang) {
        Write-Host "Lingua $lang"
        foreach ($scene in $AllScenes) {
            if ($Scenes -notcontains $scene) { continue }
            $def = $SceneDefs[$scene]
            Write-Host " $scene"
            $script:lang = $lang
            $script:sceneName = $scene
            try {
                Reset-LiveData
                $script:shotW = if ($def.Contains('Width')) { $def.Width } else { $LogicalW }
                $script:shotH = if ($def.Contains('Height')) { $def.Height } else { $LogicalH }
                if ($Width) { $script:shotW = $Width }
                if ($Height) { $script:shotH = $Height }
                $extra = if ($def.Contains('Config')) { $def.Config } else { '' }
                $tail = if ($def.Contains('ConfigTail')) { $def.ConfigTail } else { '' }
                Write-Config $lang $extra $tail
                & $def.Prepare
                [void](Start-Demo $lang)
                & $def.Act
                if (-not [Win32Shots]::IsForeground($script:hwnd)) { [void][Win32Shots]::Activate($script:hwnd) }
                Save-Shot $lang $scene
            } catch {
                Write-Warning "Scena $lang/$scene saltata: $($_.Exception.Message)"
                $failed.Add("$lang/$scene : $($_.Exception.Message)")
            } finally {
                Stop-Demo
                Start-Sleep -Milliseconds 500
            }
        }
    }
} finally {
    Stop-Demo
    Restore-Clipboard
    if ($script:server) { $script:server.Stop() }
    subst "${drive}:" /D | Out-Null
    if ($KeepTemp) {
        Write-Host "Cartella temporanea lasciata: $tempRoot"
    } else {
        Remove-Item $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
        if (Test-Path $tempRoot) { Write-Warning "Non riesco a cancellare del tutto $tempRoot" }
    }
}

Write-Host ''
Write-Host "Scatti: $($report.Count)"
if ($failed.Count) {
    Write-Warning "Scene saltate:"
    $failed | ForEach-Object { Write-Warning "  $_" }
}
