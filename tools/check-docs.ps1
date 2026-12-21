# Validate local Markdown file targets (not heading anchors) and JSON code blocks.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot
$files = @((Get-ChildItem -LiteralPath $root -Filter '*.md' -File)) +
    @((Get-ChildItem -LiteralPath (Join-Path $root 'docs') -Filter '*.md' -File -Recurse))
$links = 0
$jsonBlocks = 0
foreach ($file in $files) {
    $text = [IO.File]::ReadAllText($file.FullName)
    foreach ($match in [regex]::Matches($text, '\[[^\]]*\]\(([^)]+)\)')) {
        $destination = $match.Groups[1].Value.Trim('<', '>')
        if ($destination -match '^(https?://|mailto:|#)') { continue }
        $relative = [Uri]::UnescapeDataString(($destination -split '#', 2)[0])
        if (-not (Test-Path -LiteralPath (Join-Path $file.DirectoryName $relative))) {
            throw "Broken local link in $($file.Name): $destination"
        }
        $links++
    }
    foreach ($match in [regex]::Matches($text, '(?s)```json\s*\r?\n(.*?)```')) {
        $null = ConvertFrom-Json -InputObject $match.Groups[1].Value
        $jsonBlocks++
    }
}
Write-Host "PASS: $($files.Count) Markdown files, $links local file links, $jsonBlocks JSON examples. Anchors and remote URLs not checked."
