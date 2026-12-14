# Disinstallazione di Spritzer (installato da install.ps1 in %LOCALAPPDATA%\Programs\spritzer).
#
#   powershell -ExecutionPolicy Bypass -File "%LOCALAPPDATA%\Programs\spritzer\uninstall.ps1" [-Purge] [-Quiet]
#
# -Purge cancella anche le impostazioni e i dati: %APPDATA%\spritzer e %LOCALAPPDATA%\spritzer
#        (layout salvati, connessioni SSH, profili WebView2 del browser e della sandbox).
# -Quiet non fa domande (usato da "App installate" per la disinstallazione silenziosa).
param(
    [switch]$Purge,
    [switch]$Quiet
)

$ErrorActionPreference = 'Stop'

$InstallDir = Join-Path $env:LOCALAPPDATA 'Programs\spritzer'
$UninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\spritzer'
$exePath = Join-Path $InstallDir 'spritzer.exe'

function Write-Step([string]$msg) { Write-Host "  $msg" }
function Write-Warn([string]$msg) { Write-Host "  ! $msg" -ForegroundColor Yellow }

Write-Host ''
Write-Host 'Spritzer - disinstallazione' -ForegroundColor Cyan
Write-Host ''

# --- Chiusura dell'app ----------------------------------------------------------------------------
$running = @(Get-Process -Name spritzer -ErrorAction SilentlyContinue | Where-Object {
    try { $_.Path -and ($_.Path -ieq $exePath) } catch { $false }
})
if ($running.Count -gt 0) {
    if (-not $Quiet) {
        Write-Warn 'Spritzer e'' in esecuzione: verra'' chiuso, con i terminali aperti.'
        $ans = Read-Host '  Continuare? [s/N]'
        if ($ans -notmatch '^[sSyY]') { Write-Step 'Disinstallazione annullata.'; return }
    }
    $running | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 800
}

# --- PATH dell'utente ------------------------------------------------------------------------------
$envKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
try {
    if ($envKey -and ($envKey.GetValueNames() -contains 'Path')) {
        $cur = [string]$envKey.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $kind = $envKey.GetValueKind('Path')
        $parts = @($cur -split ';' | Where-Object { $_ -ne '' })
        $keep = @($parts | Where-Object { [Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') -ine $InstallDir.TrimEnd('\') })
        if ($keep.Count -ne $parts.Count) {
            $envKey.SetValue('Path', ($keep -join ';'), $kind)
            Add-Type -Namespace SpritzerUninstall -Name Native -MemberDefinition @'
[DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, UIntPtr wParam, string lParam, uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);
'@ -ErrorAction SilentlyContinue
            $r = [UIntPtr]::Zero
            [void][SpritzerUninstall.Native]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [UIntPtr]::Zero, 'Environment', 2, 5000, [ref]$r)
            Write-Step 'Cartella tolta dal PATH dell''utente.'
        }
    }
} finally { if ($envKey) { $envKey.Close() } }

# --- Collegamento e voce in "App installate" -------------------------------------------------------
$lnk = Join-Path ([Environment]::GetFolderPath('Programs')) 'Spritzer.lnk'
if (Test-Path $lnk) { Remove-Item $lnk -Force; Write-Step 'Collegamento del menu Start rimosso.' }
if (Test-Path $UninstallKey) { Remove-Item $UninstallKey -Recurse -Force; Write-Step 'Voce in "App installate" rimossa.' }

# --- Cartella di installazione ---------------------------------------------------------------------
# Lo script stesso sta nella cartella: PowerShell lo ha gia' letto, quindi si puo' cancellare.
# Se lo si esegue da li', la cartella corrente si sposta altrove per non bloccarla.
if ((Get-Location).Path -like "$InstallDir*") { Set-Location $env:USERPROFILE }
if (Test-Path $InstallDir) {
    $removed = $false
    for ($i = 0; $i -lt 5 -and -not $removed; $i++) {
        try { Remove-Item -Path $InstallDir -Recurse -Force; $removed = $true }
        catch { Start-Sleep -Milliseconds 600 }
    }
    if ($removed) { Write-Step "Cartella $InstallDir cancellata." }
    else { Write-Warn "Non riesco a cancellare $InstallDir (file in uso?): cancellala a mano." }
}

# --- Dati dell'utente (solo con -Purge) ------------------------------------------------------------
$dataDirs = @((Join-Path $env:APPDATA 'spritzer'), (Join-Path $env:LOCALAPPDATA 'spritzer'))
if ($Purge) {
    foreach ($d in $dataDirs) {
        if (Test-Path $d) {
            try { Remove-Item -Path $d -Recurse -Force; Write-Step "Dati cancellati: $d" }
            catch { Write-Warn "Non riesco a cancellare $d : $($_.Exception.Message)" }
        }
    }
} else {
    $left = @($dataDirs | Where-Object { Test-Path $_ })
    if ($left.Count -gt 0) {
        Write-Step 'Impostazioni e dati restano in:'
        foreach ($d in $left) { Write-Step "  $d" }
        Write-Step 'Per cancellarli: ripeti con -Purge.'
    }
}

Write-Host ''
Write-Warn 'Se avevi registrato hook, statusLine o il server MCP di Spritzer in Claude Code o Codex'
Write-Warn '(settings.json, config.toml), quelle voci puntano ancora a spritzer.exe: toglile a mano.'
Write-Host ''
Write-Host '  Spritzer disinstallato.' -ForegroundColor Green
Write-Host ''
