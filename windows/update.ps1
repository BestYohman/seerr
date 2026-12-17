# Gets the newest installer from this fork's own releases and runs it.
# -Quiet asks nothing and shows nothing, for a scheduled task.
param([string]$Repository = 'BestYohman/seerr', [switch]$Quiet)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
Add-Type -AssemblyName System.Windows.Forms

function Show-Message([string]$Text, [string]$Buttons = 'OK', [string]$Icon = 'Information') {
    if ($Quiet) { Write-Host $Text; return 'Yes' }
    # In front of other windows, so it gets the focus and is read out
    $owner = New-Object System.Windows.Forms.Form -Property @{ TopMost = $true }
    [System.Windows.Forms.MessageBox]::Show($owner, $Text, 'Update Seerr', $Buttons, $Icon)
}

try {
    $installed = (Get-Content (Join-Path $PSScriptRoot 'version.txt') -Raw).Trim()
    $headers = @{}
    if ($env:GITHUB_TOKEN) { $headers.Authorization = "Bearer $env:GITHUB_TOKEN" }
    $release = Invoke-RestMethod "https://api.github.com/repos/$Repository/releases/latest" -Headers $headers -UseBasicParsing
    $newest = $release.tag_name.TrimStart('v')

    if ([version]$newest -le [version]$installed) {
        Show-Message "You have the newest version, $installed." | Out-Null
        return
    }

    $answer = Show-Message "Version $newest is available. You have $installed. Install it now? Seerr stops for a few minutes." 'YesNo' 'Question'
    if ($answer -ne 'Yes') { return }

    $asset = $release.assets | Where-Object { $_.name -like '*.exe' } | Select-Object -First 1
    if (-not $asset) { throw 'The release has no installer.' }

    $file = Join-Path $env:TEMP $asset.name
    Invoke-WebRequest $asset.browser_download_url -OutFile $file -UseBasicParsing

    $hash = 'sha256:' + (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
    if ($asset.digest -and $asset.digest -ne $hash) { throw 'The download is damaged.' }

    # Windows asks for permission here. The installer itself shows its progress.
    $process = Start-Process $file -ArgumentList $(if ($Quiet) { '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' } else { '/SILENT' }) -Verb RunAs -Wait -PassThru
    Remove-Item $file -ErrorAction SilentlyContinue
    if ($process.ExitCode -ne 0) { throw "The installer stopped with code $($process.ExitCode)." }

    & (Join-Path $PSScriptRoot 'wait.ps1')
    if ($LASTEXITCODE -ne 0) { throw "Version $newest is installed, but does not start." }

    Show-Message "Seerr is now version $newest." | Out-Null
} catch {
    Show-Message "The update did not work. $($_.Exception.Message)" 'OK' 'Error' | Out-Null
    exit 1
}
