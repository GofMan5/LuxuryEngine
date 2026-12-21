# Repeat bounded packaged CPU scenarios without opening a window or using GPU.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$PackageDirectory,
    [ValidateRange(1, 1000)][int]$Cycles = 20,
    [switch]$IncludeWalk3D
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$package = [IO.Path]::GetFullPath($PackageDirectory)
$player = Join-Path $package 'luxury-player.exe'
$collectProject = Join-Path $package 'samples/collect-project'
$walk3dProject = Join-Path $package 'samples/gltf-walk-project'
foreach ($path in $player, $collectProject) { if (-not (Test-Path -LiteralPath $path)) { throw "Missing soak path: $path" } }
if ($IncludeWalk3D -and -not (Test-Path -LiteralPath $walk3dProject)) { throw "Missing Walk3D soak path: $walk3dProject" }
$hashes = @{}
foreach ($rootProject in @($collectProject) + $(if ($IncludeWalk3D) { @($walk3dProject) } else { @() })) {
    foreach ($path in Get-ChildItem -LiteralPath $rootProject -File -Recurse) {
        $hashes[$path.FullName] = (Get-FileHash -LiteralPath $path.FullName -Algorithm SHA256).Hash
    }
}

function Invoke-SoakCycle([string]$Name, [string]$Flag, [string]$Project, [int]$Cycle, [string]$RequiredPattern) {
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $player
    $start.Arguments = "$Flag --project `"$Project`""
    $start.WorkingDirectory = Join-Path ([IO.Path]::GetTempPath()) ('luxury-soak-cwd-' + [guid]::NewGuid().ToString('N'))
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $null = New-Item -ItemType Directory -Path $start.WorkingDirectory
    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $start
    try {
        if (-not $process.Start()) { throw "$Name cycle $Cycle could not start player." }
        if (-not $process.WaitForExit(15000)) { $process.Kill(); throw "$Name cycle $Cycle exceeded 15 seconds." }
        $stdout = $process.StandardOutput.ReadToEnd()
        $stderr = $process.StandardError.ReadToEnd()
        if ($process.ExitCode -ne 0 -or $stdout -notmatch $RequiredPattern) {
            throw "$Name cycle $Cycle failed: exit=$($process.ExitCode) stdout=$stdout stderr=$stderr"
        }
        if ($stderr) { throw "$Name cycle $Cycle wrote unexpected stderr: $stderr" }
    } finally { $process.Dispose() }
}

for ($cycle = 1; $cycle -le $Cycles; $cycle++) {
    Invoke-SoakCycle 'Collect' '--simulate-game' $collectProject $cycle 'status=won.*goals=2/2.*restart_status=playing.*restart_goals=0/2.*restart_ticks=0'
    if ($IncludeWalk3D) {
        Invoke-SoakCycle 'Walk3D' '--simulate-game3d' $walk3dProject $cycle 'status=won.*goals=1/1.*restart_status=playing.*restart_goals=0/1.*restart_ticks=0'
    }
}
foreach ($path in $hashes.Keys) {
    if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -cne $hashes[$path]) { throw "Soak mutated project file: $path" }
}
$label = if ($IncludeWalk3D) { 'Collect + Walk3D' } else { 'Collect' }
Write-Host "PASS: $Cycles headless $label cycles; project hashes unchanged; no window/GPU/audio path."