# Installer di Spritzer per Windows (x64), per utente, senza diritti di amministratore.
#
#   irm https://github.com/Giovanni1926/spritzer/releases/latest/download/install.ps1 | iex
#
# Con parametri:
#   & ([scriptblock]::Create((irm https://github.com/Giovanni1926/spritzer/releases/latest/download/install.ps1))) -Version 0.2.3
# Oppure con variabili d'ambiente: SPRITZER_VERSION, SPRITZER_BASE_URL (cartella con zip e
# SHA256SUMS.txt, per le prove in locale), SPRITZER_NO_SHORTCUT=1, SPRITZER_NO_PATH=1,
# SPRITZER_NO_UNINSTALL_ENTRY=1 (solo per le prove: non tocca il registro di Windows).
#
# L'installazione e l'aggiornamento sostituiscono solo i file del programma in
# %LOCALAPPDATA%\Programs\spritzer: impostazioni, layout e dati in %APPDATA%\spritzer e
# %LOCALAPPDATA%\spritzer (indici .spx compresi) restano intatti. Non si esegue mai
# `uninstall.ps1 -Purge`: la pulizia completa e' solo la disinstallazione esplicita.
#
# Funziona in Windows PowerShell 5.1 e in PowerShell 7. Spritzer e' software libero sotto
# licenza Apache-2.0: https://github.com/Giovanni1926/spritzer
param(
    [string]$Version = $env:SPRITZER_VERSION,
    [string]$BaseUrl = $env:SPRITZER_BASE_URL,
    [switch]$NoShortcut,
    [switch]$NoPath
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # Invoke-WebRequest in PS 5.1 e' lentissimo con la barra
Set-StrictMode -Version 2

$Repo = 'Giovanni1926/spritzer'
$Target = 'x86_64-pc-windows-msvc'
$InstallDir = Join-Path $env:LOCALAPPDATA 'Programs\spritzer'
$UninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\spritzer'
if ($env:SPRITZER_NO_SHORTCUT -eq '1') { $NoShortcut = $true }
if ($env:SPRITZER_NO_PATH -eq '1') { $NoPath = $true }

function Write-Step([string]$msg) { Write-Host "  $msg" }
function Write-Warn([string]$msg) { Write-Host "  ! $msg" -ForegroundColor Yellow }
function Stop-Install([string]$msg) {
    Write-Host "  x $msg" -ForegroundColor Red
    # `exit` chiuderebbe la finestra di chi usa `irm | iex`: si lancia un errore.
    throw "Installazione di Spritzer interrotta: $msg"
}

Write-Host ''
Write-Host 'Spritzer - installazione' -ForegroundColor Cyan
Write-Host ''

# --- 1. TLS 1.2 (PowerShell 5.1 parte con TLS 1.0, rifiutato da GitHub) ----------------------
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch { }

# --- 2. Controlli -----------------------------------------------------------------------------
$build = [Environment]::OSVersion.Version.Build
if ([Environment]::OSVersion.Platform -ne 'Win32NT' -or $build -lt 17763) {
    Stop-Install "serve Windows 10 versione 1809 (build 17763) o successiva per ConPTY; trovata build $build."
}
if (-not [Environment]::Is64BitOperatingSystem) {
    Stop-Install 'serve Windows a 64 bit.'
}
$arch = $env:PROCESSOR_ARCHITECTURE
if ($env:PROCESSOR_ARCHITEW6432) { $arch = $env:PROCESSOR_ARCHITEW6432 }
if ($arch -eq 'ARM64') {
    Write-Warn "Windows ARM64: Spritzer e' compilato per x64 e girera' in emulazione."
}

$wv2 = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
$wv2Keys = @(
    "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$wv2",
    "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$wv2",
    "HKCU:\Software\Microsoft\EdgeUpdate\Clients\$wv2"
)
$hasWebView2 = $false
foreach ($k in $wv2Keys) {
    $pv = (Get-ItemProperty -Path $k -Name pv -ErrorAction SilentlyContinue)
    if ($pv -and $pv.pv -and $pv.pv -ne '0.0.0.0') { $hasWebView2 = $true; break }
}
if (-not $hasWebView2) {
    Write-Warn 'Microsoft Edge WebView2 Runtime non trovato: browser di debug e Linux sandbox non funzioneranno.'
    Write-Warn 'Si scarica da https://developer.microsoft.com/microsoft-edge/webview2/ (terminali e agenti funzionano anche senza).'
}

# --- 3. Licenza (nessuna accettazione: Apache-2.0 non la richiede) ---------------------------
Write-Step "Spritzer e' software libero, licenza Apache-2.0, fornito cosi' com'e', senza garanzie."
Write-Step "Licenza e avvisi di terze parti: https://github.com/$Repo (LICENSE, NOTICE, THIRD-PARTY-NOTICES.md)"
Write-Host ''

# --- 4. Download e verifica -------------------------------------------------------------------
$Version = "$Version".Trim().TrimStart('v')
if (-not $BaseUrl) {
    if ($Version) { $BaseUrl = "https://github.com/$Repo/releases/download/v$Version" }
    else { $BaseUrl = "https://github.com/$Repo/releases/latest/download" }
}
$BaseUrl = $BaseUrl.TrimEnd('/')

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("spritzer-install-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    $sumsPath = Join-Path $tmp 'SHA256SUMS.txt'
    Write-Step "Scarico l'elenco dei file da $BaseUrl"
    try { Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $sumsPath -UseBasicParsing }
    catch { Stop-Install "impossibile scaricare $BaseUrl/SHA256SUMS.txt ($($_.Exception.Message))." }

    # Righe "<hash>  <file>": la versione si ricava dal nome dello zip, cosi' `latest` funziona
    # senza interrogare l'API di GitHub.
    $zipName = $null; $expected = $null
    foreach ($line in Get-Content $sumsPath) {
        if ($line -match '^([0-9a-fA-F]{64})\s+\*?(spritzer-([0-9][^\s]*)-x86_64-pc-windows-msvc\.zip)\s*$') {
            if (-not $Version -or $Matches[3] -eq $Version) {
                $expected = $Matches[1].ToLowerInvariant(); $zipName = $Matches[2]; $Version = $Matches[3]
                break
            }
        }
    }
    if (-not $zipName) { Stop-Install "nessun pacchetto $Target per la versione richiesta in SHA256SUMS.txt." }

    $zipPath = Join-Path $tmp $zipName
    Write-Step "Scarico $zipName"
    try { Invoke-WebRequest -Uri "$BaseUrl/$zipName" -OutFile $zipPath -UseBasicParsing }
    catch { Stop-Install "impossibile scaricare $BaseUrl/$zipName ($($_.Exception.Message))." }

    $actual = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $expected) {
        Stop-Install "SHA-256 non corrispondente per $zipName (atteso $expected, ottenuto $actual). File corrotto o alterato: non installo."
    }
    Write-Step 'SHA-256 verificato.'

    $extract = Join-Path $tmp 'pkg'
    Expand-Archive -Path $zipPath -DestinationPath $extract -Force
    $root = $extract
    $sub = @(Get-ChildItem -Path $extract -Directory)
    if (-not (Test-Path (Join-Path $root 'spritzer.exe')) -and $sub.Count -eq 1) { $root = $sub[0].FullName }
    if (-not (Test-Path (Join-Path $root 'spritzer.exe'))) { Stop-Install 'spritzer.exe non trovato nel pacchetto.' }

    # --- 5. Chiusura dell'app e copia -----------------------------------------------------------
    $exePath = Join-Path $InstallDir 'spritzer.exe'
    $running = @(Get-Process -Name spritzer -ErrorAction SilentlyContinue | Where-Object {
        try { $_.Path -and ($_.Path -ieq $exePath) } catch { $false }
    })
    if ($running.Count -gt 0) {
        $interactive = [Environment]::UserInteractive -and -not ([Console]::IsInputRedirected)
        if ($interactive) {
            Write-Warn "Spritzer e' in esecuzione. Chiudilo (i terminali aperti verranno chiusi) e premi Invio,"
            $ans = Read-Host "  oppure scrivi 'c' per chiuderlo ora"
            if ($ans -match '^[cC]') { $running | Stop-Process -Force -ErrorAction SilentlyContinue }
        } else {
            Stop-Install "Spritzer e' in esecuzione: chiudilo e ripeti l'installazione."
        }
        Start-Sleep -Milliseconds 500
        $still = @(Get-Process -Name spritzer -ErrorAction SilentlyContinue | Where-Object {
            try { $_.Path -and ($_.Path -ieq $exePath) } catch { $false }
        })
        if ($still.Count -gt 0) { Stop-Install "Spritzer e' ancora in esecuzione: chiudilo e ripeti l'installazione." }
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    # Si sostituiscono solo i file del pacchetto: nella cartella non ci sono dati dell'utente.
    # Anche in aggiornamento non si tocca %APPDATA%\spritzer ne' %LOCALAPPDATA%\spritzer
    # (indici .spx compresi): la compatibilita' dei dati la gestisce l'app, solo se serve.
    Get-ChildItem -Path $root -Force | ForEach-Object {
        $dest = Join-Path $InstallDir $_.Name
        if (Test-Path $dest) { Remove-Item -Path $dest -Recurse -Force }
        Copy-Item -Path $_.FullName -Destination $dest -Recurse -Force
    }
    Write-Step "Installato in $InstallDir"
} finally {
    Remove-Item -Path $tmp -Recurse -Force -ErrorAction SilentlyContinue
}

# --- 6. PATH dell'utente (per `spritzer hook`, `statusline`, `mcp`) -----------------------------
Add-Type -Namespace SpritzerInstall -Name Native -MemberDefinition @'
[DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, UIntPtr wParam, string lParam, uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);
'@ -ErrorAction SilentlyContinue
function Send-EnvironmentChange {
    $r = [UIntPtr]::Zero
    # HWND_BROADCAST, WM_SETTINGCHANGE, SMTO_ABORTIFHUNG
    [void][SpritzerInstall.Native]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [UIntPtr]::Zero, 'Environment', 2, 5000, [ref]$r)
}

if (-not $NoPath) {
    # Lettura senza espandere le variabili (%USERPROFILE%...), per non riscriverle espanse.
    $envKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    try {
        $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
        $cur = ''
        if ($envKey.GetValueNames() -contains 'Path') {
            $cur = [string]$envKey.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $kind = $envKey.GetValueKind('Path')
        }
        $parts = @($cur -split ';' | Where-Object { $_ -ne '' })
        $already = $parts | Where-Object { [Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') -ieq $InstallDir.TrimEnd('\') }
        if (-not $already) {
            $envKey.SetValue('Path', (($parts + $InstallDir) -join ';'), $kind)
            Send-EnvironmentChange
            Write-Step 'Cartella aggiunta al PATH dell''utente (vale per i nuovi terminali).'
        }
    } finally { $envKey.Close() }
    if (-not (($env:Path -split ';') -contains $InstallDir)) { $env:Path = "$env:Path;$InstallDir" }
}

# --- 7. Collegamento nel menu Start -----------------------------------------------------------
# Identita' dell'app sul collegamento (System.AppUserModel.ID), uguale a quella che si da' la
# finestra (src/boundary/platform/win32/window.rs), e avviso a Explorer che le icone sono cambiate.
# Explorer tiene le icone per percorso e l'aggiornamento non cambia quello dell'exe: senza, la barra
# delle applicazioni resta con l'icona vecchia.
$AppId = 'GiovanniBalzano.Spritzer'
function Update-ShortcutIdentity([string[]]$paths, [string]$exe) {
    if (-not ('SpritzerInstall.Shortcut' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
namespace SpritzerInstall {
    [StructLayout(LayoutKind.Sequential, Pack = 4)]
    public struct PropertyKey { public Guid Format; public uint Id; }
    [StructLayout(LayoutKind.Sequential)]
    public struct PropVariant { public ushort Type; public ushort R1, R2, R3; public IntPtr Value; public IntPtr Pad; }
    [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IPropertyStore {
        void GetCount(out uint count);
        void GetAt(uint index, out PropertyKey key);
        void GetValue(ref PropertyKey key, out PropVariant value);
        void SetValue(ref PropertyKey key, ref PropVariant value);
        void Commit();
    }
    public static class Shortcut {
        [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
        static extern void SHChangeNotify(int what, uint flags, string item1, IntPtr item2);
        public static void NotifyIcons(string[] paths) {
            // SHCNE_UPDATEITEM con SHCNF_PATHW | SHCNF_FLUSH, poi SHCNE_ASSOCCHANGED.
            foreach (string p in paths) SHChangeNotify(0x2000, 0x1005, p, IntPtr.Zero);
            SHChangeNotify(0x08000000, 0x1000, null, IntPtr.Zero);
        }
        public static void SetAppId(string path, string id) {
            object link = Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("00021401-0000-0000-C000-000000000046")));
            PropVariant value = new PropVariant();
            try {
                ((IPersistFile)link).Load(path, 2);
                PropertyKey key = new PropertyKey();
                key.Format = new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3");
                key.Id = 5;
                value.Type = 31;
                value.Value = Marshal.StringToCoTaskMemUni(id);
                IPropertyStore store = (IPropertyStore)link;
                store.SetValue(ref key, ref value);
                store.Commit();
                ((IPersistFile)link).Save(path, true);
            } finally {
                Marshal.FreeCoTaskMem(value.Value);
                Marshal.FinalReleaseComObject(link);
            }
        }
    }
}
'@
    }
    foreach ($p in $paths) { [SpritzerInstall.Shortcut]::SetAppId($p, $AppId) }
    [SpritzerInstall.Shortcut]::NotifyIcons(@($exe) + $paths)
}

if (-not $NoShortcut) {
    $programs = [Environment]::GetFolderPath('Programs')
    $lnk = Join-Path $programs 'Spritzer.lnk'
    try {
        $shell = New-Object -ComObject WScript.Shell
        $sc = $shell.CreateShortcut($lnk)
        $sc.TargetPath = Join-Path $InstallDir 'spritzer.exe'
        $sc.WorkingDirectory = $env:USERPROFILE
        $sc.IconLocation = (Join-Path $InstallDir 'spritzer.exe') + ',0'
        $sc.Description = 'Spritzer: terminali e agenti di coding'
        $sc.Save()
        Write-Step 'Collegamento creato nel menu Start.'
    } catch { Write-Warn "collegamento nel menu Start non creato: $($_.Exception.Message)" }
    # Anche le icone gia' fissate alla barra, o la finestra aprirebbe un secondo bottone.
    try {
        $exeTarget = Join-Path $InstallDir 'spritzer.exe'
        $links = @($lnk)
        $pinned = Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar'
        if (Test-Path $pinned) {
            $links += @(Get-ChildItem -Path $pinned -Filter *.lnk | Where-Object { $shell.CreateShortcut($_.FullName).TargetPath -ieq $exeTarget } | ForEach-Object { $_.FullName })
        }
        Update-ShortcutIdentity @($links | Where-Object { Test-Path $_ }) $exeTarget
    } catch { Write-Warn "icona della barra delle applicazioni non aggiornata: $($_.Exception.Message)" }
}

# --- 8. Voce in "App installate" ----------------------------------------------------------------
$uninstallPs1 = Join-Path $InstallDir 'uninstall.ps1'
if ($env:SPRITZER_NO_UNINSTALL_ENTRY -ne '1') {
    $psExe = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    New-Item -Path $UninstallKey -Force | Out-Null
    $size = [int]((Get-ChildItem -Path $InstallDir -Recurse -File | Measure-Object -Property Length -Sum).Sum / 1KB)
    $values = @{
        DisplayName     = 'Spritzer'
        DisplayVersion  = $Version
        Publisher       = 'Giovanni Balzano'
        InstallLocation = $InstallDir
        DisplayIcon     = (Join-Path $InstallDir 'spritzer.exe')
        UninstallString = "`"$psExe`" -NoProfile -ExecutionPolicy Bypass -File `"$uninstallPs1`""
        QuietUninstallString = "`"$psExe`" -NoProfile -ExecutionPolicy Bypass -File `"$uninstallPs1`" -Quiet"
        URLInfoAbout    = "https://github.com/$Repo"
        HelpLink        = "https://github.com/$Repo/issues"
        InstallDate     = (Get-Date -Format 'yyyyMMdd')
    }
    foreach ($name in $values.Keys) { Set-ItemProperty -Path $UninstallKey -Name $name -Value $values[$name] }
    Set-ItemProperty -Path $UninstallKey -Name EstimatedSize -Value $size -Type DWord
    Set-ItemProperty -Path $UninstallKey -Name NoModify -Value 1 -Type DWord
    Set-ItemProperty -Path $UninstallKey -Name NoRepair -Value 1 -Type DWord
}

# --- 9. Fine --------------------------------------------------------------------------------------
$exe = Join-Path $InstallDir 'spritzer.exe'
# Versione dalle risorse dell'exe (VERSIONINFO): `spritzer --version` e' un'app GUI e PowerShell
# non sempre ne aspetta l'output. Lanciarlo qui servirebbe solo a farlo analizzare all'antivirus.
$ver = $null
try { $ver = 'spritzer ' + (Get-Item $exe).VersionInfo.ProductVersion } catch { }
if (-not $ver -or $ver -eq 'spritzer ') { $ver = "spritzer $Version" }
Write-Host ''
Write-Host "  $ver installato." -ForegroundColor Green
Write-Host '  Avvio: menu Start > Spritzer, oppure `spritzer` in un nuovo terminale.'
Write-Host "  Disinstallazione: Impostazioni > App installate > Spritzer, oppure"
Write-Host "    powershell -ExecutionPolicy Bypass -File `"$uninstallPs1`" [-Purge]"
Write-Host ''
