# Requires PowerShell 5.1+ (7+ on Linux). No deletion or global cache maintenance.
[CmdletBinding()]
param(
    [ValidateSet('build', 'check', 'test', 'clippy', 'fmt', 'run', 'verify', 'report')]
    [string]$Action = 'check',
    [string]$Package = 'luxury-core',
    [ValidateSet('dev', 'release')][string]$Profile = 'dev',
    [ValidateRange(0.000001, 1024)][double]$WarningGiB = 8,
    [ValidateRange(0.000001, 1024)][double]$StopGiB = 12
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($WarningGiB -gt $StopGiB) { throw 'WarningGiB must not exceed StopGiB.' }
if ($Profile -ne 'dev' -and $Action -ne 'build') { throw 'Profile applies only to the build action.' }
$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root 'target'

function Measure-Target {
    [long]$bytes = 0
    if (Test-Path -LiteralPath $target) {
        $pending = [System.Collections.Generic.Stack[string]]::new()
        $pending.Push($target)
        while ($pending.Count -gt 0) {
            $path = $pending.Pop()
            $item = Get-Item -LiteralPath $path -Force
            if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
                throw "Refusing linked target entry: $path"
            }
            if ($item.PSIsContainer) {
                foreach ($child in Get-ChildItem -LiteralPath $path -Force) {
                    $pending.Push($child.FullName)
                }
            } else { $bytes += $item.Length }
        }
    }
    Write-Host ('target: {0:N3} GiB ({1} bytes) - {2}' -f ($bytes / 1GB), $bytes, $target)
    if ($bytes -ge $WarningGiB * 1GB) { Write-Warning 'Cache warning threshold reached; see docs/dev/BUILD.md.' }
    return $bytes
}

function Invoke-Cargo([string[]]$CargoArgs) {
    Write-Host ('cargo ' + ($CargoArgs -join ' '))
    & cargo @CargoArgs
    if ($LASTEXITCODE -ne 0) { throw "Cargo failed with exit code $LASTEXITCODE" }
}

# The wrapper is the single local build owner. A persistent empty lock file is normal.
$lock = $null
$oldTarget = $env:CARGO_TARGET_DIR
$oldBuild = $env:CARGO_BUILD_BUILD_DIR
try {
    $lockPath = Join-Path $root '.luxury-build.lock'
    if ((Test-Path -LiteralPath $lockPath) -and
        ((Get-Item -LiteralPath $lockPath -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Refusing linked build lock.'
    }
    $lock = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate,
        [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
    $before = Measure-Target
    if ($Action -eq 'report') { return }
    if ($before -ge $StopGiB * 1GB) {
        throw 'Cache stop threshold reached. No build started; arrange explicit maintenance.'
    }
    if ($Package -notmatch '^[a-zA-Z0-9][a-zA-Z0-9_-]*$') { throw 'Invalid Cargo package name.' }
    foreach ($override in @($oldTarget, $oldBuild)) {
        if ($override) {
            $resolvedOverride = if ([IO.Path]::IsPathRooted($override)) { $override } else { Join-Path $root $override }
            if ([IO.Path]::GetFullPath($resolvedOverride) -ne [IO.Path]::GetFullPath($target)) {
                throw 'External target/build-dir override is prohibited by the local cache policy.'
            }
        }
    }
    $env:CARGO_TARGET_DIR = $target
    $env:CARGO_BUILD_BUILD_DIR = $target
    Push-Location $root
    try {
        switch ($Action) {
            'build' {
                Invoke-Cargo -CargoArgs @('build', '--offline', '--locked', '-p', $Package, '--profile', $Profile)
                if ($Package -eq 'luxury-player') {
                    $directory = Join-Path $target $(if ($Profile -eq 'dev') { 'debug' } else { 'release' })
                    $assets = Join-Path $directory 'assets'
                    foreach ($path in @($directory, $assets, (Join-Path $assets 'clear-color.txt'))) {
                        if ((Test-Path -LiteralPath $path) -and
                            ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                            throw "Refusing linked content staging destination: $path"
                        }
                    }
                    $null = New-Item -ItemType Directory -Path $assets -Force
                    Copy-Item -LiteralPath (Join-Path $root 'assets/clear-color.txt') -Destination $assets -Force
                }
            }
            'check' { Invoke-Cargo -CargoArgs @('check', '--offline', '--locked', '-p', $Package) }
            'test' { Invoke-Cargo -CargoArgs @('test', '--offline', '--locked', '-p', $Package) }
            'clippy' { Invoke-Cargo -CargoArgs @('clippy', '--offline', '--locked', '-p', $Package, '--all-targets', '--', '-D', 'warnings') }
            'fmt' { Invoke-Cargo -CargoArgs @('fmt', '--all', '--', '--check') }
            'run' { Invoke-Cargo -CargoArgs @('run', '--offline', '--locked', '-p', 'luxury-headless') }
            'verify' {
                Invoke-Cargo -CargoArgs @('fmt', '--all', '--', '--check')
                Invoke-Cargo -CargoArgs @('check', '--offline', '--locked', '--workspace', '--all-targets')
                Invoke-Cargo -CargoArgs @('clippy', '--offline', '--locked', '--workspace', '--all-targets', '--', '-D', 'warnings')
                Invoke-Cargo -CargoArgs @('test', '--offline', '--locked', '--workspace')
                Invoke-Cargo -CargoArgs @('run', '--offline', '--locked', '-p', 'luxury-headless')
            }
        }
    } finally {
        Pop-Location
        $after = Measure-Target
        if ($after -ge $StopGiB * 1GB) {
            throw 'Post-build cache limit exceeded. Artifacts preserved; further builds blocked.'
        }
    }
} finally {
    $env:CARGO_TARGET_DIR = $oldTarget
    $env:CARGO_BUILD_BUILD_DIR = $oldBuild
    if ($null -ne $lock) { $lock.Dispose() }
}
