param(
    [string]$InstallDir = "$env:LOCALAPPDATA\fast-adb",
    [string]$Serial = "",
    [string]$Repo = "pdong15dth/fast-adb",
    [switch]$SkipDownload
)

$ErrorActionPreference = "Stop"

function Write-Step([string]$Message) {
    Write-Host "==> $Message" -ForegroundColor Cyan
}

$exe = $null

if (-not $SkipDownload) {
    Write-Step "Fetching latest release metadata from github.com/$Repo"
    $release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ "User-Agent" = "fast-adb-agent-quickstart" }
    $zipAsset = $release.assets | Where-Object { $_.name -like "fast-adb-*-windows-x64.zip" } | Select-Object -First 1
    $shaAsset = $release.assets | Where-Object { $_.name -like "fast-adb-*-windows-x64.zip.sha256" } | Select-Object -First 1
    if (-not $zipAsset -or -not $shaAsset) {
        throw "No Windows release assets found in $($release.html_url)"
    }

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    $zipPath = Join-Path $InstallDir $zipAsset.name
    $shaPath = Join-Path $InstallDir $shaAsset.name
    Write-Step "Downloading $($zipAsset.name) ($([Math]::Round($zipAsset.size / 1MB, 2)) MB)"
    Invoke-WebRequest -Uri $zipAsset.browser_download_url -OutFile $zipPath -UseBasicParsing
    Invoke-WebRequest -Uri $shaAsset.browser_download_url -OutFile $shaPath -UseBasicParsing

    Write-Step "Verifying SHA256"
    $expected = ((Get-Content $shaPath -Raw).Trim() -split '\s+')[0].ToLowerInvariant()
    $actual = (Get-FileHash -Algorithm SHA256 -Path $zipPath).Hash.ToLowerInvariant()
    if ($actual -ne $expected) {
        throw "SHA256 mismatch! expected=$expected actual=$actual"
    }
    Write-Host "SHA256 OK: $actual"

    Write-Step "Extracting to $InstallDir"
    Expand-Archive -Path $zipPath -DestinationPath $InstallDir -Force
    $exe = Get-ChildItem -Path $InstallDir -Recurse -Filter "fast-adb.exe" | Select-Object -First 1
} else {
    $candidates = @(
        (Join-Path $InstallDir "fast-adb.exe"),
        (Join-Path (Get-Location) "target\release\fast-adb.exe")
    )
    foreach ($c in $candidates) {
        if (Test-Path $c) { $exe = Get-Item $c; break }
    }
    if (-not $exe) {
        $cmd = Get-Command fast-adb -ErrorAction SilentlyContinue
        if ($cmd) { $exe = Get-Item $cmd.Source }
    }
}

if (-not $exe) {
    throw "fast-adb.exe not found. Run without -SkipDownload or build with 'cargo build --release'."
}

$exePath = $exe.FullName
Write-Step "fast-adb version"
& $exePath version

Write-Step "Connected devices"
& $exePath devices -l

if (-not $Serial) {
    $line = (& $exePath devices -l) | Where-Object { $_ -match '\sdevice\b' } | Select-Object -First 1
    if ($line) { $Serial = ($line.Trim() -split '\s+')[0] }
}

if ($Serial) {
    Write-Step "Smoke-testing device $Serial"
    & $exePath -s $Serial info
    $tree = & $exePath -s $Serial ui-tree --format compact
    Write-Host ("ui-tree compact: {0} chars" -f (($tree | Out-String).Length))
    $shot = Join-Path $env:TEMP "fast-adb-quickstart.jpg"
    & $exePath -s $Serial screenshot -o $shot --format jpeg --quality 80 --max-width 1024 | Out-Null
    if (Test-Path $shot) {
        Write-Host ("screenshot: {0} bytes ({1})" -f (Get-Item $shot).Length, $shot)
    }
} else {
    Write-Host "No device currently in 'device' state. Run 'fast-adb devices --discover' after connecting a device/emulator." -ForegroundColor Yellow
}

$mcpConfig = [ordered]@{
    mcpServers = [ordered]@{
        "fast-adb" = [ordered]@{
            command = $exePath
            args = @("mcp")
        }
    }
}
Write-Step "MCP config snippet (add to your MCP client config)"
$mcpConfig | ConvertTo-Json -Depth 5
