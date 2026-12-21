# Verify an existing dev package, then test a retained copy outside the checkout.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$PackageDirectory,
    [switch]$Headless,
    [switch]$RequireCollect,
    [switch]$NativeCollect,
    [switch]$RequireWalk3D,
    [switch]$NativeWalk3D,
    [switch]$NoAudio,
    [switch]$KeepArtifacts,
    [ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ExpectedLockSha256,
    [ValidateSet('auto', 'dx12', 'vulkan')][string]$Backend = 'auto'
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$onLinux = $env:OS -ne 'Windows_NT' -and (Get-Variable -Name IsLinux -ValueOnly -ErrorAction SilentlyContinue)
if ($Headless -and ($NativeCollect -or $NativeWalk3D -or $PSBoundParameters.ContainsKey('Backend'))) { throw 'Headless verification does not accept native smoke options.' }
if ($NoAudio -and -not ($NativeCollect -or $NativeWalk3D)) { throw '-NoAudio requires -NativeCollect or -NativeWalk3D.' }
if ($onLinux -and -not $Headless -and $Backend -ne 'vulkan') { throw 'Linux GPU smoke requires explicit -Backend vulkan; otherwise use -Headless.' }
if (-not $onLinux -and $env:OS -ne 'Windows_NT') { throw 'Package verification supports Windows and Linux only.' }
$platform = if ($onLinux) { 'linux' } else { 'windows' }
$executable = if ($onLinux) { 'luxury-player' } else { 'luxury-player.exe' }
$editorExecutable = if ($onLinux) { 'luxury-editor' } else { 'luxury-editor.exe' }
$serverExecutable = if ($onLinux) { 'luxury-server' } else { 'luxury-server.exe' }
$separator = [IO.Path]::DirectorySeparatorChar
$separators = [char[]]@($separator, [IO.Path]::AltDirectorySeparatorChar)
$comparison = if ($onLinux) { [StringComparison]::Ordinal } else { [StringComparison]::OrdinalIgnoreCase }
$pathComparer = if ($onLinux) { [StringComparer]::Ordinal } else { [StringComparer]::OrdinalIgnoreCase }
$root = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
$provider = $null
$drive = $null
$packagePath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($PackageDirectory, [ref]$provider, [ref]$drive)
if ($provider.Name -ne 'FileSystem') { throw 'PackageDirectory must be a filesystem path.' }
$package = [IO.Path]::GetFullPath($packagePath)
$packagePrefix = $package.TrimEnd($separators) + $separator

function Assert-Unlinked([string]$Path) {
    $current = [IO.Path]::GetFullPath($Path)
    # Keep a volume root intact, but inspect a final directory link without a trailing slash.
    if ($current.Length -gt [IO.Path]::GetPathRoot($current).Length) {
        $current = $current.TrimEnd($separators)
    }
    while ($current) {
        $item = Get-Item -LiteralPath $current -Force
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Refusing reparse point: $current" }
        $parent = [IO.Directory]::GetParent($current)
        if ($null -eq $parent) { break }
        $current = $parent.FullName
    }
}

function Get-LinuxRegularFileMode([string]$Path) {
    # Do not hash a pipe, device, or socket as if it were a regular file.
    $modeHex = & /usr/bin/stat -c '%f' -- $Path
    if ($LASTEXITCODE -ne 0 -or $modeHex -cnotmatch '^[0-9a-f]+$') { throw "Cannot read Linux file mode: $Path" }
    $mode = [Convert]::ToInt32($modeHex, 16)
    if (($mode -band 0xF000) -ne 0x8000) { throw "Expected regular file: $Path" }
    return $mode
}

Assert-Unlinked $package
$manifestPath = Join-Path $package 'manifest.json'
Assert-Unlinked $manifestPath
if ($onLinux) { $null = Get-LinuxRegularFileMode $manifestPath }
$manifestItem = Get-Item -LiteralPath $manifestPath
if ($manifestItem.PSIsContainer -or $manifestItem.Length -gt 64KB) { throw 'Manifest must be a file no larger than 64 KiB.' }
$manifest = [IO.File]::ReadAllText($manifestPath) | ConvertFrom-Json
if ($manifest.schema -ne 'luxury-dev-package-v1' -or $manifest.platform -ne $platform -or $manifest.profile -ne 'release') { throw 'Unsupported package manifest.' }
if ($manifest.cargo_lock_sha256 -cnotmatch '^[0-9a-f]{64}$') { throw 'Invalid Cargo.lock digest.' }
if ($ExpectedLockSha256 -and $manifest.cargo_lock_sha256 -cne $ExpectedLockSha256.ToLowerInvariant()) {
    throw 'Archive lockfile digest differs from expected.'
}
# Integrity only: this unsigned manifest does not authorize an untrusted executable.
$required = @($executable, 'assets/clear-color.txt', 'README.txt')
$collectFiles = @('samples/collect-project/luxury.project.json', 'samples/collect-project/main.scene.json', 'samples/collect-project/checker.png')
$walk3dFiles = @(
    'samples/gltf-walk-project/luxury.project.json',
    'samples/gltf-walk-project/main.scene.json',
    'samples/gltf-walk-project/assets/triangle.gltf',
    'samples/gltf-walk-project/assets/triangle.bin',
    'samples/gltf-walk-project/assets/walk.gltf',
    'samples/gltf-walk-project/assets/walk.bin',
    'samples/gltf-walk-project/assets/color.png'
)
$allowed = $required + $collectFiles + $walk3dFiles + @($editorExecutable, $serverExecutable, 'THIRD_PARTY_NOTICES.md')
$allowedDirectories = @('assets')
if (-not $onLinux) {
    $allowed += @('symbols/luxury_player.pdb', 'symbols/luxury_server.pdb')
    $allowedDirectories += 'symbols'
}
$seen = [Collections.Generic.Dictionary[string, bool]]::new($pathComparer)
$executableMode = $null
[long]$bytes = 0
foreach ($entry in $manifest.files) {
    if ($entry.path -cnotin $allowed -or $seen.ContainsKey($entry.path)) { throw "Unexpected/duplicate manifest path: $($entry.path)" }
    $seen[$entry.path] = $true
    $path = Join-Path $package $entry.path
    try {
        Assert-Unlinked $path
    } catch [System.Management.Automation.ItemNotFoundException] {
        throw "Missing package file: $($entry.path)"
    }
    if ($onLinux) {
        $mode = Get-LinuxRegularFileMode $path
        if ($entry.path -ceq $executable) {
            # Check the unpacked file before staging: the verifier must not fix a bad archive.
            & /usr/bin/test -x $path
            if ($LASTEXITCODE -ne 0) { throw "Unpacked player is not executable: $path" }
            if ($mode -band 0x0E00) { throw "Unexpected special mode bits on player: $path" }
            $executableMode = $mode
        }
    }
    $item = Get-Item -LiteralPath $path -Force
    if ($item.PSIsContainer -or $item.Length -ne $entry.bytes -or $entry.sha256 -cnotmatch '^[0-9a-f]{64}$') { throw "Invalid file metadata: $($entry.path)" }
    $bytes += $item.Length
    if ($bytes -gt 512MB) { throw 'Package exceeds 512 MiB.' }
    if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() -cne $entry.sha256) { throw "Hash mismatch: $($entry.path)" }
}
foreach ($name in $required) { if (-not $seen.ContainsKey($name)) { throw "Missing manifest entry: $name" } }
$collectCount = @($collectFiles | Where-Object { $seen.ContainsKey($_) }).Count
$hasCollect = $collectCount -eq $collectFiles.Count
if (($collectCount -gt 0 -or $RequireCollect -or $NativeCollect) -and -not $hasCollect) { throw 'Collect sample inventory is incomplete.' }
$walk3dCount = @($walk3dFiles | Where-Object { $seen.ContainsKey($_) }).Count
$hasWalk3D = $walk3dCount -eq $walk3dFiles.Count
if (($walk3dCount -gt 0 -or $RequireWalk3D -or $NativeWalk3D) -and -not $hasWalk3D) { throw 'Walk3D sample inventory is incomplete.' }
if ($hasCollect -or $hasWalk3D) { $allowedDirectories += 'samples' }
if ($hasCollect) { $allowedDirectories += 'samples/collect-project' }
if ($hasWalk3D) { $allowedDirectories += @('samples/gltf-walk-project', 'samples/gltf-walk-project/assets') }
# Reject unlisted DLLs or other payloads, without traversing a linked directory.
$pending = [Collections.Generic.Stack[string]]::new()
$pending.Push($package)
while ($pending.Count -gt 0) {
    foreach ($item in Get-ChildItem -LiteralPath $pending.Pop() -Force) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Linked package entry: $($item.FullName)" }
        if (-not $item.FullName.StartsWith($packagePrefix, $comparison)) { throw "Package entry outside the inventory root: $($item.FullName)" }
        $relative = $item.FullName.Substring($packagePrefix.Length)
        if (-not $onLinux) { $relative = $relative.Replace('\', '/') }
        if ($item.PSIsContainer) {
            if ($relative -cnotin $allowedDirectories) { throw "Unexpected package directory: $relative" }
            $pending.Push($item.FullName)
        } elseif ($relative -cne 'manifest.json' -and -not $seen.ContainsKey($relative)) { throw "Unlisted package file: $relative" }
    }
}

$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
Assert-Unlinked $temp
if ($temp.TrimEnd($separators).Equals($root.TrimEnd($separators), $comparison) -or
    $temp.StartsWith($root.TrimEnd($separators) + $separator, $comparison)) { throw 'TEMP must be outside the checkout.' }
# Unicode built from code points keeps this source compatible with PS5.1 without BOM.
$unicode = [string][char]0x041B + [char]0x044E + [char]0x043A + [char]0x0441
$run = Join-Path $temp ('Luxury package ' + $unicode + ' ' + [guid]::NewGuid().ToString('N'))
if (Test-Path -LiteralPath $run) { throw 'Fresh smoke destination unexpectedly exists.' }
$null = New-Item -ItemType Directory -Path $run
$copy = Join-Path $run 'package copy'
$cwd = Join-Path $run 'unrelated cwd'
$settingsDir = Join-Path $run 'user settings'
$null = New-Item -ItemType Directory -Path $copy
$null = New-Item -ItemType Directory -Path $cwd
$null = New-Item -ItemType Directory -Path $settingsDir
$spawnedPids = [Collections.Generic.List[int]]::new()
$matrixResults = [Collections.Generic.List[object]]::new()
$failedCases = 0
$limitedCases = 0
$roCopy = $null
$roAclSid = $null
$roAclApplied = $false

function Add-MatrixResult([string]$CaseName, [string]$Expected, [string]$Actual, [ValidateSet('PASS', 'FAIL', 'LIMITED')][string]$Status) {
    $matrixResults.Add([pscustomobject]@{
        Case = $CaseName
        Expected = $Expected
        Actual = $Actual
        Status = $Status
    })
    if ($Status -eq 'FAIL') { $script:failedCases++ }
    if ($Status -eq 'LIMITED') { $script:limitedCases++ }
    Write-Host "${Status}: $CaseName | $Actual"
}

function Assert-NoPanicText([string]$Text, [string]$CaseName) {
    if ($Text -match "(?i)panicked at|RUST_BACKTRACE|thread '[^']+' panicked") {
        throw "$CaseName emitted a panic/backtrace."
    }
}

function Assert-ForeignCwdClean([string]$CaseName) {
    $entries = @(Get-ChildItem -LiteralPath $cwd -Force)
    if ($entries.Count -gt 0) {
        $names = ($entries | ForEach-Object { $_.Name }) -join ', '
        throw "$CaseName wrote unexpected file(s) into foreign CWD: $names"
    }
}

function Invoke-PlayerRun([string]$ExePath, [string[]]$ArgList, [string]$LogTag) {
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $ExePath
    if ($PSVersionTable.PSEdition -eq 'Desktop') {
        $escaped = foreach ($arg in $ArgList) {
            if ($arg -match '[\s"]') { '"' + $arg + '"' } else { $arg }
        }
        $start.Arguments = $escaped -join ' '
    } else {
        foreach ($arg in $ArgList) { $start.ArgumentList.Add($arg) }
    }
    $start.WorkingDirectory = $cwd
    $start.EnvironmentVariables['LUXURY_PLAYER_SETTINGS'] = Join-Path $settingsDir 'settings.json'
    $start.UseShellExecute = $false
    # Exclude Rust/Cargo and checkout tools from the child's executable search path.
    $start.EnvironmentVariables['PATH'] = if ($onLinux) { '/usr/bin:/bin' } else { "$env:SystemRoot\System32;$env:SystemRoot" }
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $start
    $outputs = @()
    $started = $false
    try {
        $started = $process.Start()
        if (-not $started) { throw 'Could not start owned player process.' }
        $spawnedPids.Add($process.Id)
        # Two concurrent fixed-buffer reads avoid pipe deadlock and unbounded ReadToEnd memory.
        foreach ($stream in @($process.StandardOutput.BaseStream, $process.StandardError.BaseStream)) {
            $index = $outputs.Count
            $buffer = New-Object byte[] 4096
            $log = Join-Path $run "$LogTag-$index.log"
            $file = [IO.File]::Open($log, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::Read)
            $outputs += [pscustomobject]@{ Stream = $stream; Buffer = $buffer; File = $file; Task = $stream.ReadAsync($buffer, 0, $buffer.Length); Bytes = 0L; Done = $false; Path = $log }
        }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        while ($true) {
            foreach ($output in $outputs) {
                if (-not $output.Done -and $output.Task.IsCompleted) {
                    $count = $output.Task.GetAwaiter().GetResult()
                    if ($count -eq 0) { $output.Done = $true; continue }
                    $output.Bytes += $count
                    if ($output.Bytes -gt 1MB) { throw "$LogTag exceeded 1 MiB log budget per stream." }
                    $output.File.Write($output.Buffer, 0, $count)
                    $output.Task = $output.Stream.ReadAsync($output.Buffer, 0, $output.Buffer.Length)
                }
            }
            if ($process.HasExited -and $outputs[0].Done -and $outputs[1].Done) { break }
            if ($clock.ElapsedMilliseconds -ge 30000) { throw "$LogTag exceeded 30-second process/log deadline." }
            Start-Sleep -Milliseconds 10
        }
        $process.WaitForExit()
        foreach ($output in $outputs) { $output.File.Dispose() }
        $stdout = [IO.File]::ReadAllText($outputs[0].Path)
        $stderr = [IO.File]::ReadAllText($outputs[1].Path)
        return [pscustomobject]@{
            ExitCode = $process.ExitCode
            Stdout = $stdout
            Stderr = $stderr
            Combined = $stdout + "`n" + $stderr
        }
    } finally {
        if ($started -and -not $process.HasExited) {
            $process.Kill()
            if (-not $process.WaitForExit(5000)) { Write-Warning 'Owned process did not exit after Kill; inspect retained logs.' }
        }
        foreach ($output in $outputs) { $output.File.Dispose() }
        $process.Dispose()
    }
}

function Copy-PackageTree([string]$SourceRoot, [string]$DestRoot) {
    foreach ($name in @($seen.Keys) + @('manifest.json')) {
        $destination = Join-Path $DestRoot $name
        $null = New-Item -ItemType Directory -Path (Split-Path -Parent $destination) -Force
        $source = Join-Path $SourceRoot $name
        if ($onLinux -and $name -ceq $executable) {
            & /usr/bin/cp --preserve=mode -- $source $destination
            if ($LASTEXITCODE -ne 0) { throw 'Cannot copy Linux player while preserving mode.' }
        } else {
            Copy-Item -LiteralPath $source -Destination $destination
        }
    }
}

function Get-TreeSnapshot([string]$TreeRoot) {
    $prefix = $TreeRoot.TrimEnd($separators) + $separator
    $map = [Collections.Generic.Dictionary[string, string]]::new($pathComparer)
    foreach ($item in Get-ChildItem -LiteralPath $TreeRoot -Recurse -File -Force) {
        $rel = $item.FullName.Substring($prefix.Length)
        if (-not $onLinux) { $rel = $rel.Replace('\', '/') }
        $map[$rel] = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    return $map
}

function Assert-TreeSnapshotEqual([object]$Before, [object]$After, [string]$Label) {
    if ($Before.Count -ne $After.Count) {
        throw "$Label file count changed: $($Before.Count) -> $($After.Count)"
    }
    foreach ($key in $Before.Keys) {
        if (-not $After.ContainsKey($key)) { throw "$Label file disappeared: $key" }
        if ($After[$key] -cne $Before[$key]) { throw "$Label file modified: $key" }
    }
}

function Remove-ReadOnlyAclIfSet {
    if ($script:roCopy -and (Test-Path -LiteralPath $script:roCopy)) {
        if ($script:roAclApplied -and $script:roAclSid -and -not $onLinux) {
            try {
                $sidObj = [Security.Principal.SecurityIdentifier]::new($script:roAclSid)
                $acl = [IO.Directory]::GetAccessControl($script:roCopy)
                $denyRules = @($acl.GetAccessRules($true, $false, [Security.Principal.SecurityIdentifier]) |
                    Where-Object { $_.IdentityReference -eq $sidObj -and $_.AccessControlType -eq [Security.AccessControl.AccessControlType]::Deny })
                foreach ($rule in $denyRules) { $null = $acl.RemoveAccessRule($rule) }
                [IO.Directory]::SetAccessControl($script:roCopy, $acl)
                $script:roAclApplied = $false
            } catch {
                Write-Warning "Could not remove Deny ACL on $($script:roCopy): $($_.Exception.Message)"
            }
        }
        foreach ($item in Get-ChildItem -LiteralPath $script:roCopy -Recurse -Force -ErrorAction SilentlyContinue) {
            try {
                if ($item.Attributes -band [IO.FileAttributes]::ReadOnly) {
                    $item.Attributes = $item.Attributes -bxor [IO.FileAttributes]::ReadOnly
                }
            } catch {
                Write-Warning "Could not clear ReadOnly on $($item.FullName): $($_.Exception.Message)"
            }
        }
    }
}
foreach ($name in @($seen.Keys) + @('manifest.json')) {
    $destination = Join-Path $copy $name
    $null = New-Item -ItemType Directory -Path (Split-Path -Parent $destination) -Force
    $source = Join-Path $package $name
    if ($onLinux -and $name -ceq $executable) {
        & /usr/bin/cp --preserve=mode -- $source $destination
        if ($LASTEXITCODE -ne 0) { throw 'Cannot copy Linux player while preserving mode.' }
        Assert-Unlinked $destination
        if ((Get-LinuxRegularFileMode $destination) -ne $executableMode) { throw 'Copied Linux player mode differs from the unpacked file.' }
        & /usr/bin/test -x $destination
        if ($LASTEXITCODE -ne 0) { throw 'Copied Linux player is not executable.' }
    } else {
        Copy-Item -LiteralPath $source -Destination $destination
    }
}
foreach ($entry in $manifest.files) {
    $path = Join-Path $copy $entry.path
    if ((Get-Item -LiteralPath $path).Length -ne $entry.bytes -or
        (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() -cne $entry.sha256) {
        throw "Copied package changed during staging: $($entry.path)"
    }
}
$stageNote = if ($KeepArtifacts) { "Retaining smoke copy and bounded logs: $run" } else { "Temporary smoke workspace (auto-cleaned): $run" }
Write-Host $stageNote

function Invoke-Case([string]$Name, [string]$ExpectedError) {
    $exe = Join-Path $copy $executable
    if ($Name -eq 'collect') {
        $argList = @('--simulate-game', '--project', (Join-Path $copy 'samples/collect-project'))
    } elseif ($Name -eq 'walk3d') {
        $argList = @('--simulate-game3d', '--project', (Join-Path $copy 'samples/gltf-walk-project'))
    } elseif ($Name -eq 'walk3d-native') {
        $argList = @('--smoke', '--backend', $Backend.ToLowerInvariant(), '--project', (Join-Path $copy 'samples/gltf-walk-project'))
        if ($NoAudio) { $argList += '--no-audio' }
    } elseif ($Name -eq 'collect-native') {
        $argList = @('--smoke', '--backend', $Backend.ToLowerInvariant(), '--project', (Join-Path $copy 'samples/collect-project'))
        if ($NoAudio) { $argList += '--no-audio' }
    } elseif ($Name -eq 'help') {
        $argList = @('--help')
    } else {
        $argList = @('--smoke', '--backend', $Backend.ToLowerInvariant())
    }
    $res = Invoke-PlayerRun $exe $argList $Name
    $stdout = $res.Stdout
    $text = $res.Combined
    Assert-NoPanicText $text $Name
    Assert-ForeignCwdClean $Name
    if ($Name -eq 'collect') {
        $expected = '(?m)^event=game_simulation_complete [^\r\n]* status=won ticks=[1-9][0-9]* goals=2/2 player_x=\S+ restart_status=playing restart_goals=0/2 restart_ticks=0 restart_player_x=\S+\r?$'
        if ($res.ExitCode -ne 0 -or $stdout -cnotmatch $expected) { throw 'Collect simulation did not report win and reset from the relocated archive.' }
        if ($text -match 'GPU:|event=window_ready|event=smoke_pass') { throw 'Collect simulation reached GPU/window initialization.' }
    } elseif ($Name -eq 'walk3d') {
        $expected = '(?m)^event=game3d_simulation_complete [^\r\n]* status=won ticks=[1-9][0-9]* goals=1/1 start_x=\S+ won_x=\S+ restart_status=playing restart_goals=0/1 restart_ticks=0 restart_x=\S+\r?$'
        if ($res.ExitCode -ne 0 -or $stdout -cnotmatch $expected) { throw 'Walk3D simulation did not report win and reset from the relocated archive.' }
        if ($text -match 'GPU:|event=window_ready|event=smoke_pass') { throw 'Walk3D simulation reached GPU/window initialization.' }
    } elseif ($Name -eq 'walk3d-native') {
        $smoke = [regex]::Match($text, '(?m)^event=smoke_pass frames=([0-9]{1,9}) resize=800x450 zero_size_guard=true\r?$')
        if ($res.ExitCode -ne 0 -or -not $smoke.Success -or [int]$smoke.Groups[1].Value -lt 8 -or $text -notmatch '(?m)^event=project_3d_ready meshes=[1-9][0-9]* box_quads=[1-9][0-9]*\r?$') {
            throw 'Native Walk3D smoke did not reach project_3d_ready and smoke_pass.'
        }
        if ($Backend -ne 'auto' -and $text -notmatch ('(?m)^GPU:[^\r\n]*, backend=' + $Backend + ',')) { throw "Native Walk3D did not report backend $Backend." }
        if ($NoAudio -and ($text -notmatch '(?m)^event=audio_disabled reason=cli\r?$' -or $text -match '(?m)^event=audio_(ready|unavailable)\b')) {
            throw 'Native Walk3D did not skip opening the audio device.'
        }
    } elseif ($Name -eq 'collect-native') {
        $smoke = [regex]::Match($text, '(?m)^event=smoke_pass frames=([0-9]{1,9}) resize=800x450 zero_size_guard=true\r?$')
        if ($res.ExitCode -ne 0 -or -not $smoke.Success -or [int]$smoke.Groups[1].Value -lt 8 -or $text -notmatch 'event=project_presentation_ready') { throw 'Native Collect smoke did not reach project presentation and smoke_pass.' }
        if ($Backend -ne 'auto' -and $text -notmatch ('(?m)^GPU:[^\r\n]*, backend=' + $Backend + ',')) { throw "Native Collect did not report backend $Backend." }
        if ($NoAudio -and ($text -notmatch '(?m)^event=audio_disabled reason=cli\r?$' -or $text -match '(?m)^event=audio_(ready|unavailable)\b')) {
            throw 'Native Collect did not skip opening the audio device.'
        }
    } elseif ($Name -eq 'help') {
        if ($res.ExitCode -ne 0 -or $text -notmatch 'luxury-player' -or $text -notmatch '--smoke') {
            throw "$Name failed: exit $($res.ExitCode), player help required."
        }
        if ($text -match 'GPU:|event=window_ready|event=smoke_pass') { throw "$Name reached GPU/window initialization." }
    } elseif ($ExpectedError) {
        if ($res.ExitCode -eq 0 -or $text -notmatch [regex]::Escape($ExpectedError)) { throw "$Name did not fail with expected asset error: $ExpectedError" }
        if ($text -match 'GPU:|event=window_ready|event=smoke_pass') { throw "$Name reached GPU/window initialization despite invalid asset." }
    } else {
        $smoke = [regex]::Match($text, '(?m)^event=smoke_pass frames=([0-9]{1,9}) resize=800x450 zero_size_guard=true\r?$')
        if ($res.ExitCode -ne 0 -or -not $smoke.Success -or [int]$smoke.Groups[1].Value -lt 8) {
            throw "$Name failed: exit $($res.ExitCode); at least eight presented frames, resize and zero-size guard required."
        }
        if ($Backend -ne 'auto' -and $text -notmatch ('(?m)^GPU:[^\r\n]*, backend=' + $Backend + ',')) {
            throw "$Name did not report the requested backend $Backend."
        }
    }
    Add-MatrixResult $Name "relocated foreign-CWD $Name" "exit=$($res.ExitCode), cwd=empty" 'PASS'
    return $res
}

function Test-ReadOnlyInstallMatrix([bool]$SupportsMigrate) {
    if ($onLinux) {
        Add-MatrixResult 'ro-install-acl' 'NTFS ACL read-only install verification' 'Windows-only NTFS ACL check skipped on Linux' 'LIMITED'
        return
    }
    $script:roCopy = Join-Path $run 'readonly install'
    $null = New-Item -ItemType Directory -Path $script:roCopy
    Copy-PackageTree $package $script:roCopy
    $before = Get-TreeSnapshot $script:roCopy
    $sidObj = [Security.Principal.WindowsIdentity]::GetCurrent().User
    $script:roAclSid = $sidObj.Value
    foreach ($item in Get-ChildItem -LiteralPath $script:roCopy -Recurse -File -Force) {
        $item.Attributes = $item.Attributes -bor [IO.FileAttributes]::ReadOnly
    }
    try {
        # Apply inheritable Deny-Write ACE on the isolated temp folder itself;
        # keeps ReadAndExecute and ChangePermissions intact so cleanup always works.
        $rights = [Security.AccessControl.FileSystemRights]::Write -bor
            [Security.AccessControl.FileSystemRights]::DeleteSubdirectoriesAndFiles -bor
            [Security.AccessControl.FileSystemRights]::Delete
        $inherit = [Security.AccessControl.InheritanceFlags]::ContainerInherit -bor
            [Security.AccessControl.InheritanceFlags]::ObjectInherit
        $rule = [Security.AccessControl.FileSystemAccessRule]::new(
            $sidObj,
            $rights,
            $inherit,
            [Security.AccessControl.PropagationFlags]::None,
            [Security.AccessControl.AccessControlType]::Deny
        )
        $acl = [IO.Directory]::GetAccessControl($script:roCopy)
        $acl.AddAccessRule($rule)
        [IO.Directory]::SetAccessControl($script:roCopy, $acl)
        $script:roAclApplied = $true
    } catch {
        Add-MatrixResult 'ro-install-acl' 'Apply NTFS deny-write ACL on isolated temp install copy' "SetAccessControl failed: $($_.Exception.Message)" 'LIMITED'
        return
    }
    # Confirm NTFS ACL genuinely blocks creating a file inside the directory.
    $probe = Join-Path $script:roCopy '.__write_probe'
    $probeBlocked = $false
    try {
        [IO.File]::WriteAllText($probe, 'probe')
    } catch {
        $probeBlocked = $true
    }
    if (-not $probeBlocked) {
        Remove-Item -LiteralPath $probe -Force -ErrorAction SilentlyContinue
        Add-MatrixResult 'ro-install-acl' 'NTFS ACL blocks file creation in install copy' 'Probe write unexpectedly succeeded' 'FAIL'
        return
    }
    Add-MatrixResult 'ro-install-acl' 'NTFS ACL blocks file creation in install copy' 'Write denied by OS (probe blocked)' 'PASS'

    $roExe = Join-Path $script:roCopy $executable
    $roHelp = Invoke-PlayerRun $roExe @('--help') 'ro-help'
    if ($roHelp.ExitCode -eq 0 -and $roHelp.Stdout -match 'luxury-player') {
        Assert-NoPanicText $roHelp.Combined 'ro-help'
        Assert-ForeignCwdClean 'ro-help'
        Add-MatrixResult 'ro-help' 'exit 0, no writes to RO install or CWD' "exit=$($roHelp.ExitCode)" 'PASS'
    } else {
        Add-MatrixResult 'ro-help' 'exit 0, no writes to RO install or CWD' "exit=$($roHelp.ExitCode)" 'FAIL'
    }

    if ($hasCollect) {
        $roProj = Join-Path $script:roCopy 'samples/collect-project'
        $roVal = Invoke-PlayerRun $roExe @('--validate-project', $roProj) 'ro-validate-collect'
        Assert-NoPanicText $roVal.Combined 'ro-validate-collect'
        Assert-ForeignCwdClean 'ro-validate-collect'
        if ($roVal.ExitCode -eq 0 -and $roVal.Stdout -match 'event=project_valid') {
            Add-MatrixResult 'ro-validate-collect' 'exit 0, event=project_valid' "exit=$($roVal.ExitCode)" 'PASS'
        } else {
            Add-MatrixResult 'ro-validate-collect' 'exit 0, event=project_valid' "exit=$($roVal.ExitCode) err=$($roVal.Stderr.Trim())" 'FAIL'
        }
        $roSim = Invoke-PlayerRun $roExe @('--simulate-game', '--project', $roProj) 'ro-sim-collect'
        Assert-NoPanicText $roSim.Combined 'ro-sim-collect'
        Assert-ForeignCwdClean 'ro-sim-collect'
        if ($roSim.ExitCode -eq 0 -and $roSim.Stdout -match 'status=won') {
            Add-MatrixResult 'ro-sim-collect' 'exit 0, status=won' "exit=$($roSim.ExitCode)" 'PASS'
        } else {
            Add-MatrixResult 'ro-sim-collect' 'exit 0, status=won' "exit=$($roSim.ExitCode) err=$($roSim.Stderr.Trim())" 'FAIL'
        }
    }

    if ($hasWalk3D) {
        $roProj = Join-Path $script:roCopy 'samples/gltf-walk-project'
        $roVal = Invoke-PlayerRun $roExe @('--validate-project', $roProj) 'ro-validate-walk3d'
        Assert-NoPanicText $roVal.Combined 'ro-validate-walk3d'
        Assert-ForeignCwdClean 'ro-validate-walk3d'
        if ($roVal.ExitCode -eq 0 -and $roVal.Stdout -match 'event=project_valid') {
            Add-MatrixResult 'ro-validate-walk3d' 'exit 0, event=project_valid' "exit=$($roVal.ExitCode)" 'PASS'
        } else {
            Add-MatrixResult 'ro-validate-walk3d' 'exit 0, event=project_valid' "exit=$($roVal.ExitCode) err=$($roVal.Stderr.Trim())" 'FAIL'
        }
        $roSim = Invoke-PlayerRun $roExe @('--simulate-game3d', '--project', $roProj) 'ro-sim-walk3d'
        Assert-NoPanicText $roSim.Combined 'ro-sim-walk3d'
        Assert-ForeignCwdClean 'ro-sim-walk3d'
        if ($roSim.ExitCode -eq 0 -and $roSim.Stdout -match 'status=won') {
            Add-MatrixResult 'ro-sim-walk3d' 'exit 0, status=won' "exit=$($roSim.ExitCode)" 'PASS'
        } else {
            Add-MatrixResult 'ro-sim-walk3d' 'exit 0, status=won' "exit=$($roSim.ExitCode) err=$($roSim.Stderr.Trim())" 'FAIL'
        }
        if ($SupportsMigrate) {
            $roMig = Invoke-PlayerRun $roExe @('--migrate-project', '--project', $roProj) 'ro-migrate-refuse'
            Assert-NoPanicText $roMig.Combined 'ro-migrate-refuse'
            Assert-ForeignCwdClean 'ro-migrate-refuse'
            if ($roMig.ExitCode -ne 0 -and -not (Test-Path -LiteralPath (Join-Path $roProj 'main.scene.json.bak'))) {
                Add-MatrixResult 'ro-migrate-refuse' 'exit != 0 without panic or .bak in RO install' "exit=$($roMig.ExitCode) err=$($roMig.Stderr.Trim())" 'PASS'
            } else {
                Add-MatrixResult 'ro-migrate-refuse' 'exit != 0 without panic or .bak in RO install' "exit=$($roMig.ExitCode) err=$($roMig.Stderr.Trim())" 'FAIL'
            }
        } else {
            Add-MatrixResult 'ro-migrate-refuse' 'exit != 0 without panic or .bak in RO install' 'Packaged binary predates --migrate-project' 'LIMITED'
        }
    }

    if (-not $Headless) {
        $roGpuArgs = @('--smoke', '--backend', $Backend.ToLowerInvariant())
        if ($hasWalk3D) { $roGpuArgs += @('--project', (Join-Path $script:roCopy 'samples/gltf-walk-project')) }
        if ($NoAudio -and $hasWalk3D) { $roGpuArgs += '--no-audio' }
        $roGpu = Invoke-PlayerRun $roExe $roGpuArgs 'ro-native-smoke'
        Assert-NoPanicText $roGpu.Combined 'ro-native-smoke'
        Assert-ForeignCwdClean 'ro-native-smoke'
        if ($roGpu.ExitCode -eq 0 -and $roGpu.Combined -match '(?m)^event=smoke_pass frames=([0-9]{1,9}) resize=800x450 zero_size_guard=true\r?$') {
            Add-MatrixResult 'ro-native-smoke' 'exit 0, smoke_pass >= 8 frames from RO install' "exit=$($roGpu.ExitCode)" 'PASS'
        } else {
            Add-MatrixResult 'ro-native-smoke' 'exit 0, smoke_pass >= 8 frames from RO install' "exit=$($roGpu.ExitCode) err=$($roGpu.Stderr.Trim())" 'FAIL'
        }
    }

    $after = Get-TreeSnapshot $script:roCopy
    Assert-TreeSnapshotEqual $before $after 'Read-only install copy'
    Add-MatrixResult 'ro-integrity-after' 'Identical file set and SHA-256 after RO runs' "$($after.Count) files unchanged" 'PASS'
}

function Test-FaultProjectMatrix {
    $sampleRel = if ($hasWalk3D) { 'samples/gltf-walk-project' } elseif ($hasCollect) { 'samples/collect-project' } else { $null }
    if (-not $sampleRel) {
        Add-MatrixResult 'fault-project-matrix' 'Missing/corrupt/future project checks' 'No sample project included in package' 'LIMITED'
        return
    }
    $exe = Join-Path $copy $executable
    $sourceProj = Join-Path $copy $sampleRel
    $missingAssetRel = if ($hasWalk3D) { 'assets/walk.gltf' } else { 'checker.png' }
    $missingAssetLeaf = [IO.Path]::GetFileName($missingAssetRel)

    # 1. Missing required project asset
    $missDir = Join-Path $run 'fault-missing-asset'
    Copy-Item -LiteralPath $sourceProj -Destination $missDir -Recurse
    Remove-Item -LiteralPath (Join-Path $missDir $missingAssetRel) -Force
    $missBefore = Get-TreeSnapshot $missDir
    $missRes = Invoke-PlayerRun $exe @('--validate-project', $missDir) 'fault-missing-asset'
    Assert-NoPanicText $missRes.Combined 'fault-missing-asset'
    Assert-ForeignCwdClean 'fault-missing-asset'
    Assert-TreeSnapshotEqual $missBefore (Get-TreeSnapshot $missDir) 'fault-missing-asset'
    $missErr = $missRes.Combined.Trim()
    if ($missRes.ExitCode -ne 0 -and $missRes.Combined -match [regex]::Escape($missingAssetLeaf) -and $missRes.Combined -notmatch 'GPU:|event=window_ready|event=smoke_pass') {
        Add-MatrixResult 'fault-missing-asset' "exit != 0, diagnostic mentions $missingAssetLeaf" "exit=$($missRes.ExitCode): $missErr" 'PASS'
    } else {
        Add-MatrixResult 'fault-missing-asset' "exit != 0, diagnostic mentions $missingAssetLeaf" "exit=$($missRes.ExitCode): $missErr" 'FAIL'
    }

    # 2. Corrupt manifest JSON
    $badDir = Join-Path $run 'fault-corrupt-manifest'
    Copy-Item -LiteralPath $sourceProj -Destination $badDir -Recurse
    $badManifestPath = Join-Path $badDir 'luxury.project.json'
    [IO.File]::WriteAllText($badManifestPath, '{not-valid-json', [Text.UTF8Encoding]::new($false))
    $badBefore = Get-TreeSnapshot $badDir
    $badRes = Invoke-PlayerRun $exe @('--validate-project', $badDir) 'fault-corrupt-manifest'
    Assert-NoPanicText $badRes.Combined 'fault-corrupt-manifest'
    Assert-ForeignCwdClean 'fault-corrupt-manifest'
    Assert-TreeSnapshotEqual $badBefore (Get-TreeSnapshot $badDir) 'fault-corrupt-manifest'
    $badErr = $badRes.Combined.Trim()
    if ($badRes.ExitCode -ne 0 -and $badRes.Combined -match '(?i)luxury\.project\.json|json|expected|invalid|parse' -and $badRes.Combined -notmatch 'GPU:|event=window_ready|event=smoke_pass') {
        Add-MatrixResult 'fault-corrupt-manifest' 'exit != 0, contextual parse error, no writes' "exit=$($badRes.ExitCode): $badErr" 'PASS'
    } else {
        Add-MatrixResult 'fault-corrupt-manifest' 'exit != 0, contextual parse error, no writes' "exit=$($badRes.ExitCode): $badErr" 'FAIL'
    }

    # 3. Future schema_version = 99 refusal
    $futDir = Join-Path $run 'fault-future-schema'
    Copy-Item -LiteralPath $sourceProj -Destination $futDir -Recurse
    $futScenePath = Join-Path $futDir 'main.scene.json'
    $rawScene = [IO.File]::ReadAllText($futScenePath)
    $futScene = [regex]::Replace($rawScene, '"schema_version"\s*:\s*[0-9]+', '"schema_version": 99', 1)
    if ($futScene -notmatch '"schema_version": 99') { throw 'Failed to inject future schema_version 99.' }
    [IO.File]::WriteAllText($futScenePath, $futScene, [Text.UTF8Encoding]::new($false))
    $futBefore = Get-TreeSnapshot $futDir
    $futRes = Invoke-PlayerRun $exe @('--validate-project', $futDir) 'fault-future-schema'
    Assert-NoPanicText $futRes.Combined 'fault-future-schema'
    Assert-ForeignCwdClean 'fault-future-schema'
    Assert-TreeSnapshotEqual $futBefore (Get-TreeSnapshot $futDir) 'fault-future-schema'
    $futErr = $futRes.Combined.Trim()
    if ($futRes.ExitCode -ne 0 -and $futRes.Combined -match '(?i)schema_version|unsupported' -and $futRes.Combined -notmatch 'GPU:|event=window_ready|event=smoke_pass') {
        Add-MatrixResult 'fault-future-schema' 'exit != 0, Unsupported schema_version, untouched' "exit=$($futRes.ExitCode): $futErr" 'PASS'
    } else {
        Add-MatrixResult 'fault-future-schema' 'exit != 0, Unsupported schema_version, untouched' "exit=$($futRes.ExitCode): $futErr" 'FAIL'
    }
}

function Test-BundledCompanionBinaries {
    if ($seen.ContainsKey($editorExecutable)) {
        $editorExe = Join-Path $copy $editorExecutable
        $edHelp = Invoke-PlayerRun $editorExe @('--help') 'editor-help'
        Assert-NoPanicText $edHelp.Combined 'editor-help'
        Assert-ForeignCwdClean 'editor-help'
        if ($edHelp.ExitCode -eq 0 -and $edHelp.Stdout -match 'luxury-editor' -and $edHelp.Stdout -match '--headless-check') {
            Add-MatrixResult 'editor-help' 'exit 0, prints USAGE, cwd=empty' "exit=$($edHelp.ExitCode)" 'PASS'
        } else {
            Add-MatrixResult 'editor-help' 'exit 0, prints USAGE, cwd=empty' "exit=$($edHelp.ExitCode) err=$($edHelp.Stderr.Trim())" 'FAIL'
        }
        if (-not $Headless -and $hasWalk3D) {
            # Separate writable project copy because ProjectOwner creates .luxury-owner.lock.
            $edProj = Join-Path $run 'editor-smoke-project'
            Copy-Item -LiteralPath (Join-Path $copy 'samples/gltf-walk-project') -Destination $edProj -Recurse
            $edSmoke = Invoke-PlayerRun $editorExe @('--project', $edProj, '--backend', $Backend.ToLowerInvariant(), '--smoke') 'editor-native-smoke'
            Assert-NoPanicText $edSmoke.Combined 'editor-native-smoke'
            Assert-ForeignCwdClean 'editor-native-smoke'
            $smMatch = [regex]::Match($edSmoke.Combined, '(?m)^event=editor_smoke_pass frames=([0-9]{1,9})\r?$')
            $backendOk = ($Backend -eq 'auto') -or ($edSmoke.Combined -match ('(?m)^GPU:[^\r\n]*, backend=' + $Backend + ','))
            if ($edSmoke.ExitCode -eq 0 -and $smMatch.Success -and [int]$smMatch.Groups[1].Value -ge 1 -and $backendOk) {
                Add-MatrixResult 'editor-native-smoke' "exit 0, editor_smoke_pass ($Backend), cwd=empty" "exit=$($edSmoke.ExitCode) frames=$($smMatch.Groups[1].Value)" 'PASS'
            } else {
                Add-MatrixResult 'editor-native-smoke' "exit 0, editor_smoke_pass ($Backend), cwd=empty" "exit=$($edSmoke.ExitCode) err=$($edSmoke.Stderr.Trim())" 'FAIL'
            }
        }
    } else {
        Add-MatrixResult 'editor-companion' 'Optional bundled luxury-editor check' 'luxury-editor not included in package' 'LIMITED'
    }

    if ($seen.ContainsKey($serverExecutable)) {
        $serverExe = Join-Path $copy $serverExecutable
        $srvSmoke = Invoke-PlayerRun $serverExe @('--bind', '127.0.0.1:0', '--smoke-ticks', '20') 'server-smoke-loopback'
        Assert-NoPanicText $srvSmoke.Combined 'server-smoke-loopback'
        Assert-ForeignCwdClean 'server-smoke-loopback'
        if ($srvSmoke.ExitCode -eq 0 -and $srvSmoke.Stdout -match 'luxury-server headless smoke complete: ticks=20 clients=0') {
            Add-MatrixResult 'server-smoke-loopback' 'exit 0, 20 ticks on 127.0.0.1:0, cwd=empty' "exit=$($srvSmoke.ExitCode)" 'PASS'
        } else {
            Add-MatrixResult 'server-smoke-loopback' 'exit 0, 20 ticks on 127.0.0.1:0, cwd=empty' "exit=$($srvSmoke.ExitCode) err=$($srvSmoke.Stderr.Trim())" 'FAIL'
        }
        $srvBad = Invoke-PlayerRun $serverExe @('--bad-flag') 'server-bad-flag'
        Assert-NoPanicText $srvBad.Combined 'server-bad-flag'
        Assert-ForeignCwdClean 'server-bad-flag'
        if ($srvBad.ExitCode -ne 0 -and $srvBad.Stderr -match 'unknown flag: --bad-flag') {
            Add-MatrixResult 'server-bad-flag' 'exit != 0, unknown flag diagnostic, cwd=empty' "exit=$($srvBad.ExitCode)" 'PASS'
        } else {
            Add-MatrixResult 'server-bad-flag' 'exit != 0, unknown flag diagnostic, cwd=empty' "exit=$($srvBad.ExitCode) err=$($srvBad.Stderr.Trim())" 'FAIL'
        }
    } else {
        Add-MatrixResult 'server-companion' 'Optional bundled luxury-server check' 'luxury-server not included in package' 'LIMITED'
    }
}

$asset = [IO.Path]::GetFullPath((Join-Path $copy 'assets/clear-color.txt'))
$backup = [IO.Path]::GetFullPath((Join-Path $copy 'assets/clear-color.saved'))
# Only these exact files inside our newly created copy may be moved/modified.
$copyPrefix = $copy + $separator
if (-not $asset.StartsWith($copyPrefix, $comparison) -or -not $backup.StartsWith($copyPrefix, $comparison) -or
    (Test-Path -LiteralPath $backup)) { throw 'Unsafe temporary asset mutation path.' }
$original = [IO.File]::ReadAllBytes($asset)
if ($original.Length -gt 256) { throw 'Packaged asset exceeds its 256-byte budget.' }
$passedCases = 0
$supportsMigrate = $false
try {
    if ($Headless) {
        $helpRes = Invoke-Case 'help' ''
        $supportsMigrate = $helpRes.Stdout -match '--migrate-project'
        $passedCases++
        if ($hasCollect) {
            $null = Invoke-Case 'collect' ''
            foreach ($entry in $manifest.files | Where-Object { $_.path -cin $collectFiles }) {
                $path = Join-Path $copy $entry.path
                Assert-Unlinked $path
                if ($onLinux) { $null = Get-LinuxRegularFileMode $path }
                if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() -cne $entry.sha256) {
                    throw "Collect simulation changed $($entry.path)."
                }
            }
            $passedCases++
        }
        if ($hasWalk3D) {
            $null = Invoke-Case 'walk3d' ''
            foreach ($entry in $manifest.files | Where-Object { $_.path -cin $walk3dFiles }) {
                $path = Join-Path $copy $entry.path
                Assert-Unlinked $path
                if ($onLinux) { $null = Get-LinuxRegularFileMode $path }
                if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() -cne $entry.sha256) {
                    throw "Walk3D simulation changed $($entry.path)."
                }
            }
            $passedCases++
        }
    } else {
        $helpRes = Invoke-PlayerRun (Join-Path $copy $executable) @('--help') 'help-probe'
        $supportsMigrate = $helpRes.Stdout -match '--migrate-project'
        $null = Invoke-Case 'valid' ''
        if ($NativeCollect) { $null = Invoke-Case 'collect-native' '' }
        if ($NativeWalk3D) { $null = Invoke-Case 'walk3d-native' '' }
        Move-Item -LiteralPath $asset -Destination $backup
        try { $null = Invoke-Case 'missing' 'Cannot open presentation asset' }
        finally { Move-Item -LiteralPath $backup -Destination $asset }
        [IO.File]::WriteAllText($asset, 'invalid-version', [Text.UTF8Encoding]::new($false))
        try { $null = Invoke-Case 'corrupt' 'Unsupported presentation asset version' }
        finally { [IO.File]::WriteAllBytes($asset, $original) }
        [IO.File]::WriteAllBytes($asset, (New-Object byte[] 257))
        try { $null = Invoke-Case 'oversized' 'Asset exceeds 256 bytes' }
        finally { [IO.File]::WriteAllBytes($asset, $original) }
        $passedCases = 4
        if ($NativeCollect) { $passedCases++ }
        if ($NativeWalk3D) { $passedCases++ }
    }

    Test-ReadOnlyInstallMatrix $supportsMigrate
    Test-FaultProjectMatrix
    Test-BundledCompanionBinaries

    Write-Host ''
    Write-Host '=== M8.2 Package Matrix Summary ==='
    $matrixResults | Format-Table -AutoSize | Out-Host
} finally {
    Remove-ReadOnlyAclIfSet
    $leaked = @()
    foreach ($ownedPid in $spawnedPids) {
        if (Get-Process -Id $ownedPid -ErrorAction SilentlyContinue) { $leaked += $ownedPid }
    }
    if ($leaked.Count -gt 0) {
        Write-Warning "Owned player process(es) still running: $($leaked -join ', ')"
    }
    $total = (Get-ChildItem -LiteralPath $run -Recurse -File -Force -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum).Sum
    if ($KeepArtifacts) {
        Write-Host "Retained bytes=$total directory=$run (package <=512 MiB, logs <=8 MiB)."
    } else {
        try {
            Remove-Item -LiteralPath $run -Recurse -Force
            Write-Host "Cleaned temp workspace ($total bytes): $run"
        } catch {
            Write-Warning "Failed to clean temp workspace $run : $($_.Exception.Message)"
        }
    }
}
if ($failedCases -gt 0) {
    throw "M8.2 package matrix failed: $failedCases failed, $limitedCases limited."
}
[pscustomobject]@{
    TestDirectory = $run
    PackageDirectory = $copy
    PassedCases = $passedCases
    FailedCases = $failedCases
    LimitedCases = $limitedCases
    Results = $matrixResults
}
