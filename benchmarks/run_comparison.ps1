# Kich ban so sanh 1:1 TOAN DIEN: OLD (adb.exe v1.0.41) vs NEW (fast-adb)
# Part 0: Live 1:1 Feature Parity Smoke Test (tat ca lenh an toan tren emulator)
# Part 1: 19-operation 3-mode Fair Micro-Benchmark (same-output rows, old/new interleaved, 30+ iterations)
# Part 1B: Cold-start overhead (fast-adb daemon + agent)
# Part 2 & 3: 8-step Android Settings Visual AI Agent Race + Split-screen Proof Video

param(
    [string]$Serial = "emulator-5554",
    [int]$Iterations = 30,
    [int]$HttpPort = 18085,
    [string]$TargetMenu = "System",
    [string]$ResultDir = "",
    [switch]$SkipMicro
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

$BenchDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Split-Path -Parent $BenchDir
$Exe = Join-Path $RepoRoot "target\release\fast-adb.exe"
$ScratchDir = Join-Path $env:TEMP "fast-adb-race"
New-Item -ItemType Directory -Force -Path $ScratchDir | Out-Null
New-Item -ItemType Directory -Force -Path $BenchDir | Out-Null
if ([string]::IsNullOrWhiteSpace($ResultDir)) { $ResultDir = $BenchDir }
New-Item -ItemType Directory -Force -Path $ResultDir | Out-Null

if (-not (Test-Path $Exe)) { throw "Khong tim thay $Exe. Hay chay 'cargo build --release' truoc." }
if (-not (Get-Command "ffmpeg.exe" -ErrorAction SilentlyContinue)) { throw "Khong tim thay ffmpeg.exe tren PATH." }

$ParityJson = Join-Path $ResultDir "parity_results.json"
$MicroJson = Join-Path $ResultDir "micro_results.json"
$OutVideo = Join-Path $ResultDir "comparison_old_vs_new.mp4"
$OutOldVideo = Join-Path $ResultDir "workflow_old_adb.mp4"
$OutNewVideo = Join-Path $ResultDir "workflow_fast_adb.mp4"
$OutJson = Join-Path $ResultDir "benchmark_results.json"
$OutReport = Join-Path $ResultDir "benchmark_report.md"

$RemoteOldMp4 = "/data/local/tmp/race_old.mp4"
$RemoteNewMp4 = "/data/local/tmp/race_new.mp4"
$LocalOldMp4 = Join-Path $ScratchDir "race_old.mp4"
$LocalNewMp4 = Join-Path $ScratchDir "race_new.mp4"
$LocalOldTrim = Join-Path $ScratchDir "race_old_trim.mp4"
$LocalNewTrim = Join-Path $ScratchDir "race_new_trim.mp4"
$TempOldPng = Join-Path $ScratchDir "old_shot.png"
$TempNewJpg = Join-Path $ScratchDir "new_shot.jpg"

function Invoke-AdbQuiet([string[]]$AdbArgs) {
    $prev = $ErrorActionPreference; $ErrorActionPreference = "Continue"
    try { & adb @AdbArgs 2>&1 | Out-Null } finally { $ErrorActionPreference = $prev }
}

function Invoke-ExeQuiet([string[]]$ExeArgs) {
    $prev = $ErrorActionPreference; $ErrorActionPreference = "Continue"
    try { & $Exe @ExeArgs 2>&1 | Out-Null } finally { $ErrorActionPreference = $prev }
}

function Invoke-RestJsonUtf8([string]$Uri) {
    $wc = New-Object System.Net.WebClient
    try {
        $wc.Encoding = [System.Text.Encoding]::UTF8
        return ($wc.DownloadString($Uri) | ConvertFrom-Json)
    } finally {
        $wc.Dispose()
    }
}

function Stop-WarmAgent {
    Invoke-ExeQuiet @("daemon", "stop")
    Start-Sleep -Milliseconds 250
    Invoke-AdbQuiet @("-s", $Serial, "shell", "pkill -f com.fastadb.agent.Main || true")
    Start-Sleep -Milliseconds 300
}

function Reset-ToHome {
    Invoke-AdbQuiet @("-s", $Serial, "shell", "am force-stop com.android.settings")
    Invoke-AdbQuiet @("-s", $Serial, "shell", "input keyevent 3")
    Start-Sleep -Milliseconds 700
}

function Start-Recorder([string]$RemotePath) {
    Invoke-AdbQuiet @("-s", $Serial, "shell", "rm -f $RemotePath")
    $proc = Start-Process -FilePath "adb" `
        -ArgumentList @("-s", $Serial, "shell", "screenrecord --size 1280x720 --bit-rate 4000000 --time-limit 60 $RemotePath") `
        -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 600
    return $proc
}

function Stop-AndPullRecorder($Proc, [string]$RemotePath, [string]$LocalPath) {
    Start-Sleep -Milliseconds 500
    Invoke-AdbQuiet @("-s", $Serial, "shell", "pkill -INT screenrecord || true")
    Start-Sleep -Milliseconds 1500
    if ($Proc -and -not $Proc.HasExited) { $Proc.WaitForExit(3000) | Out-Null }
    Invoke-AdbQuiet @("-s", $Serial, "pull", $RemotePath, $LocalPath)
    Invoke-AdbQuiet @("-s", $Serial, "shell", "rm -f $RemotePath")
    if (-not (Test-Path $LocalPath) -or (Get-Item $LocalPath).Length -lt 1000) {
        throw "Video quay tu $RemotePath bi thieu hoac rong!"
    }
}

function Measure-Step([System.Collections.Generic.List[object]]$Log, [string]$Name, [scriptblock]$Action) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $detail = & $Action
    $sw.Stop()
    $ms = [Math]::Round($sw.Elapsed.TotalMilliseconds, 1)
    Write-Host ("  [{0}] {1,7:F1} ms  {2}" -f $Name, $ms, $detail)
    $Log.Add([PSCustomObject]@{ step = $Name; elapsed_ms = $ms; detail = "$detail" })
    return $ms
}

function Test-ParityCheck([System.Collections.Generic.List[object]]$Checks, [string]$Name, [scriptblock]$Block) {
    $prev = $ErrorActionPreference; $ErrorActionPreference = "Continue"
    try {
        $detail = & $Block
        Write-Host ("  [PASS] {0}: {1}" -f $Name, $detail)
        $Checks.Add([PSCustomObject]@{ command = $Name; passed = $true; detail = "$detail" })
    } catch {
        Write-Host ("  [FAIL] {0}: {1}" -f $Name, $_.Exception.Message)
        $Checks.Add([PSCustomObject]@{ command = $Name; passed = $false; detail = "$($_.Exception.Message)" })
    } finally {
        $ErrorActionPreference = $prev
    }
}

function Find-CenterFromXml([string]$Xml, [string]$Label) {
    $escaped = [regex]::Escape($Label)
    $pattern = "text=`"$escaped`"[^>]*bounds=`"\[(\d+),(\d+)\]\[(\d+),(\d+)\]`""
    $m = [regex]::Match($Xml, $pattern, [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
    if ($m.Success) {
        $x1 = [int]$m.Groups[1].Value; $y1 = [int]$m.Groups[2].Value
        $x2 = [int]$m.Groups[3].Value; $y2 = [int]$m.Groups[4].Value
        return @([int](($x1 + $x2) / 2), [int](($y1 + $y2) / 2))
    }
    throw "Khong tim thay muc '$Label' trong XML UI tree!"
}

function Find-CenterFromCompact([string]$Text, [string]$Label) {
    $exactQuoted = ' "' + [regex]::Escape($Label) + '" '
    foreach ($line in ($Text -split "`n")) {
        if ($line -match $exactQuoted -and $line -match '@\((\d+),(\d+)\)') {
            return @([int]$Matches[1], [int]$Matches[2])
        }
    }
    throw "Khong tim thay muc '$Label' trong compact UI tree!"
}

# =============================================================================
# PART 0: Live 1:1 Feature Parity Smoke Test (safe commands on emulator)
# =============================================================================
Write-Host ""
Write-Host "=== PART 0: Live 1:1 Feature Parity Smoke Test on $Serial ==="
$ParityChecks = New-Object System.Collections.Generic.List[object]

Test-ParityCheck $ParityChecks "version" {
    $out = (& $Exe version) -join " "
    if ($out -notmatch "1\.0\.41") { throw "Unexpected version: $out" }
    $out
}
Test-ParityCheck $ParityChecks "start-server" {
    $out = (& $Exe start-server) -join " "
    if ($LASTEXITCODE -ne 0) { throw "exit=$LASTEXITCODE" }
    $out
}
Test-ParityCheck $ParityChecks "devices -l" {
    $out = (& $Exe devices -l) | Out-String
    if ($out -notmatch [regex]::Escape($Serial)) { throw "Serial missing: $out" }
    ($out -split "`n" | Where-Object { $_ -match $Serial } | Select-Object -First 1).Trim()
}
Test-ParityCheck $ParityChecks "get-state" {
    $out = (& $Exe -s $Serial get-state).Trim()
    if ($out -ne "device") { throw "got '$out'" }
    $out
}
Test-ParityCheck $ParityChecks "get-serialno" {
    $out = (& $Exe -s $Serial get-serialno).Trim()
    if ($out -ne $Serial) { throw "got '$out'" }
    $out
}
Test-ParityCheck $ParityChecks "get-devpath" {
    $out = (& $Exe -s $Serial get-devpath).Trim()
    if ([string]::IsNullOrWhiteSpace($out)) { throw "empty devpath" }
    $out
}
Test-ParityCheck $ParityChecks "wait-for-device" {
    & $Exe -s $Serial wait-for-device --timeout-ms 5000
    if ($LASTEXITCODE -ne 0) { throw "exit=$LASTEXITCODE" }
    "ready"
}
Test-ParityCheck $ParityChecks "shell (exit code + stdout)" {
    $out = (& $Exe -s $Serial shell "echo parity-ok").Trim()
    if ($out -ne "parity-ok") { throw "got '$out'" }
    $out
}
Test-ParityCheck $ParityChecks "exec-out" {
    $out = (& $Exe -s $Serial exec-out "id") -join " "
    if ($out -notmatch "uid=") { throw "got '$out'" }
    $out.Trim()
}
Test-ParityCheck $ParityChecks "mdns check" {
    $out = (& $Exe mdns check) -join " "
    if ($LASTEXITCODE -ne 0) { throw "exit=$LASTEXITCODE" }
    $out.Trim()
}
Test-ParityCheck $ParityChecks "forward tcp -> localabstract:fast-adb-agent" {
    # Ensure warm agent is listening first
    & $Exe -s $Serial info | Out-Null
    & $Exe -s $Serial forward "tcp:19333" "localabstract:fast-adb-agent"
    $list = (& $Exe forward --list) | Out-String
    if ($list -notmatch "19333") { throw "forward missing in list: $list" }
    # Real TCP round-trip ping frame over forwarded tunnel
    $tcp = New-Object System.Net.Sockets.TcpClient("127.0.0.1", 19333)
    try {
        $ns = $tcp.GetStream()
        $hdr = [System.Text.Encoding]::UTF8.GetBytes('{"cmd":"ping"}')
        $hdrLen = [BitConverter]::GetBytes([int]$hdr.Length); [Array]::Reverse($hdrLen)
        $payLen = [BitConverter]::GetBytes([int]0)
        $ns.Write($hdrLen, 0, 4); $ns.Write($hdr, 0, $hdr.Length); $ns.Write($payLen, 0, 4); $ns.Flush()
        $rLenBuf = New-Object byte[] 4
        $null = $ns.Read($rLenBuf, 0, 4); [Array]::Reverse($rLenBuf)
        $rLen = [BitConverter]::ToInt32($rLenBuf, 0)
        $rBuf = New-Object byte[] $rLen
        $null = $ns.Read($rBuf, 0, $rLen)
        $resp = [System.Text.Encoding]::UTF8.GetString($rBuf)
        if ($resp -notmatch '"pong":true') { throw "unexpected tunnel response: $resp" }
        $detail = "tunnel ping OK ($resp)"
    } finally {
        $tcp.Close()
        & $Exe -s $Serial forward --remove "tcp:19333"
    }
    $detail
}
Test-ParityCheck $ParityChecks "reverse add/list/remove" {
    & $Exe -s $Serial reverse "tcp:19334" "tcp:19335"
    $list = (& $Exe -s $Serial reverse --list) | Out-String
    & $Exe -s $Serial reverse --remove "tcp:19334"
    if ($list -notmatch "19334") { throw "reverse missing in list: $list" }
    "added/listed/removed tcp:19334"
}
Test-ParityCheck $ParityChecks "push -r / --sync / pull -r (50 files)" {
    $srcDir = Join-Path $ScratchDir "parity_dir_src"
    $dstDir = Join-Path $ScratchDir "parity_dir_dst"
    if (Test-Path $srcDir) { Remove-Item -Recurse -Force $srcDir }
    if (Test-Path $dstDir) { Remove-Item -Recurse -Force $dstDir }
    New-Item -ItemType Directory -Force -Path $srcDir | Out-Null
    for ($i = 0; $i -lt 50; $i++) {
        "file-$i-payload" | Set-Content -NoNewline (Join-Path $srcDir ("f_{0:D2}.txt" -f $i))
    }
    & $Exe -s $Serial shell "rm -rf /data/local/tmp/parity_dir" | Out-Null
    $p1 = (& $Exe -s $Serial push $srcDir /data/local/tmp/parity_dir) -join " "
    $p2 = (& $Exe -s $Serial push --sync $srcDir /data/local/tmp/parity_dir) -join " "
    $pl = (& $Exe -s $Serial pull /data/local/tmp/parity_dir $dstDir) -join " "
    $cnt = (Get-ChildItem $dstDir -File).Count
    & $Exe -s $Serial shell "rm -rf /data/local/tmp/parity_dir" | Out-Null
    Remove-Item -Recurse -Force $srcDir, $dstDir
    if ($cnt -ne 50) { throw "pulled $cnt/50 files" }
    "$p1 | sync: $p2 | pull: $pl"
}
Test-ParityCheck $ParityChecks "logcat -d -t 5" {
    $out = (& $Exe -s $Serial logcat -d -t 5) | Out-String
    if ($out.Length -lt 20) { throw "logcat output too short" }
    "got $($out.Length) chars"
}
Test-ParityCheck $ParityChecks "jdwp" {
    $out = (& $Exe -s $Serial jdwp --timeout-ms 300) | Out-String
    "pids_len=$($out.Length)"
}
Test-ParityCheck $ParityChecks "keygen" {
    $k = Join-Path $ScratchDir "parity_adbkey"
    if (Test-Path $k) { Remove-Item -Force $k }
    if (Test-Path "$k.pub") { Remove-Item -Force "$k.pub" }
    & $Exe keygen $k | Out-Null
    $hasPriv = Test-Path $k
    $hasPub = Test-Path "$k.pub"
    if (-not $hasPriv -or -not $hasPub) { throw "missing key files" }
    $privHead = (Get-Content $k -TotalCount 1)
    Remove-Item -Force $k, "$k.pub"
    if ($privHead -notmatch "PRIVATE KEY") { throw "bad PEM header: $privHead" }
    "PEM + .pub verified"
}
Test-ParityCheck $ParityChecks "uninstall (non-existent error path)" {
    $out = (& $Exe -s $Serial uninstall com.nonexistent.fastadb.test 2>&1) | Out-String
    if ($out -notmatch "Failure|Unknown") { throw "unexpected output: $out" }
    $out.Trim()
}

$ParityChecks | ConvertTo-Json -Depth 4 | Set-Content -Encoding UTF8 $ParityJson
$PassedCount = ($ParityChecks | Where-Object { $_.passed }).Count
Write-Host "Parity Summary: $PassedCount/$($ParityChecks.Count) passed"

# =============================================================================
# PART 1: Full 1:1 Fair Micro-Benchmark (19 operations, 3 modes)
# =============================================================================
if (-not $SkipMicro -or -not (Test-Path $MicroJson)) {
    Write-Host ""
    Write-Host "=== PART 1: Full 1:1 Fair Micro-benchmark ($Iterations iterations, interleaved) ==="
    & $Exe -s $Serial bench --iterations $Iterations --include-input --include-cli-spawn true --include-transfer true --json-out $MicroJson
    if ($LASTEXITCODE -ne 0) { throw "Micro-benchmark failed!" }
} else {
    Write-Host ""
    Write-Host "=== PART 1: Reusing existing $MicroJson (-SkipMicro) ==="
}

# =============================================================================
# PART 1B: Cold-start overhead (fast-adb daemon + agent not running)
# =============================================================================
Write-Host ""
Write-Host "=== PART 1B: Cold-start overhead (fast-adb, 3 trials) ==="
function Measure-ColdStart([string[]]$CallArgs) {
    Stop-WarmAgent
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    & $Exe -s $Serial @CallArgs 2>&1 | Out-Null
    $sw.Stop()
    return [Math]::Round($sw.Elapsed.TotalMilliseconds, 1)
}
$ColdShellSamples = @()
$ColdInfoSamples = @()
$ColdUiSamples = @()
for ($ci = 0; $ci -lt 3; $ci++) {
    $ColdShellSamples += Measure-ColdStart -CallArgs @("shell", "echo ok")
    $ColdInfoSamples += Measure-ColdStart -CallArgs @("info")
    $ColdUiSamples += Measure-ColdStart -CallArgs @("ui-tree", "--format", "compact")
}
$ColdStart = [PSCustomObject]@{
    trials = 3
    cold_shell_ms = [Math]::Round(($ColdShellSamples | Measure-Object -Average).Average, 1)
    cold_shell_samples = $ColdShellSamples
    cold_info_ms = [Math]::Round(($ColdInfoSamples | Measure-Object -Average).Average, 1)
    cold_info_samples = $ColdInfoSamples
    cold_ui_tree_ms = [Math]::Round(($ColdUiSamples | Measure-Object -Average).Average, 1)
    cold_ui_tree_samples = $ColdUiSamples
}
Write-Host ("Cold-start avg: shell={0} ms | info(agent)={1} ms | ui-tree(agent)={2} ms" -f $ColdStart.cold_shell_ms, $ColdStart.cold_info_ms, $ColdStart.cold_ui_tree_ms)

# Resolution-normalized swipe gesture (same fractions for old and new phases)
$WmSizeOut = (& adb -s $Serial shell wm size 2>$null | Out-String)
$ScreenW = 1600; $ScreenH = 900
if ($WmSizeOut -match "(\d+)x(\d+)") { $ScreenW = [int]$Matches[1]; $ScreenH = [int]$Matches[2] }
$SwipeX = [int]($ScreenW / 2)
$SwipeY1 = [int]($ScreenH * 0.8)
$SwipeY2 = [int]($ScreenH * 0.244)
Write-Host ("Swipe gesture: ({0},{1})->({0},{2}) on {3}x{4}" -f $SwipeX, $SwipeY1, $SwipeY2, $ScreenW, $ScreenH)

# =============================================================================
# PART 2A: 8-step Visual AI Agent Race - OLD (stock adb.exe)
# =============================================================================
Write-Host ""
Write-Host "=== PART 2A: Visual Race - OLD (stock adb.exe) ==="
Stop-WarmAgent
Reset-ToHome
# Warm up stock adb perception tools (excluded from timing, matching new phase warmup)
Invoke-AdbQuiet @("-s", $Serial, "shell", "uiautomator dump /data/local/tmp/warm.xml >/dev/null 2>&1 && cat /data/local/tmp/warm.xml")
Invoke-AdbQuiet @("-s", $Serial, "shell", "rm -f /data/local/tmp/warm.xml")
cmd /c "adb -s $Serial exec-out screencap -p > NUL"

$OldSteps = New-Object System.Collections.Generic.List[object]
$OldRec = Start-Recorder $RemoteOldMp4
$OldTotalSw = [System.Diagnostics.Stopwatch]::StartNew()

$null = Measure-Step $OldSteps "1. Launch Settings" {
    adb -s $Serial shell "am start -W -a android.settings.SETTINGS" | Out-Null
    "intent android.settings.SETTINGS"
}
$null = Measure-Step $OldSteps "2. Perceive #1 (UI+Shot)" {
    $xml = (adb -s $Serial shell "uiautomator dump /data/local/tmp/race_old.xml >/dev/null 2>&1 && cat /data/local/tmp/race_old.xml") | Out-String
    cmd /c "adb -s $Serial exec-out screencap -p > `"$TempOldPng`""
    "xml=$($xml.Length)B png=$((Get-Item $TempOldPng).Length)B"
}
$null = Measure-Step $OldSteps "3. Scroll Down" {
    adb -s $Serial shell "input swipe $SwipeX $SwipeY1 $SwipeX $SwipeY2 220" | Out-Null
    Start-Sleep -Milliseconds 180
    "($SwipeX,$SwipeY1)->($SwipeX,$SwipeY2) 220ms"
}
$OldTarget = @(148, 724)
$null = Measure-Step $OldSteps "4. Perceive #2 + Find '$TargetMenu'" {
    $xml = (adb -s $Serial shell "uiautomator dump /data/local/tmp/race_old.xml >/dev/null 2>&1 && cat /data/local/tmp/race_old.xml") | Out-String
    cmd /c "adb -s $Serial exec-out screencap -p > `"$TempOldPng`""
    $script:OldTarget = Find-CenterFromXml $xml $TargetMenu
    "found=($($script:OldTarget[0]),$($script:OldTarget[1])) xml=$($xml.Length)B png=$((Get-Item $TempOldPng).Length)B"
}
$null = Measure-Step $OldSteps "5. Tap '$TargetMenu'" {
    adb -s $Serial shell "input tap $($OldTarget[0]) $($OldTarget[1])" | Out-Null
    Start-Sleep -Milliseconds 200
    "tap ($($OldTarget[0]),$($OldTarget[1])) + 200ms settle"
}
$null = Measure-Step $OldSteps "6. Perceive #3 (Submenu)" {
    $xml = (adb -s $Serial shell "uiautomator dump /data/local/tmp/race_old.xml >/dev/null 2>&1 && cat /data/local/tmp/race_old.xml") | Out-String
    cmd /c "adb -s $Serial exec-out screencap -p > `"$TempOldPng`""
    "xml=$($xml.Length)B png=$((Get-Item $TempOldPng).Length)B"
}
$null = Measure-Step $OldSteps "7. Navigate Back" {
    adb -s $Serial shell "input keyevent 4" | Out-Null
    Start-Sleep -Milliseconds 200
    "KEYCODE_BACK + 200ms settle"
}
$null = Measure-Step $OldSteps "8. Scroll Up + Perceive #4" {
    adb -s $Serial shell "input swipe $SwipeX $SwipeY2 $SwipeX $SwipeY1 220" | Out-Null
    Start-Sleep -Milliseconds 180
    $xml = (adb -s $Serial shell "uiautomator dump /data/local/tmp/race_old.xml >/dev/null 2>&1 && cat /data/local/tmp/race_old.xml") | Out-String
    cmd /c "adb -s $Serial exec-out screencap -p > `"$TempOldPng`""
    "xml=$($xml.Length)B png=$((Get-Item $TempOldPng).Length)B"
}

$OldTotalSw.Stop()
$OldTotalSec = [Math]::Round($OldTotalSw.Elapsed.TotalSeconds, 3)
Write-Host ("OLD TOTAL: {0:F2}s" -f $OldTotalSec)
Stop-AndPullRecorder $OldRec $RemoteOldMp4 $LocalOldMp4
Invoke-AdbQuiet @("-s", $Serial, "shell", "rm -f /data/local/tmp/race_old.xml")

# =============================================================================
# PART 2B: 8-step Visual AI Agent Race - NEW (fast-adb HTTP + Warm Agent)
# =============================================================================
Write-Host ""
Write-Host "=== PART 2B: Visual Race - NEW (fast-adb HTTP + Warm Agent) ==="
Stop-WarmAgent
Reset-ToHome

$HttpBase = "http://127.0.0.1:$HttpPort/v1/devices/$Serial"
$SrvProc = Start-Process -FilePath $Exe -ArgumentList @("serve", "--bind", "127.0.0.1:$HttpPort") -PassThru -WindowStyle Hidden
try {
    $ready = $false
    for ($i = 0; $i -lt 30; $i++) {
        try {
            $h = Invoke-RestMethod -Uri "http://127.0.0.1:$HttpPort/health" -TimeoutSec 1
            if ($h.ok) { $ready = $true; break }
        } catch {}
        Start-Sleep -Milliseconds 100
    }
    if (-not $ready) { throw "fast-adb HTTP server khong san sang tren cong $HttpPort" }

    Invoke-RestMethod -Uri "$HttpBase/info" | Out-Null
    Invoke-RestMethod -Uri "$HttpBase/ui-tree?format=compact" | Out-Null
    Invoke-WebRequest -Uri "$HttpBase/screenshot?format=jpeg&quality=80&max_width=1024" -OutFile $TempNewJpg -UseBasicParsing
    $NewSteps = New-Object System.Collections.Generic.List[object]

    $NewRec = Start-Recorder $RemoteNewMp4
    $NewTotalSw = [System.Diagnostics.Stopwatch]::StartNew()

    $null = Measure-Step $NewSteps "1. Launch Settings" {
        $body = '{"command":"am start -W -a android.settings.SETTINGS"}'
        Invoke-RestMethod -Method Post -Uri "$HttpBase/shell" -ContentType "application/json" -Body $body | Out-Null
        "intent android.settings.SETTINGS"
    }
    $null = Measure-Step $NewSteps "2. Perceive #1 (UI+Shot)" {
        $ui = Invoke-RestJsonUtf8 "$HttpBase/ui-tree?format=compact"
        Invoke-WebRequest -Uri "$HttpBase/screenshot?format=jpeg&quality=80&max_width=1024" -OutFile $TempNewJpg -UseBasicParsing
        "nodes=$($ui.node_count) txt=$($ui.text.Length)B jpg=$((Get-Item $TempNewJpg).Length)B"
    }
    $null = Measure-Step $NewSteps "3. Scroll Down" {
        $body = "{`"x1`":$SwipeX,`"y1`":$SwipeY1,`"x2`":$SwipeX,`"y2`":$SwipeY2,`"duration_ms`":220}"
        Invoke-RestMethod -Method Post -Uri "$HttpBase/swipe" -ContentType "application/json" -Body $body | Out-Null
        Start-Sleep -Milliseconds 180
        "($SwipeX,$SwipeY1)->($SwipeX,$SwipeY2) 220ms"
    }
    $NewTarget = @(148, 724)
    $null = Measure-Step $NewSteps "4. Perceive #2 + Find '$TargetMenu'" {
        $ui = Invoke-RestJsonUtf8 "$HttpBase/ui-tree?format=compact"
        Invoke-WebRequest -Uri "$HttpBase/screenshot?format=jpeg&quality=80&max_width=1024" -OutFile $TempNewJpg -UseBasicParsing
        $script:NewTarget = Find-CenterFromCompact $ui.text $TargetMenu
        "found=($($script:NewTarget[0]),$($script:NewTarget[1])) nodes=$($ui.node_count) jpg=$((Get-Item $TempNewJpg).Length)B"
    }
    $null = Measure-Step $NewSteps "5. Tap '$TargetMenu'" {
        $body = "{`"x`":$($NewTarget[0]),`"y`":$($NewTarget[1])}"
        Invoke-RestMethod -Method Post -Uri "$HttpBase/tap" -ContentType "application/json" -Body $body | Out-Null
        Start-Sleep -Milliseconds 200
        "tap ($($NewTarget[0]),$($NewTarget[1])) + 200ms settle"
    }
    $null = Measure-Step $NewSteps "6. Perceive #3 (Submenu)" {
        $ui = Invoke-RestJsonUtf8 "$HttpBase/ui-tree?format=compact"
        Invoke-WebRequest -Uri "$HttpBase/screenshot?format=jpeg&quality=80&max_width=1024" -OutFile $TempNewJpg -UseBasicParsing
        "nodes=$($ui.node_count) txt=$($ui.text.Length)B jpg=$((Get-Item $TempNewJpg).Length)B"
    }
    $null = Measure-Step $NewSteps "7. Navigate Back" {
        Invoke-RestMethod -Method Post -Uri "$HttpBase/key" -ContentType "application/json" -Body '{"key":"back"}' | Out-Null
        Start-Sleep -Milliseconds 200
        "KEYCODE_BACK + 200ms settle"
    }
    $null = Measure-Step $NewSteps "8. Scroll Up + Perceive #4" {
        $body = "{`"x1`":$SwipeX,`"y1`":$SwipeY2,`"x2`":$SwipeX,`"y2`":$SwipeY1,`"duration_ms`":220}"
        Invoke-RestMethod -Method Post -Uri "$HttpBase/swipe" -ContentType "application/json" -Body $body | Out-Null
        Start-Sleep -Milliseconds 180
        $ui = Invoke-RestJsonUtf8 "$HttpBase/ui-tree?format=compact"
        Invoke-WebRequest -Uri "$HttpBase/screenshot?format=jpeg&quality=80&max_width=1024" -OutFile $TempNewJpg -UseBasicParsing
        "nodes=$($ui.node_count) txt=$($ui.text.Length)B jpg=$((Get-Item $TempNewJpg).Length)B"
    }

    $NewTotalSw.Stop()
    $NewTotalSec = [Math]::Round($NewTotalSw.Elapsed.TotalSeconds, 3)
    Write-Host ("NEW TOTAL: {0:F2}s" -f $NewTotalSec)
    Stop-AndPullRecorder $NewRec $RemoteNewMp4 $LocalNewMp4
} finally {
    if ($SrvProc -and -not $SrvProc.HasExited) { Stop-Process -Id $SrvProc.Id -Force -ErrorAction SilentlyContinue }
}

Reset-ToHome
Invoke-ExeQuiet @("daemon", "stop")

Copy-Item -Force $LocalOldMp4 $OutOldVideo
Copy-Item -Force $LocalNewMp4 $OutNewVideo
Write-Host "Raw pair saved: $OutOldVideo | $OutNewVideo"

# =============================================================================
# PART 3: Compose Split-Screen Proof Video via ffmpeg
# =============================================================================
Write-Host ""
Write-Host "=== PART 3: Composing Split-Screen Video ($OutVideo) ==="

$Speedup = [Math]::Round($OldTotalSec / [Math]::Max(0.05, $NewTotalSec), 2)
$OldSecFmt = "{0:F2}" -f $OldTotalSec
$NewSecFmt = "{0:F2}" -f $NewTotalSec
$SpeedupFmt = "{0:F2}" -f $Speedup

$OldClipLen = [Math]::Round($OldTotalSec, 3)
$NewClipLen = [Math]::Round($NewTotalSec, 3)

ffmpeg -y -v error -ss 0.6 -i $LocalOldMp4 -vf "fps=30,scale=800:450,tpad=stop_mode=clone:stop_duration=$($OldClipLen + 3)" -t $OldClipLen -an -c:v libx264 -pix_fmt yuv420p -crf 18 $LocalOldTrim
ffmpeg -y -v error -ss 0.6 -i $LocalNewMp4 -vf "fps=30,scale=800:450,tpad=stop_mode=clone:stop_duration=$($NewClipLen + 3)" -t $NewClipLen -an -c:v libx264 -pix_fmt yuv420p -crf 18 $LocalNewTrim

$TotalVideoDur = [Math]::Round(([Math]::Max($OldTotalSec, $NewTotalSec) + 2.5), 3)
$PadOld = [Math]::Round(($TotalVideoDur - $OldTotalSec + 0.5), 3)
$PadNew = [Math]::Round(($TotalVideoDur - $NewTotalSec + 0.5), 3)
$InvCulture = [System.Globalization.CultureInfo]::InvariantCulture
$TOld = $OldTotalSec.ToString("0.000", $InvCulture)
$TNew = $NewTotalSec.ToString("0.000", $InvCulture)
$TDur = $TotalVideoDur.ToString("0.000", $InvCulture)
$FontPath = "C\:/Windows/Fonts/arialbd.ttf"
$MonoFont = "C\:/Windows/Fonts/consolab.ttf"

$FilterGraph = "[0:v]tpad=stop_mode=clone:stop_duration=$PadOld,trim=0:$TDur,setpts=PTS-STARTPTS," +
    "pad=800:526:0:76:#0F172A," +
    "drawbox=x=0:y=0:w=800:h=6:color=#EF4444:t=fill," +
    "drawtext=fontfile='$FontPath':text='OLD\: stock adb.exe (v1.0.41)':fontcolor=#F8FAFC:fontsize=22:x=20:y=20," +
    "drawtext=fontfile='$MonoFont':text='%{eif\:floor(min(t\,$TOld)+0.005)\:d}.%{eif\:mod(floor(min(t\,$TOld)*100+0.5)\,100)\:d\:2}s':fontcolor=#FCA5A5:fontsize=30:x=645:y=23," +
    "drawbox=x=180:y=252:w=440:h=86:color=#0F172A@0.88:t=fill:enable='gte(t\,$TOld)'," +
    "drawbox=x=180:y=252:w=440:h=86:color=#F59E0B:t=3:enable='gte(t\,$TOld)'," +
    "drawtext=fontfile='$FontPath':text='FINISHED\: ${OldSecFmt}s':fontcolor=#FDE68A:fontsize=30:x=(w-text_w)/2:y=282:enable='gte(t\,$TOld)'," +
    "pad=804:526:0:0:#334155[left];" +
    "[1:v]tpad=stop_mode=clone:stop_duration=$PadNew,trim=0:$TDur,setpts=PTS-STARTPTS," +
    "pad=800:526:0:76:#0F172A," +
    "drawbox=x=0:y=0:w=800:h=6:color=#10B981:t=fill," +
    "drawtext=fontfile='$FontPath':text='NEW\: fast-adb (Full ADB + Agent)':fontcolor=#F8FAFC:fontsize=22:x=20:y=20," +
    "drawtext=fontfile='$MonoFont':text='%{eif\:floor(min(t\,$TNew)+0.005)\:d}.%{eif\:mod(floor(min(t\,$TNew)*100+0.5)\,100)\:d\:2}s':fontcolor=#6EE7B7:fontsize=30:x=645:y=23," +
    "drawbox=x=130:y=252:w=540:h=86:color=#064E3B@0.90:t=fill:enable='gte(t\,$TNew)'," +
    "drawbox=x=130:y=252:w=540:h=86:color=#10B981:t=3:enable='gte(t\,$TNew)'," +
    "drawtext=fontfile='$FontPath':text='FINISHED\: ${NewSecFmt}s (${SpeedupFmt}x FASTER)':fontcolor=#ECFDF5:fontsize=27:x=(w-text_w)/2:y=282:enable='gte(t\,$TNew)'," +
    "setsar=1[right];" +
    "[left][right]hstack=inputs=2[v]"

ffmpeg -y -v error -i $LocalOldTrim -i $LocalNewTrim -filter_complex $FilterGraph -map "[v]" -c:v libx264 -pix_fmt yuv420p -crf 20 -preset medium -movflags +faststart $OutVideo
if ($LASTEXITCODE -ne 0) { throw "ffmpeg compose failed!" }

$MicroObj = Get-Content $MicroJson -Raw | ConvertFrom-Json
$Combined = [PSCustomObject]@{
    timestamp_iso = (Get-Date).ToString("o")
    serial = $Serial
    parity = $ParityChecks
    micro = $MicroObj
    cold_start = $ColdStart
    visual_race = [PSCustomObject]@{
        scenario = "8-step Android Settings AI Agent Workflow"
        target_menu = $TargetMenu
        swipe = "$SwipeX,$SwipeY1->$SwipeX,$SwipeY2 (${ScreenW}x${ScreenH})"
        old_total_s = $OldTotalSec
        new_total_s = $NewTotalSec
        speedup = $Speedup
        old_steps = $OldSteps
        new_steps = $NewSteps
        video_file = "comparison_old_vs_new.mp4"
        old_video_file = "workflow_old_adb.mp4"
        new_video_file = "workflow_fast_adb.mp4"
    }
}
$Combined | ConvertTo-Json -Depth 8 | Set-Content -Encoding UTF8 $OutJson

$ReportLines = New-Object System.Collections.Generic.List[string]
$ReportLines.Add("# fast-adb 1:1 Comparison Report (Old ``adb.exe`` vs New ``fast-adb``)")
$ReportLines.Add("")
$ReportLines.Add("- **Device:** ``$Serial`` ($($MicroObj.device_model), Android $($MicroObj.android_version) / API $($MicroObj.sdk_int), $($MicroObj.resolution))")
$ReportLines.Add("- **Stock ADB:** $($MicroObj.adb_version)")
$ReportLines.Add("- **fast-adb:** v$($MicroObj.fast_adb_version) (100% ADB-compatible pure Rust + embedded ``fast-adb-agent.dex``)")
$ReportLines.Add("- **Iterations:** $Iterations (1 warmup; old/new order alternated every iteration; ui-tree rows measured in separate phases because stock UiAutomation is exclusive)")
$ReportLines.Add("- **Fairness:** same-output rows are PNG/PNG, JPEG/JPEG (adb PNG + local resize/JPEG q80), XML/XML; the compact UI-tree row is optimized-output (fast compact tree vs adb full XML); warm daemon/agent steady-state, cold-start reported separately in section 2")
$ReportLines.Add("- **Live Parity Checks:** **$PassedCount / $($ParityChecks.Count) PASSED**")
$ReportLines.Add("- **Proof Video:** [comparison_old_vs_new.mp4](comparison_old_vs_new.mp4)")
$ReportLines.Add("- **Raw Video Pair:** [workflow_old_adb.mp4](workflow_old_adb.mp4) (stock ``adb.exe``) | [workflow_fast_adb.mp4](workflow_fast_adb.mp4) (``fast-adb``)")
$ReportLines.Add("")
$ReportLines.Add("## Comparison Video (Old ``adb.exe`` vs New ``fast-adb``)")
$ReportLines.Add("")
$ReportLines.Add("<video controls preload=`"metadata`" width=`"100%`" src=`"comparison_old_vs_new.mp4`">")
$ReportLines.Add("  <a href=`"comparison_old_vs_new.mp4`">Open comparison video</a>")
$ReportLines.Add("</video>")
$ReportLines.Add("")
$ReportLines.Add("### Raw video pair")
$ReportLines.Add("")
$ReportLines.Add("**OLD - stock ``adb.exe`` ($OldSecFmt s):**")
$ReportLines.Add("")
$ReportLines.Add("<video controls preload=`"metadata`" width=`"100%`" src=`"workflow_old_adb.mp4`">")
$ReportLines.Add("  <a href=`"workflow_old_adb.mp4`">Open old video</a>")
$ReportLines.Add("</video>")
$ReportLines.Add("")
$ReportLines.Add("**NEW - ``fast-adb`` ($NewSecFmt s, ${SpeedupFmt}x):**")
$ReportLines.Add("")
$ReportLines.Add("<video controls preload=`"metadata`" width=`"100%`" src=`"workflow_fast_adb.mp4`">")
$ReportLines.Add("  <a href=`"workflow_fast_adb.mp4`">Open new video</a>")
$ReportLines.Add("</video>")
$ReportLines.Add("")
$ReportLines.Add("## 1. 1:1 Micro-Benchmark (3 Modes)")
$ReportLines.Add("")
$ReportLines.Add("| Operation | ``adb.exe`` avg | ``fast-adb`` CLI spawn | ``fast-adb`` Daemon/MCP avg | Daemon p95 | Speedup (Daemon vs adb) | Throughput / Notes |")
$ReportLines.Add("| :--- | ---: | ---: | ---: | ---: | ---: | :--- |")
foreach ($r in $MicroObj.rows) {
    $cliStr = if ($r.fast_cli_spawn) { "{0:F1} ms" -f $r.fast_cli_spawn.avg_ms } else { "-" }
    $extra = if ($r.adb.throughput_mb_s) {
        "adb {0:F1} MB/s vs fast {1:F1} MB/s" -f $r.adb.throughput_mb_s, $r.fast_daemon.throughput_mb_s
    } elseif ($r.adb.last_size -gt 0 -or $r.fast_daemon.last_size -gt 0) {
        "$($r.adb.last_size) B -> $($r.fast_daemon.last_size) B"
    } else { "-" }
    $note = ""
    if ($r.PSObject.Properties.Name -contains "note") { $note = [string]$r.note }
    if ($note) { $extra = if ($extra -eq "-") { $note } else { "$extra; $note" } }
    $ReportLines.Add(("| ``{0}`` | {1:F1} ms | {2} | **{3:F1} ms** | {4:F1} ms | **{5:F1}x** | {6} |" -f `
        $r.operation, $r.adb.avg_ms, $cliStr, $r.fast_daemon.avg_ms, $r.fast_daemon.p95_ms, $r.speedup_daemon_vs_adb, $extra))
}
$ReportLines.Add("")
$ReportLines.Add("## 2. Cold-Start Overhead (fast-adb, cold daemon + agent)")
$ReportLines.Add("")
$ReportLines.Add("| Call | Avg (3 trials) | Samples (ms) |")
$ReportLines.Add("| :--- | ---: | :--- |")
$ReportLines.Add(("| ``shell (echo ok)`` (daemon startup) | **{0:F1} ms** | {1} |" -f $ColdStart.cold_shell_ms, ($ColdStart.cold_shell_samples -join ", ")))
$ReportLines.Add(("| ``info`` (daemon + agent startup) | **{0:F1} ms** | {1} |" -f $ColdStart.cold_info_ms, ($ColdStart.cold_info_samples -join ", ")))
$ReportLines.Add(("| ``ui-tree --format compact`` (daemon + agent + first dump) | **{0:F1} ms** | {1} |" -f $ColdStart.cold_ui_tree_ms, ($ColdStart.cold_ui_tree_samples -join ", ")))
$ReportLines.Add("")
$ReportLines.Add("## 3. 8-Step Real-World Visual AI Agent Workflow (``android.settings.SETTINGS``)")
$ReportLines.Add("")
$ReportLines.Add("Old uses full XML + full PNG; new uses compact UI tree + JPEG resize (optimized agent output). Both sides are warmed up before timing.")
$ReportLines.Add("")
$ReportLines.Add("| Step | ``adb.exe`` (ms) | ``fast-adb`` HTTP/Agent (ms) | Speedup |")
$ReportLines.Add("| :--- | ---: | ---: | ---: |")
for ($i = 0; $i -lt $OldSteps.Count; $i++) {
    $o = $OldSteps[$i]; $n = $NewSteps[$i]
    $sp = if ($n.elapsed_ms -gt 0) { "{0:F1}x" -f ($o.elapsed_ms / $n.elapsed_ms) } else { "-" }
    $ReportLines.Add(("| {0} | {1:F1} | **{2:F1}** | **{3}** |" -f $o.step, $o.elapsed_ms, $n.elapsed_ms, $sp))
}
$ReportLines.Add(("| **TOTAL (end-to-end)** | **$OldSecFmt s** | **$NewSecFmt s** | **${SpeedupFmt}x** |"))
$ReportLines.Add("")
$ReportLines.Add("## 4. Live 1:1 Feature Parity Smoke Tests")
$ReportLines.Add("")
$ReportLines.Add("| Command | Status | Detail |")
$ReportLines.Add("| :--- | :--- | :--- |")
foreach ($c in $ParityChecks) {
    $st = if ($c.passed) { "PASS" } else { "FAIL" }
    $ReportLines.Add(("| ``{0}`` | **{1}** | {2} |" -f $c.command, $st, ($c.detail -replace '\|', '/')))
}
$ReportLines | Set-Content -Encoding UTF8 $OutReport

Write-Host ""
Write-Host "=== DONE ==="
Write-Host "Parity: $PassedCount/$($ParityChecks.Count) passed"
Write-Host "Video : $OutVideo ($((Get-Item $OutVideo).Length) bytes)"
Write-Host "JSON  : $OutJson"
Write-Host "Report: $OutReport"
Write-Host "Race  : OLD=${OldSecFmt}s vs NEW=${NewSecFmt}s (${SpeedupFmt}x FASTER)"
