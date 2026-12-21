# Run the already-built player with a host-side timeout (including driver init).
[CmdletBinding()]
param(
    [ValidateSet('auto','dx12','vulkan')][string]$Backend = 'auto',
    [string]$Project
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot
$name = if ($env:OS -eq 'Windows_NT') { 'luxury-player.exe' } else { 'luxury-player' }
$binary = Join-Path $root "target/debug/$name"
if (-not (Test-Path -LiteralPath $binary)) { throw 'Build luxury-player first with tools/build.ps1 -Action build -Package luxury-player.' }
# Use an owned Process directly: Windows PowerShell 5.1 Start-Process can lose
# the exit-code handle for very short-lived children. Inherit stdout/stderr.
$start = [Diagnostics.ProcessStartInfo]::new()
$start.FileName = $binary
$start.Arguments = "--smoke --backend $Backend"
if ($Project) {
    $projectPath = (Resolve-Path -LiteralPath $Project).Path
    if ($projectPath.Contains('"') -or $projectPath.EndsWith('\')) { throw 'Unsupported quoted/trailing-separator project path.' }
    $start.Arguments += ' --project "' + $projectPath + '"'
}
$start.WorkingDirectory = $root
$start.UseShellExecute = $false
$process = [Diagnostics.Process]::new()
$process.StartInfo = $start
try {
    if (-not $process.Start()) { throw 'Could not start player.' }
    if (-not $process.WaitForExit(30000)) {
        # Only terminate the process object this script started, never a name/PID search.
        $process.Kill()
        $process.WaitForExit()
        throw 'Player exceeded the 30-second host deadline; owned process terminated.'
    }
    $process.Refresh()
    if ($process.ExitCode -ne 0) { throw "Player smoke failed: exit $($process.ExitCode)" }
    Write-Host "PASS: $Backend player smoke exited successfully."
} finally { $process.Dispose() }
