param(
    [string]$Serial = "emulator-5554",
    [string]$Base = "http://127.0.0.1:8080",
    [string]$OutFile = "screen.jpg"
)

$ErrorActionPreference = "Stop"
$device = "$Base/v1/devices/$Serial"

$health = Invoke-RestMethod -Uri "$Base/health"
Write-Host "Service: $($health.service) $($health.version) (agent $($health.agent_version))"

$info = Invoke-RestMethod -Uri "$device/info"
Write-Host "Device: $($info.model) Android $($info.android_version) SDK $($info.sdk_int) $($info.screen_width)x$($info.screen_height)"

$ui = Invoke-RestMethod -Uri "$device/ui-tree?format=compact"
Write-Host "UI tree: $($ui.node_count) nodes, $($ui.text.Length) chars"

$targetLine = ($ui.text -split "`n") | Where-Object { $_ -match '"Settings"' } | Select-Object -First 1
if ($targetLine -and $targetLine -match '@\((\d+),(\d+)\)') {
    $x = [int]$Matches[1]
    $y = [int]$Matches[2]
    $body = "{`"x`":$x,`"y`":$y}"
    Invoke-RestMethod -Method Post -Uri "$device/tap" -ContentType "application/json" -Body $body | Out-Null
    Write-Host "Tapped 'Settings' at ($x, $y)"
}

$shellBody = '{"command":"echo hello from fast-adb"}'
$shell = Invoke-RestMethod -Method Post -Uri "$device/shell" -ContentType "application/json" -Body $shellBody
Write-Host "Shell: $($shell.stdout.Trim())"

Invoke-WebRequest -Uri "$device/screenshot?format=jpeg&quality=80&max_width=1024" -OutFile $OutFile -UseBasicParsing
Write-Host "Screenshot saved to $OutFile ($((Get-Item $OutFile).Length) bytes)"
