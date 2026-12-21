# Validate local Markdown file targets (not heading anchors), reject links to
# gitignored paths when inside a Git checkout, and parse JSON code blocks.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = [IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
$rootPrefix = $root.TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar
$files = @((Get-ChildItem -LiteralPath $root -Filter '*.md' -File)) +
    @((Get-ChildItem -LiteralPath (Join-Path $root 'docs') -Filter '*.md' -File -Recurse))
$hasGit = (Test-Path -LiteralPath (Join-Path $root '.git')) -and ($null -ne (Get-Command git -ErrorAction SilentlyContinue))
$links = 0
$jsonBlocks = 0
$repoLinkRefs = New-Object 'System.Collections.Generic.List[object]'
foreach ($file in $files) {
    $text = [IO.File]::ReadAllText($file.FullName)
    foreach ($match in [regex]::Matches($text, '\[[^\]]*\]\(([^)]+)\)')) {
        $destination = $match.Groups[1].Value.Trim('<', '>')
        if ($destination -match '^(https?://|mailto:|#)') { continue }
        $relative = [Uri]::UnescapeDataString(($destination -split '#', 2)[0])
        if (-not $relative) { continue }
        $resolved = [IO.Path]::GetFullPath((Join-Path $file.DirectoryName $relative))
        if (-not (Test-Path -LiteralPath $resolved)) {
            throw "Broken local link in $($file.Name): $destination"
        }
        if ($hasGit -and $resolved.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)) {
            $repoRel = ($resolved.Substring($rootPrefix.Length)) -replace '\\', '/'
            $repoLinkRefs.Add([pscustomobject]@{
                FileName    = $file.Name
                Destination = $destination
                RepoRel     = $repoRel
            })
        }
        $links++
    }
    foreach ($match in [regex]::Matches($text, '(?s)```json\s*\r?\n(.*?)```')) {
        $null = ConvertFrom-Json -InputObject $match.Groups[1].Value
        $jsonBlocks++
    }
}
if ($hasGit -and $repoLinkRefs.Count -gt 0) {
    $uniquePaths = @($repoLinkRefs | Select-Object -ExpandProperty RepoRel -Unique)
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = 'git'
    $psi.Arguments = 'check-ignore --stdin'
    $psi.WorkingDirectory = $root
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
    $psi.StandardErrorEncoding = [System.Text.Encoding]::UTF8
    $proc = [System.Diagnostics.Process]::Start($psi)
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    $writer = New-Object System.IO.StreamWriter($proc.StandardInput.BaseStream, $utf8NoBom)
    foreach ($p in $uniquePaths) {
        $writer.Write($p)
        $writer.Write("`n")
    }
    $writer.Flush()
    $writer.Close()
    $stdout = $proc.StandardOutput.ReadToEnd()
    $stderr = $proc.StandardError.ReadToEnd()
    $proc.WaitForExit()
    if ($proc.ExitCode -gt 1) {
        throw "git check-ignore failed ($($proc.ExitCode)): $stderr"
    }
    if ($stdout) {
        $ignoredSet = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
        foreach ($line in ($stdout -split "`r?`n")) {
            $trimmed = $line.Trim()
            if ($trimmed) { [void]$ignoredSet.Add($trimmed) }
        }
        foreach ($entry in $repoLinkRefs) {
            if ($ignoredSet.Contains($entry.RepoRel)) {
                throw "Gitignored local link in $($entry.FileName): $($entry.Destination) ($($entry.RepoRel))"
            }
        }
    }
}
Write-Host "PASS: $($files.Count) Markdown files, $links local file links, $jsonBlocks JSON examples. Anchors and remote URLs not checked."
