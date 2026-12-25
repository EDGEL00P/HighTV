# Android/Rust-only release build (no Gradle, no emulator/x86_64, no device install).
# Discovers the NDK (r30+) and a real JDK dynamically, renders the versioned
# manifest from its template, loads signing credentials from the environment
# or the gitignored password file, then builds the arm64 release APK and
# verifies 16 KB page alignment.
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$appDir = Join-Path $root 'rust-app'

# ---- Android SDK / NDK (NDK r30+ required for Skia prebuilts + 16 KB pages) ----
$sdk = Join-Path $env:LOCALAPPDATA 'Android\Sdk'
if ($env:ANDROID_HOME) {
    $sdk = $env:ANDROID_HOME
} elseif ($env:ANDROID_SDK_ROOT) {
    $sdk = $env:ANDROID_SDK_ROOT
}
if (-not (Test-Path $sdk)) {
    throw "Android SDK not found at $sdk; set ANDROID_HOME."
}

$ndkCandidates = @()
if ($env:ANDROID_NDK_ROOT) { $ndkCandidates += $env:ANDROID_NDK_ROOT }
$ndkRoot = Join-Path $sdk 'ndk'
if (Test-Path $ndkRoot) {
    $ndkCandidates += Get-ChildItem -Path $ndkRoot -Directory |
        Where-Object { Test-Path (Join-Path $_.FullName 'source.properties') } |
        Sort-Object {
            $raw = $_.Name -replace '[^0-9.].*$', ''
            try { [version]$raw } catch { [version]'0.0' }
        } -Descending |
        ForEach-Object { $_.FullName }
}
# Pick the first candidate that is actually r30+ so a runner's default
# ANDROID_NDK_ROOT (e.g. r27 on windows-latest) cannot shadow an installed r30.
$ndk = $null
$revision = $null
$seen = @()
foreach ($candidate in $ndkCandidates) {
    if (-not $candidate -or -not (Test-Path (Join-Path $candidate 'source.properties'))) { continue }
    $seen += $candidate
    $revisionLine = Select-String -Path (Join-Path $candidate 'source.properties') -Pattern '^\s*(?:Pkg\.)?Revision\s*=\s*(.+)$' |
        Select-Object -First 1
    $candidateRevision = $null
    if ($revisionLine) {
        $revisionText = $revisionLine.Matches[0].Groups[1].Value.Trim()
        $revMatch = [regex]::Match($revisionText, '^\d+(\.\d+)*')
        if ($revMatch.Success) {
            try { $candidateRevision = [version]$revMatch.Value } catch { }
        }
    }
    if ($candidateRevision -and $candidateRevision.Major -ge 30) {
        $ndk = $candidate
        $revision = $candidateRevision
        break
    }
}
if (-not $ndk) {
    if ($seen.Count -eq 0) {
        throw "No Android NDK found under $ndkRoot; install NDK r30+ or set ANDROID_NDK_ROOT."
    }
    throw "NDK r30+ is required (no r30+ under $ndkRoot or ANDROID_NDK_ROOT); install NDK r30+ or set ANDROID_NDK_ROOT."
}
$env:ANDROID_NDK_ROOT = (Resolve-Path $ndk).Path
Write-Host "NDK: $revision at $ndk"

# Bindgen (skia-bindings and any -sys crate without prebuilt Android
# bindings): use the NDK's libclang and its Android sysroot so the
# generated types match the target.
$llvm = Join-Path $env:ANDROID_NDK_ROOT 'toolchains\llvm\prebuilt\windows-x86_64'
$llvmBin = Join-Path $llvm 'bin'
$llvmSysroot = Join-Path $llvm 'sysroot'
if (-not (Test-Path (Join-Path $llvmBin 'libclang.dll')) -or -not (Test-Path $llvmSysroot)) {
    throw "NDK libclang/sysroot not found under $llvm"
}
$env:LIBCLANG_PATH = $llvmBin
# libclang's arg parser strips Windows backslashes; give it forward slashes.
$sysrootArg = $llvmSysroot -replace '\\', '/'
$env:BINDGEN_EXTRA_CLANG_ARGS = "--target=aarch64-linux-android26 --sysroot=$sysrootArg"
$env:PATH = "$llvmBin;$env:PATH"

# ---- JDK ----
# Without a real JDK, cargo-apk2 picks the last java.exe on PATH (Oracle's
# javapath shim) and fails with os error 3 looking for javapath\bin\javac.
function Find-Jdk {
    if ($env:JAVA_HOME -and (Test-Path (Join-Path $env:JAVA_HOME 'bin\javac.exe'))) {
        return $env:JAVA_HOME
    }
    $searchRoots = @(
        (Join-Path $env:ProgramFiles 'Eclipse Adoptium'),
        (Join-Path $env:ProgramFiles 'Java'),
        (Join-Path $env:ProgramFiles 'Microsoft'),
        (Join-Path $env:ProgramFiles 'Zulu'),
        (Join-Path $env:ProgramFiles 'BellSoft'),
        (Join-Path $env:ProgramFiles 'Amazon Corretto'),
        (Join-Path $env:LOCALAPPDATA 'Programs\Eclipse Adoptium')
    )
    $found = @()
    foreach ($searchRoot in $searchRoots) {
        if ($searchRoot -and (Test-Path $searchRoot)) {
            $found += Get-ChildItem -Path $searchRoot -Directory |
                Where-Object { Test-Path (Join-Path $_.FullName 'bin\javac.exe') } |
                Sort-Object Name -Descending |
                ForEach-Object { $_.FullName }
        }
    }
    return ($found | Select-Object -First 1)
}
$jdk = Find-Jdk
if (-not $jdk) {
    throw 'No JDK with bin\javac.exe found; set JAVA_HOME to a real JDK.'
}
$env:JAVA_HOME = $jdk
Write-Host "JDK: $jdk"

# ---- Version + manifest (single source: Cargo.toml package.version) ----
$cargoToml = Join-Path $appDir 'Cargo.toml'
$cargoText = Get-Content -Path $cargoToml -Raw
$packageBlock = [regex]::Match($cargoText, '(?ms)^\[package\]\s*\r?\n(.*?)(?=^\[|\z)').Groups[1].Value
$versionMatch = [regex]::Match($packageBlock, '(?m)^\s*version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) {
    throw "Could not read [package] version from $cargoToml"
}
$version = $versionMatch.Groups[1].Value
$numeric = [regex]::Match($version, '^(\d+)\.(\d+)\.(\d+)')
if (-not $numeric.Success) {
    throw "Package version '$version' must start with MAJOR.MINOR.PATCH"
}
$vMajor = [uint64]$numeric.Groups[1].Value
$vMinor = [uint64]$numeric.Groups[2].Value
$vPatch = [uint64]$numeric.Groups[3].Value
if ($vMajor -gt 255 -or $vMinor -gt 255 -or $vPatch -gt 255) {
    throw "Package version '$version' parts must be <= 255 for Android versionCode"
}
# Same formula as cargo-apk2's VersionCode::from_semver(...).to_code(1).
$versionCode = [uint32](([uint64]1 -shl 24) -bor ($vMajor -shl 16) -bor ($vMinor -shl 8) -bor $vPatch)

$templatePath = Join-Path $appDir 'android\AndroidManifest.template.xml'
$manifestText = Get-Content -Path $templatePath -Raw
$manifestText = $manifestText.Replace('@VERSION_CODE@', $versionCode.ToString())
$manifestText = $manifestText.Replace('@VERSION_NAME@', $version)
if ($manifestText.Contains('@VERSION_')) {
    throw "Unreplaced placeholder in $templatePath"
}
$manifestPath = Join-Path $appDir 'target\android\AndroidManifest.xml'
New-Item -ItemType Directory -Force -Path (Split-Path $manifestPath) | Out-Null
[System.IO.File]::WriteAllText($manifestPath, $manifestText, (New-Object System.Text.UTF8Encoding($false)))
Write-Host "Manifest: versionName=$version versionCode=$versionCode"

# ---- Release signing credentials (never stored in tracked source) ----
$keystorePath = Join-Path $appDir 'hightv-release.keystore'
if ($env:CARGO_APK_RELEASE_KEYSTORE) {
    $keystorePath = $env:CARGO_APK_RELEASE_KEYSTORE
}
if (-not (Test-Path $keystorePath)) {
    throw "Release keystore not found at $keystorePath; set CARGO_APK_RELEASE_KEYSTORE."
}
$keystorePassword = ''
if ($env:HIGH_TV_KEYSTORE_PASSWORD) {
    $keystorePassword = $env:HIGH_TV_KEYSTORE_PASSWORD
} elseif ($env:CARGO_APK_RELEASE_KEYSTORE_PASSWORD) {
    $keystorePassword = $env:CARGO_APK_RELEASE_KEYSTORE_PASSWORD
} else {
    $passwordFile = Join-Path $appDir 'hightv-release.keystore.password'
    if (Test-Path $passwordFile) {
        $keystorePassword = (Get-Content -Path $passwordFile -Raw).Trim()
    }
}
if (-not $keystorePassword) {
    throw 'No release keystore password; set HIGH_TV_KEYSTORE_PASSWORD or write rust-app\hightv-release.keystore.password (gitignored).'
}
$env:CARGO_APK_RELEASE_KEYSTORE = (Resolve-Path $keystorePath).Path
$env:CARGO_APK_RELEASE_KEYSTORE_PASSWORD = $keystorePassword

Push-Location $appDir
try {
    cargo apk2 build --target aarch64-linux-android --lib --release
    if ($LASTEXITCODE -ne 0) {
        throw "cargo apk2 build failed ($LASTEXITCODE)"
    }

    # Resolve the real target dir from cargo (workspace root, not rust-app).
    $targetDir = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).target_directory
    $apk = Join-Path $targetDir 'release\apk\hightv_app.apk'
    $bt = (Get-ChildItem "$sdk\build-tools" -Directory |
        Sort-Object { [version]($_.Name -replace '[^0-9.].*$', '') } -Descending |
        Select-Object -First 1).FullName
    $zipalign = Join-Path $bt 'zipalign.exe'
    # Bare 4, not -4: build-tools 36/37 reject '-4' as an unknown option.
    & $zipalign -c -P 16 4 $apk
    if ($LASTEXITCODE -ne 0) {
        throw "16 KB alignment check failed ($LASTEXITCODE)"
    }
    Write-Host ('OK: {0} ({1:N2} MB)' -f $apk, ((Get-Item $apk).Length / 1MB))
} finally {
    Pop-Location
}