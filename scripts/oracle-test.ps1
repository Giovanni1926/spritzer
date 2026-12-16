# Oracle di prova per spritzer: container Oracle Database Free (immagine ufficiale «lite») in Docker
# dentro la macchina SSH di prova (WSL, scripts/ssh-test.ps1).
#
# Uso:  .\scripts\oracle-test.ps1          avvia (la prima volta scarica l'immagine e crea gli schemi)
#       .\scripts\oracle-test.ps1 -Reset   ricrea gli schemi di prova da zero (chiudere prima le connessioni)
#       .\scripts\oracle-test.ps1 -Stop    ferma il container (i dati restano)
#       .\scripts\oracle-test.ps1 -Remove  elimina il container con i suoi dati (l'immagine resta)
#
# Connessioni (la porta è aperta solo su localhost; la password è $Password qui sotto):
#   servizio        127.0.0.1:1521  servizio FREEPDB1  utente prova
#   SID             127.0.0.1:1521  SID FREE           utente c##prova
#   dal tunnel SSH  ssh -N -L 1522:localhost:1521 spritzer-test, poi 127.0.0.1:1522
# Con "localhost" ogni login dura 2 s in più: Windows prova prima ::1, dove WSL non risponde.
#
# La password è solo per questo database usa e getta, raggiungibile solo da questo PC.
param([switch]$Stop, [switch]$Remove, [switch]$Reset, [string]$Distro = 'Ubuntu', [string]$Password = 'Prova_123')

$name = 'spritzer-oracle'
$image = 'container-registry.oracle.com/database/free:latest-lite'

function Invoke-Docker { wsl.exe -d $Distro -u root --exec docker @args }

if ($Remove) { Invoke-Docker rm -f $name; return }
if ($Stop) { Invoke-Docker stop -t 60 $name; return }

# Tiene acceso WSL e controlla l'accesso SSH.
& "$PSScriptRoot\ssh-test.ps1" -Distro $Distro

wsl.exe -d $Distro -u root --exec sh -c 'command -v docker >/dev/null'
if ($LASTEXITCODE -ne 0) {
    wsl.exe -d $Distro -u root --exec sh -c 'apt-get update -q && DEBIAN_FRONTEND=noninteractive apt-get install -y -q --no-install-recommends docker.io'
    if ($LASTEXITCODE -ne 0) { throw 'installazione di docker.io non riuscita' }
}

$exists = Invoke-Docker ps -aq --filter "name=^$name`$"
if ($exists) {
    Invoke-Docker start $name | Out-Null
} else {
    Invoke-Docker run -d --name $name -p 127.0.0.1:1521:1521 -e "ORACLE_PWD=$Password" $image | Out-Null
}
if ($LASTEXITCODE -ne 0) { throw "il container $name non parte" }

'attendo il database...'
$limit = (Get-Date).AddMinutes(10)
while ((Invoke-Docker inspect -f '{{.State.Health.Status}}' $name) -ne 'healthy') {
    if ((Get-Date) -gt $limit) { throw "database non pronto dopo 10 minuti: docker logs $name" }
    Start-Sleep -Seconds 3
}

# Il file segnaposto dentro il container dice che gli schemi ci sono già.
Invoke-Docker exec $name test -f /tmp/spritzer-schemi
if ($Reset -or $LASTEXITCODE -ne 0) {
    wsl.exe -d $Distro -u root --cd $PSScriptRoot --exec docker cp -q oracle-test.sql "${name}:/tmp/oracle-test.sql"
    foreach ($schema in @(@('prova', 'FREEPDB1'), @('c##prova', 'CDB$ROOT'))) {
        # NLS_LANG: il file è in UTF-8.
        Invoke-Docker exec -e NLS_LANG=.AL32UTF8 $name sqlplus -s -l / as sysdba '@/tmp/oracle-test.sql' $schema[0] $Password $schema[1]
        if ($LASTEXITCODE -ne 0) { throw "schema $($schema[0]) non creato" }
    }
    Invoke-Docker exec $name touch /tmp/spritzer-schemi
}
"ok: 127.0.0.1:1521  servizio FREEPDB1 (prova)  SID FREE (c##prova)"
