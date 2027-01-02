# Installs, updates and removes Seerr the way somebody would, on a spare machine:
# first over the published Node.js version, as people who have it will.
param([Parameter(Mandatory)][string]$Setup, [string]$Earlier)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$app = "$env:ProgramFiles\Seerr"
$data = "$env:ProgramData\Seerr"
$url = 'http://127.0.0.1:5055'

function Assert($Condition, [string]$What) {
    if (-not $Condition) {
        Get-ChildItem "$data\logs" -Force -ErrorAction SilentlyContinue | Out-String | Write-Host
        Get-Content "$data\logs\*.log" -Tail 40 -ErrorAction SilentlyContinue | Write-Host
        Get-Content "$env:TEMP\install.log" -Tail 60 -ErrorAction SilentlyContinue | Write-Host
        throw "FAILED: $What"
    }
    Write-Host "ok: $What"
}

function Install([string]$File = $Setup) {
    $p = Start-Process $File -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$env:TEMP\install.log`"" -Wait -PassThru
    Write-Host "   took $([int]((Get-Date) - $p.StartTime).TotalSeconds) seconds"
    $p.ExitCode
}

function SignIn {
    Invoke-RestMethod "$url/api/v1/auth/local" -Method Post -ContentType 'application/json' -Body '{"email":"admin@seerr.dev","password":"test1234"}' -SessionVariable script:session
}

# Port already taken
$listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Any, 5055)
$listener.Start()
Assert ((Install) -ne 0) 'refuses while another program uses the port'
$listener.Stop()
Assert (-not (Get-Service Seerr -ErrorAction SilentlyContinue)) 'and leaves nothing running'

# The Node.js version first, with a person in its database
if ($Earlier) {
    Assert ((Install $Earlier) -eq 0) 'the earlier Node.js version installs'
    & "$app\wait.ps1"
    Assert ($LASTEXITCODE -eq 0) 'and runs'
    Assert (Test-Path "$app\node\node.exe") 'with Node.js'
}

# This version
Assert ((Install) -eq 0) 'installs'
$service = Get-CimInstance Win32_Service -Filter "Name='Seerr'"
Assert ($service.State -eq 'Running') 'the service runs'
Assert ($service.StartMode -eq 'Auto') 'the service starts with Windows'
Assert ($service.StartName -eq 'NT AUTHORITY\LocalService') 'the service has few rights'
Assert ($service.PathName -like "*\Seerr\seerr.exe*service*") "the service is seerr.exe ($($service.PathName))"
Assert (-not (Test-Path "$app\node")) 'Node.js is gone'
Assert (-not (Test-Path "$app\app")) 'the old program files are gone'
Assert (-not (Test-Path "$app\service")) 'the old service program is gone'
Assert (Get-NetFirewallRule -DisplayName 'Seerr' -ErrorAction SilentlyContinue) 'other devices can reach it'
$rule = Get-NetFirewallRule -DisplayName 'Seerr' | Get-NetFirewallApplicationFilter
Assert ($rule.Program -like '*\seerr.exe') 'for this program'
$status = Invoke-RestMethod "$url/api/v1/status"
Assert ($status.commitTag -eq $env:COMMIT_TAG) "it is this version, $($status.version)"
$page = Invoke-WebRequest "$url/setup" -UseBasicParsing
Assert ($page.Content -match '<h1[^>]*>') 'the first page is there'
$style = [regex]::Match($page.Content, '/assets/seerr\.css[^"]*').Value
Assert ((Invoke-WebRequest "$url$style" -UseBasicParsing).StatusCode -eq 200) 'with its styles'
$acl = (Get-Acl $data).Access.IdentityReference.Value
Assert (-not ($acl -match 'Users|Everyone')) 'other accounts cannot read the settings'
Assert (Test-Path "$data\db\db.sqlite3") 'the database is where it was'
Assert ((Get-ChildItem "$data\logs\seerr-*.log").Count -gt 0) 'it writes its log there'

# With a person in the database
Stop-Service Seerr
$hash = '$2b$12$wjj7BxEpsmIu6RLuj.pdO.CoH3sRwrjK4HGlueBoOd0hF2rKaTrTW'
python -c "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute('INSERT INTO user (email, username, permissions, avatar, userType, password) VALUES (?,?,?,?,?,?)', ('admin@seerr.dev','Admin',2,'/avatarproxy/1',2,sys.argv[2])); c.commit()" "$data\db\db.sqlite3" $hash
Assert ($LASTEXITCODE -eq 0) 'a person can be added'
Start-Service Seerr
& "$app\wait.ps1"
$login = SignIn
Assert ($login.email -eq 'admin@seerr.dev') 'signing in works'
$logs = Invoke-RestMethod "$url/api/v1/settings/logs?take=5" -WebSession $session
Assert ($logs.results.Count -gt 0) 'the log page has something to show'
$books = Invoke-RestMethod "$url/api/v1/settings/books" -WebSession $session
Assert ($books.listenarr.enabled -eq $false) 'the audiobook settings are there'

# Installing again, as an update does
Assert ((Install) -eq 0) 'updates'
$login = SignIn
Assert ($login.email -eq 'admin@seerr.dev') 'and keeps the people and settings'
Assert ((Get-CimInstance Win32_Service -Filter "Name='Seerr'").State -eq 'Running') 'and runs'

# The updater from the Start menu knows this is the newest it can have
Set-Content "$app\version.txt" '999.0.0'
& "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$app\update.ps1" -Quiet | Write-Host
Assert ($LASTEXITCODE -eq 0) 'the updater works'

# Removing
Start-Process "$app\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES' -Wait
for ($i = 0; $i -lt 30 -and (Test-Path "$app\seerr.exe"); $i++) { Start-Sleep 2 }
Assert (-not (Get-Service Seerr -ErrorAction SilentlyContinue)) 'removes the service'
Assert (-not (Test-Path "$app\seerr.exe")) 'removes the program'
Assert (-not (Get-NetFirewallRule -DisplayName 'Seerr' -ErrorAction SilentlyContinue)) 'removes the firewall rule'
Assert (Test-Path "$data\settings.json") 'keeps the settings'
