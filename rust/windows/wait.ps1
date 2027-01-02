# Waits until Seerr answers. The first start takes longest.
$ProgressPreference = 'SilentlyContinue'
for ($i = 0; $i -lt 90; $i++) {
    try {
        Invoke-RestMethod 'http://127.0.0.1:5055/api/v1/settings/public' -UseBasicParsing -TimeoutSec 5 | Out-Null
        exit 0
    } catch { Start-Sleep -Seconds 2 }
}
exit 1
