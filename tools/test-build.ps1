# Negative-path checks; no external test framework and no file deletion.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot
$build = Join-Path $PSScriptRoot 'build.ps1'
function Expect-Failure([scriptblock]$Body, [string]$Pattern) {
    $failedAsExpected = $false
    try { & $Body } catch {
        if ($_.Exception.Message -notmatch $Pattern) { throw }
        $failedAsExpected = $true
    }
    if (-not $failedAsExpected) { throw "Expected failure matching: $Pattern" }
}
if (-not (Test-Path -LiteralPath (Join-Path $root 'target/debug'))) {
    throw 'Run build.ps1 -Action verify first; this check uses its existing artifacts.'
}
Expect-Failure { & $build -Action check -WarningGiB 0.000001 -StopGiB 0.000001 } 'Cache stop threshold'
Expect-Failure { & $build -Action check -Package '--invalid' } 'Invalid Cargo package'
Expect-Failure { & $build -Action check -Profile release } 'Profile applies only to the build action'
Expect-Failure { & $build -Action check -Package 'luxury-package-that-does-not-exist' } 'Cargo failed with exit code'
$old = $env:CARGO_TARGET_DIR
try {
    $env:CARGO_TARGET_DIR = Join-Path $root 'not-the-target'
    Expect-Failure { & $build -Action check } 'External target/build-dir override'
} finally { $env:CARGO_TARGET_DIR = $old }
$lock = [IO.File]::Open((Join-Path $root '.luxury-build.lock'),
    [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
try {
    # Do not depend on localized Windows error text.
    $refused = $false
    try { & $build -Action report } catch { $refused = $true }
    if (-not $refused) { throw 'Concurrent build owner was not rejected.' }
} finally { $lock.Dispose() }
& $build -Action report
# The intentionally failing Cargo command above must not set the test process exit code.
$global:LASTEXITCODE = 0
Write-Host 'PASS: size stop, invalid package, Cargo failure, path override, lock contention and recovery.'
