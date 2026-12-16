# Macchina SSH di prova per spritzer: sshd di WSL (Ubuntu) su localhost:2222, accesso solo con
# la chiave %USERPROFILE%\.ssh\spritzer_test_ed25519 (alias `spritzer-test` in ~/.ssh/config).
#
# Uso:  .\scripts\ssh-test.ps1          avvia WSL e lo tiene acceso (processo nascosto)
#       .\scripts\ssh-test.ps1 -Stop    ferma il processo che tiene acceso WSL
#
# WSL spegne la distribuzione quando nessun processo wsl.exe è attivo: il processo nascosto
# (`sleep infinity`) la tiene accesa, e systemd avvia sshd (ssh.socket) all'avvio.
param([switch]$Stop, [string]$Distro = 'Ubuntu')

$marker = 'spritzer-ssh-test-keepalive'
$keep = Get-CimInstance Win32_Process -Filter "Name = 'wsl.exe'" | Where-Object { $_.CommandLine -like "*$marker*" }

if ($Stop) {
    $keep | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
    "fermato ($(@($keep).Count) processi)"
    return
}

if (-not $keep) {
    Start-Process wsl.exe -ArgumentList "-d $Distro -u root -- bash -c 'exec -a $marker sleep infinity'" -WindowStyle Hidden
    Start-Sleep -Seconds 2
}
wsl.exe -d $Distro -u root -- systemctl start ssh.socket
ssh.exe -o BatchMode=yes -o ConnectTimeout=5 spritzer-test 'echo "ok: $(whoami)@$(hostname) $(pwd)"'
