param(
    [Parameter(Mandatory = $true)][string]$Apk,
    [Parameter(Mandatory = $true)][string]$Version
)
# Release APK gate: package/version, required permissions, arm64 native code,
# v2+ signature verification, and 16 KB ELF LOAD alignment + GNU_RELRO on every
# .so packed into the APK. Fails the release on any mismatch.
$ErrorActionPreference = 'Stop'

$apkPath = (Resolve-Path $Apk).Path
$sdk = $null
if ($env:ANDROID_HOME) { $sdk = $env:ANDROID_HOME }
elseif ($env:ANDROID_SDK_ROOT) { $sdk = $env:ANDROID_SDK_ROOT }
else { $sdk = Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
if (-not (Test-Path $sdk)) { throw "Android SDK not found at $sdk" }

$bt = Get-ChildItem (Join-Path $sdk 'build-tools') -Directory |
    Sort-Object { try { [version]($_.Name -replace '[^0-9.].*$', '') } catch { [version]'0.0' } } -Descending |
    Select-Object -First 1
if (-not $bt) { throw "No build-tools under $sdk\build-tools" }

$aapt2 = Join-Path $bt.FullName 'aapt2.exe'
$aapt2 += '' # keep path string
$apksigner = Join-Path $bt.FullName 'apksigner.bat'
$badging = & $aapt2 dump badging $apkPath 2>&1
if ($LASTEXITCODE -ne 0) { throw "aapt2 dump badging failed: $($badging -join "`n")" }
$joined = $badging -join "`n"

function Require-Pattern([string]$Pattern, [string]$Label) {
    if ($joined -notmatch $Pattern) { throw "APK gate failed: $Label (missing pattern: $Pattern)" }
    Write-Host "OK: $Label"
}

Require-Pattern "package: name='dev\.hightv\.tv' versionCode='\d+' versionName='$([regex]::Escape($Version))'" 'package id + version'
Require-Pattern "uses-permission: name='android\.permission\.INTERNET'" 'INTERNET permission'
Require-Pattern "native-code: 'arm64-v8a'" 'arm64-v8a native code'

& $apksigner verify --verbose $apkPath 2>&1 | Select-Object -First 12 | ForEach-Object { Write-Host $_ }
if ($LASTEXITCODE -ne 0) { throw 'apksigner verify failed' }
Write-Host 'OK: apksigner signature verified (v1/v2/v3 as reported above)'

# Select the newest NDK r30+ under the SDK (ANDROID_NDK_ROOT may be the runner default r27).
$ndkDirs = @()
$ndkRoot = Join-Path $sdk 'ndk'
if (Test-Path $ndkRoot) {
    $ndkDirs = Get-ChildItem $ndkRoot -Directory |
        Where-Object { Test-Path (Join-Path $_.FullName 'source.properties') } |
        Sort-Object { try { [version]($_.Name -replace '[^0-9.].*$', '') } catch { [version]'0.0' } } -Descending |
        ForEach-Object { $_.FullName }
}
$ndk = $ndkDirs | Select-Object -First 1
if (-not $ndk) { throw "No NDK found under $ndkRoot; cannot verify ELF alignment" }
$readelf = Get-ChildItem $ndk -Recurse -Filter 'llvm-readelf.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $readelf) { throw "llvm-readelf.exe not found under $ndk" }

Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead($apkPath)
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("hightv-verify-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp | Out-Null
$checked = 0
try {
    $soEntries = $zip.Entries | Where-Object { $_.FullName -match '^lib/.+\.so$' }
    if (-not $soEntries) { throw 'APK contains no lib/<abi>/*.so entries' }
    foreach ($entry in $soEntries) {
        $dest = Join-Path $tmp ($entry.Name)
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $dest, $true)
        $out = & $readelf.FullName -lW $dest 2>&1
        if ($LASTEXITCODE -ne 0) { throw "llvm-readelf failed on $($entry.FullName)" }
        $loads = @($out | Where-Object { $_ -match '^\s*LOAD\s' })
        if ($loads.Count -eq 0) { throw "No LOAD segments in $($entry.FullName)" }
        foreach ($load in $loads) {
            if ($load -notmatch '0x4000\s*$') { throw "ELF LOAD not 0x4000-aligned in $($entry.FullName): $load" }
        }
        if (-not ($out | Where-Object { $_ -match 'GNU_RELRO' })) { throw "GNU_RELRO missing in $($entry.FullName)" }
        Write-Host "OK: $($entry.FullName) LOAD 0x4000 + GNU_RELRO"
        $checked++
    }
} finally {
    $zip.Dispose()
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
if ($checked -eq 0) { throw 'No native libraries were checked' }
Write-Host "APK gates passed ($checked native libraries checked)."