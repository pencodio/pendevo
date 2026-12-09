# Checks the user guide (roadmap step 23.8). Run it from anywhere:
#   powershell -ExecutionPolicy Bypass -File scripts\guide-check.ps1
# It looks at README.md and docs\guide\*.md and fails (exit code 1) when:
#   1. a relative link or image does not point at a file, or its #anchor is not in the target;
#   2. a picture in docs\guide\images is used by no page, or a page uses a picture that is missing;
#   3. an entry of scripts\guide-screenshots.ps1 has no picture, or a picture has no entry;
#   4. a line of docs\guide\features.md points at a page or section that does not exist.
# It cannot judge whether a section really explains a feature: that is read by hand.
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $root

$guide = Join-Path $root "docs\guide"
$pages = @(Get-Item (Join-Path $root "README.md")) + @(Get-ChildItem $guide -Filter *.md)
$problems = New-Object System.Collections.Generic.List[string]
$anchorCache = @{}

# Returns the anchors of a Markdown file: explicit ids and GitHub-style heading slugs.
function Get-Anchors([string]$path) {
    if ($anchorCache.ContainsKey($path)) { return $anchorCache[$path] }
    $set = New-Object System.Collections.Generic.HashSet[string]
    $inFence = $false
    $seen = @{}
    foreach ($line in Get-Content -LiteralPath $path -Encoding UTF8) {
        if ($line -match '^\s*```') { $inFence = -not $inFence; continue }
        if ($inFence) { continue }
        foreach ($m in [regex]::Matches($line, '<a\s+id="([^"]+)"')) { [void]$set.Add($m.Groups[1].Value) }
        if ($line -match '^(#{1,6})\s+(.*?)\s*#*\s*$') {
            $text = $Matches[2]
            $text = [regex]::Replace($text, '<[^>]+>', '')
            $text = [regex]::Replace($text, '\[([^\]]*)\]\([^)]*\)', '$1')
            $text = $text.Replace('`', '').Replace('*', '')
            $slug = $text.ToLowerInvariant()
            $slug = [regex]::Replace($slug, '[^\p{L}\p{N}\s_-]', '')
            $slug = $slug -replace '\s', '-'
            if ($seen.ContainsKey($slug)) { $seen[$slug] += 1; $slug = "$slug-$($seen[$slug])" } else { $seen[$slug] = 0 }
            [void]$set.Add($slug)
        }
    }
    $anchorCache[$path] = $set
    return $set
}

$usedImages = New-Object System.Collections.Generic.HashSet[string]

foreach ($page in $pages) {
    $inFence = $false
    $number = 0
    foreach ($line in Get-Content -LiteralPath $page.FullName -Encoding UTF8) {
        $number += 1
        if ($line -match '^\s*```') { $inFence = -not $inFence; continue }
        if ($inFence) { continue }
        # Code spans can hold text that looks like a link.
        $clean = [regex]::Replace($line, '`[^`]*`', '')
        foreach ($m in [regex]::Matches($clean, '\]\(([^)\s]+)(?:\s+"[^"]*")?\)')) {
            $target = $m.Groups[1].Value
            if ($target -match '^(https?:|mailto:)') { continue }
            $file = $target
            $anchor = $null
            $hash = $target.IndexOf('#')
            if ($hash -ge 0) { $file = $target.Substring(0, $hash); $anchor = $target.Substring($hash + 1) }
            if ($file -eq "") { $resolved = $page.FullName }
            else { $resolved = [System.IO.Path]::GetFullPath((Join-Path $page.DirectoryName $file)) }
            $where = "$($page.Name):$number"
            if (-not (Test-Path -LiteralPath $resolved)) { $problems.Add("$where link to a missing file: $target"); continue }
            if ($resolved -like (Join-Path $guide "images\*")) { [void]$usedImages.Add([System.IO.Path]::GetFileName($resolved)) }
            if ($anchor -and $resolved -like "*.md") {
                if (-not (Get-Anchors $resolved).Contains($anchor)) { $problems.Add("$where link to a missing anchor: $target") }
            }
        }
    }
}

# 2. Pictures.
$imageFiles = Get-ChildItem (Join-Path $guide "images") -Filter *.png
foreach ($image in $imageFiles) {
    if (-not $usedImages.Contains($image.Name)) { $problems.Add("picture used by no page: images/$($image.Name)") }
}

# 3. The screenshot script.
$screens = Get-Content (Join-Path $root "scripts\guide-screenshots.ps1") -Encoding UTF8
$names = New-Object System.Collections.Generic.List[string]
foreach ($line in $screens) {
    if ($line -match '@\{\s*Name\s*=\s*"([^"]+)"') { $names.Add($Matches[1]) }
}
foreach ($name in $names) {
    if (-not (Test-Path (Join-Path $guide "images\$name.png"))) { $problems.Add("screenshot script entry has no picture: $name") }
}
foreach ($image in $imageFiles) {
    $base = [System.IO.Path]::GetFileNameWithoutExtension($image.Name)
    if (-not $names.Contains($base)) { $problems.Add("picture has no entry in guide-screenshots.ps1: $($image.Name)") }
}

# 4. features.md: every "-> page.md#anchor" on a line must resolve.
$featuresPath = Join-Path $guide "features.md"
$arrow = [string][char]0x2192
$lineNumber = 0
$linesWithTarget = 0
foreach ($line in Get-Content -LiteralPath $featuresPath -Encoding UTF8) {
    $lineNumber += 1
    $found = [regex]::Matches($line, "(?:$arrow|->)\s*([a-z0-9-]+\.md)(?:#([a-z0-9-]+))?")
    foreach ($m in $found) {
        $linesWithTarget += 1
        $targetPath = Join-Path $guide $m.Groups[1].Value
        if (-not (Test-Path -LiteralPath $targetPath)) { $problems.Add("features.md:$lineNumber page is missing: $($m.Groups[1].Value)"); continue }
        if ($m.Groups[2].Success -and -not (Get-Anchors $targetPath).Contains($m.Groups[2].Value)) {
            $problems.Add("features.md:$lineNumber anchor is missing: $($m.Groups[1].Value)#$($m.Groups[2].Value)")
        }
    }
}

Write-Output "Pages checked: $($pages.Count). Pictures: $($imageFiles.Count). Screenshot entries: $($names.Count). features.md targets: $linesWithTarget."
if ($problems.Count -gt 0) {
    $problems | ForEach-Object { Write-Output "PROBLEM: $_" }
    Write-Output "$($problems.Count) problem(s)."
    exit 1
}
Write-Output "No problems."
