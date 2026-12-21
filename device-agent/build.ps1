# Build script compile Java on-device agent thanh fast-adb-agent.dex
# Khong phu thuoc Gradle hay thu vien ben ngoai, dung truc tiep javac + d8.bat

$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Split-Path -Parent $ScriptDir
$SrcDir = Join-Path $ScriptDir "src"
$BuildDir = Join-Path $ScriptDir "build"
$ClassesDir = Join-Path $BuildDir "classes"
$DexDir = Join-Path $BuildDir "dex"
$TargetAssetDir = Join-Path $RepoRoot "crates\fast-adb-core\assets"
$TargetDex = Join-Path $TargetAssetDir "fast-adb-agent.dex"

# --- Tim JDK (uu tien PATH, fallback ve Android Studio JBR) ---
$JavacPath = $null
$JavacCmd = Get-Command "javac.exe" -ErrorAction SilentlyContinue
if ($JavacCmd) {
    $JavacPath = $JavacCmd.Source
} else {
    $Candidates = @(
        "C:\Program Files\Android\Android Studio\jbr\bin\javac.exe",
        "C:\Program Files\Android\Android Studio1\jbr\bin\javac.exe"
    )
    if ($env:JAVA_HOME) {
        $Candidates = @((Join-Path $env:JAVA_HOME "bin\javac.exe")) + $Candidates
    }
    foreach ($c in $Candidates) {
        if (Test-Path $c) {
            $JavacPath = $c
            break
        }
    }
}
if (-not $JavacPath) {
    throw "Khong tim thay javac.exe. Cai dat JDK hoac Android Studio JBR."
}
$JdkBin = Split-Path -Parent $JavacPath
$JdkHome = Split-Path -Parent $JdkBin
$env:JAVA_HOME = $JdkHome
$env:PATH = "$JdkBin;$env:PATH"
Write-Host "[build] JDK: $JdkHome"

# --- Tim Android SDK ---
$SdkRoot = $null
foreach ($c in @($env:ANDROID_HOME, $env:ANDROID_SDK_ROOT, "C:\dev\android-sdk", "$env:LOCALAPPDATA\Android\Sdk")) {
    if ($c -and (Test-Path $c)) {
        $SdkRoot = $c
        break
    }
}
if (-not $SdkRoot) {
    throw "Khong tim thay Android SDK."
}
Write-Host "[build] Android SDK: $SdkRoot"

# --- Chon android.jar (uu tien android-34, fallback ban cao nhat) ---
$AndroidJar = Join-Path $SdkRoot "platforms\android-34\android.jar"
if (-not (Test-Path $AndroidJar)) {
    $PlatformDirs = Get-ChildItem (Join-Path $SdkRoot "platforms") -Directory | Sort-Object Name -Descending
    foreach ($d in $PlatformDirs) {
        $jar = Join-Path $d.FullName "android.jar"
        if (Test-Path $jar) {
            $AndroidJar = $jar
            break
        }
    }
}
if (-not (Test-Path $AndroidJar)) {
    throw "Khong tim thay android.jar trong $SdkRoot\platforms."
}
Write-Host "[build] android.jar: $AndroidJar"

# --- Chon d8.bat (uu tien 36.0.0, fallback ban cao nhat) ---
$D8Bat = Join-Path $SdkRoot "build-tools\36.0.0\d8.bat"
if (-not (Test-Path $D8Bat)) {
    $BtDirs = Get-ChildItem (Join-Path $SdkRoot "build-tools") -Directory | Sort-Object Name -Descending
    foreach ($d in $BtDirs) {
        $cand = Join-Path $d.FullName "d8.bat"
        if (Test-Path $cand) {
            $D8Bat = $cand
            break
        }
    }
}
if (-not (Test-Path $D8Bat)) {
    throw "Khong tim thay d8.bat trong $SdkRoot\build-tools."
}
Write-Host "[build] d8: $D8Bat"

# --- Don thu muc build ---
if (Test-Path $BuildDir) {
    Remove-Item -Recurse -Force $BuildDir
}
New-Item -ItemType Directory -Force -Path $ClassesDir | Out-Null
New-Item -ItemType Directory -Force -Path $DexDir | Out-Null
New-Item -ItemType Directory -Force -Path $TargetAssetDir | Out-Null

# --- Bien dich Java source ---
$JavaFiles = Get-ChildItem -Path $SrcDir -Recurse -Filter "*.java" | ForEach-Object { $_.FullName }
if (-not $JavaFiles -or $JavaFiles.Count -eq 0) {
    throw "Khong tim thay file .java nao trong $SrcDir"
}
Write-Host "[build] Compiling $($JavaFiles.Count) Java files..."
& $JavacPath --release 8 -encoding UTF-8 -Xlint:-options -cp $AndroidJar -d $ClassesDir @JavaFiles
if ($LASTEXITCODE -ne 0) {
    throw "javac failed with exit code $LASTEXITCODE"
}

# --- Dong goi DEX bang d8 ---
$ClassFiles = Get-ChildItem -Path $ClassesDir -Recurse -Filter "*.class" | ForEach-Object { $_.FullName }
Write-Host "[build] Packing $($ClassFiles.Count) class files with d8..."
& $D8Bat --min-api 26 --lib $AndroidJar --output $DexDir @ClassFiles
if ($LASTEXITCODE -ne 0) {
    throw "d8 failed with exit code $LASTEXITCODE"
}

$BuiltDex = Join-Path $DexDir "classes.dex"
if (-not (Test-Path $BuiltDex)) {
    throw "Khong tim thay $BuiltDex sau khi chay d8."
}
Copy-Item -Force $BuiltDex $TargetDex

$Info = Get-Item $TargetDex
$Hash = (Get-FileHash -Algorithm SHA256 $TargetDex).Hash.ToLower()
Write-Host "[build] OK: $TargetDex ($($Info.Length) bytes)"
Write-Host "[build] SHA256: $Hash"
