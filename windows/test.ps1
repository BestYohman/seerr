# Installs, updates and removes Seerr the way somebody would, on a spare machine.
param([Parameter(Mandatory)][string]$Setup)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$app = "$env:ProgramFiles\Seerr"
$data = "$env:ProgramData\Seerr"
$url = 'http://127.0.0.1:5055'

function Assert($Condition, [string]$What) {
    if (-not $Condition) {
        Get-ChildItem "$data\logs" -Force -ErrorAction SilentlyContinue | Out-String | Write-Host
        Get-Content "$data\logs\*.log" -Tail 40 -ErrorAction SilentlyContinue | Write-Host
        Get-Content "$env:TEMP\install.log" -Tail 40 -ErrorAction SilentlyContinue | Write-Host
        throw "FAILED: $What"
    }
    Write-Host "ok: $What"
}

function Install {
    $p = Start-Process $Setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$env:TEMP\install.log`"" -Wait -PassThru
    Write-Host "   took $([int]((Get-Date) - $p.StartTime).TotalSeconds) seconds"
    $p.ExitCode
}

# Port already taken
$listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Any, 5055)
$listener.Start()
Assert ((Install) -ne 0) 'refuses while another program uses the port'
$listener.Stop()
Assert (-not (Get-Service Seerr -ErrorAction SilentlyContinue)) 'and leaves nothing running'

# First install
Assert ((Install) -eq 0) 'installs'
$service = Get-CimInstance Win32_Service -Filter "Name='Seerr'"
Assert ($service.State -eq 'Running') 'the service runs'
Assert ($service.StartMode -eq 'Auto') 'the service starts with Windows'
Assert ($service.StartName -eq 'NT AUTHORITY\LocalService') 'the service has few rights'
Assert (Get-NetFirewallRule -DisplayName 'Seerr' -ErrorAction SilentlyContinue) 'other devices can reach it'
$status = Invoke-RestMethod "$url/api/v1/status"
Assert ($status.commitTag -eq $env:COMMIT_TAG) "it is this version, $($status.version)"
$page = Invoke-WebRequest "$url/setup" -UseBasicParsing
Assert ($page.Content -match '<h1[^>]*>Setup') 'the first page is there'
$script = [regex]::Match($page.Content, '/_next/static/[^"]+\.js').Value
Assert ((Invoke-WebRequest "$url$script" -UseBasicParsing).StatusCode -eq 200) 'with its scripts'
$acl = (Get-Acl $data).Access.IdentityReference.Value
Assert (-not ($acl -match 'Users|Everyone')) 'other accounts cannot read the settings'

# With people in it, using the database and password modules made for Windows
Stop-Service Seerr
$env:CONFIG_DIRECTORY = $data
$env:NODE_ENV = 'production'
Push-Location "$app\app"
& "$app\node\node.exe" -e "require('./dist/utils/seedTestDb').seedTestDb({preserveDb:true,withMigrations:true,allowOutsideTest:true}).then(()=>process.exit(0),e=>{console.error(e);process.exit(1)})"
Assert ($LASTEXITCODE -eq 0) 'the database works'
Pop-Location
Start-Service Seerr
& "$app\wait.ps1"
$login = Invoke-RestMethod "$url/api/v1/auth/local" -Method Post -ContentType 'application/json' -Body '{"email":"admin@seerr.dev","password":"test1234"}' -SessionVariable session
Assert ($login.id -eq 1) 'signing in works'
$logs = Invoke-RestMethod "$url/api/v1/settings/logs?take=5" -WebSession $session
Assert ($logs.results.Count -gt 0) 'the log page has something to show'
$books = Invoke-RestMethod "$url/api/v1/settings/books" -WebSession $session
Assert ($books.listenarr.enabled -eq $false) 'the audiobook settings are there'

# Installing again, as an update does
Assert ((Install) -eq 0) 'updates'
$login = Invoke-RestMethod "$url/api/v1/auth/local" -Method Post -ContentType 'application/json' -Body '{"email":"admin@seerr.dev","password":"test1234"}'
Assert ($login.id -eq 1) 'and keeps the people and settings'

# With the updater from the Start menu, which gets the published version
Set-Content "$app\version.txt" '0.0.1'
& "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$app\update.ps1" -Quiet | Write-Host
Assert ($LASTEXITCODE -eq 0) 'the updater works'
Assert ((Get-Content "$app\version.txt") -ne '0.0.1') 'and installed the published version'
Assert ((Get-Service Seerr).Status -eq 'Running') 'which runs'

# Removing
Start-Process "$app\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES' -Wait
for ($i = 0; $i -lt 30 -and (Test-Path $app); $i++) { Start-Sleep 2 }
Assert (-not (Get-Service Seerr -ErrorAction SilentlyContinue)) 'removes the service'
Assert (-not (Test-Path "$app\app")) 'removes the program'
Assert (Test-Path "$data\settings.json") 'keeps the settings'
