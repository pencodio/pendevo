# Helps the check of docs\guide\features.md (roadmap step 23.8). Run it from anywhere:
#   powershell -ExecutionPolicy Bypass -File scripts\guide-coverage.ps1 [-Show 40]
# Every line of features.md ends with an arrow and a target, "page.md#section". For each such
# unit the script takes the "quoted messages", the `code` and the **bold names** of the unit and
# looks for each of them in the target section. A unit whose words are mostly missing from its
# section only mentions the feature in passing (or the target is the wrong section). The script
# lists the weakest units first: they are read by hand. It also lists units with no target.
# It does not change anything. The exit code is 0.
param([int]$Show = 40)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$guide = Join-Path $root "docs\guide"
$arrow = [string][char]0x2192

# Makes text comparable: lower case, plain quotes and dashes, no Markdown marks.
function Get-Plain([string]$text) {
    $t = $text.ToLowerInvariant()
    $t = $t.Replace([string][char]0x2019, "'").Replace([string][char]0x2018, "'")
    $t = $t.Replace([string][char]0x201C, '"').Replace([string][char]0x201D, '"')
    $t = $t.Replace([string][char]0x2013, '-').Replace([string][char]0x2014, '-')
    $t = $t.Replace([string][char]0x2026, '...').Replace([string][char]0x203A, '>').Replace([string][char]0x2192, '>')
    $t = $t.Replace('`', '').Replace('*', '').Replace('\_', '_')
    return ([regex]::Replace($t, '\s+', ' '))
}

$sectionCache = @{}
# Returns the plain text of the section of a page that an anchor names.
function Get-Section([string]$page, [string]$anchor) {
    $key = "$page#$anchor"
    if ($sectionCache.ContainsKey($key)) { return $sectionCache[$key] }
    $lines = @(Get-Content -LiteralPath (Join-Path $guide $page) -Encoding UTF8)
    $start = -1
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -match ('<a\s+id="' + [regex]::Escape($anchor) + '"')) { $start = $i; break }
    }
    $level = 0
    $headingAt = -1
    if ($start -ge 0) {
        # An id on the line after a heading belongs to that heading.
        for ($b = $start; $b -ge [Math]::Max(0, $start - 2); $b--) {
            if ($lines[$b] -match '^(#{1,6})\s') { $level = $Matches[1].Length; $headingAt = $b; $start = $b; break }
        }
    }
    if ($start -ge 0 -and $headingAt -lt 0) {
        for ($j = $start; $j -le [Math]::Min($start + 2, $lines.Count - 1); $j++) {
            if ($lines[$j] -match '^(#{1,6})\s') { $level = $Matches[1].Length; $headingAt = $j; break }
        }
    }
    if ($start -lt 0) {
        # A heading's own slug.
        for ($i = 0; $i -lt $lines.Count; $i++) {
            if ($lines[$i] -match '^(#{1,6})\s+(.*?)\s*$') {
                $slug = [regex]::Replace(([regex]::Replace($Matches[2], '[`*]', '')).ToLowerInvariant(), '[^\p{L}\p{N}\s_-]', '') -replace '\s', '-'
                if ($slug -eq $anchor) { $start = $i; $level = $Matches[1].Length; $headingAt = $i; break }
            }
        }
    }
    if ($start -lt 0) { $sectionCache[$key] = ""; return "" }
    $end = $lines.Count
    for ($k = $start + 1; $k -lt $lines.Count; $k++) {
        if ($k -eq $headingAt) { continue }
        if ($lines[$k] -match '^(#{1,6})\s') {
            $l = $Matches[1].Length
            if ($level -eq 0 -or $l -le $level) { $end = $k; break }
        }
        if ($level -eq 0 -and $lines[$k] -match '^<a\s+id="') { $end = $k; break }
    }
    $text = Get-Plain (($lines[$start..($end - 1)]) -join "`n")
    $sectionCache[$key] = $text
    return $text
}

# Splits a token at placeholders and keeps the literal chunks that are long enough to test.
function Get-Chunks([string]$token) {
    $plain = Get-Plain $token
    $parts = [regex]::Split($plain, '\{[^}]*\}|\.\.\.|<[^>]*>|\$\w+')
    $chunks = @()
    foreach ($p in $parts) {
        $p = $p.Trim(" .,;:!?""'()")
        if ($p.Length -ge 6) { $chunks += $p }
    }
    return $chunks
}

$units = New-Object System.Collections.Generic.List[object]
$buffer = New-Object System.Collections.Generic.List[string]
$startLine = 0
$number = 0
$inPart = $false
foreach ($line in Get-Content -LiteralPath (Join-Path $guide "features.md") -Encoding UTF8) {
    $number += 1
    if ($line -match '^# Part 1') { $inPart = $true }
    if (-not $inPart) { continue }
    if ($line -match '^#{1,3}\s' -or $line -eq '---') {
        if ($buffer.Count -gt 0) { $units.Add(@{ Line = $startLine; Text = ($buffer -join "`n"); Target = $null }); $buffer.Clear() }
        continue
    }
    if ([string]::IsNullOrWhiteSpace($line)) { continue }
    if ($buffer.Count -eq 0) { $startLine = $number }
    # A new rule block or bullet that follows text without a target closes that text as an unit without target.
    $buffer.Add($line)
    $m = [regex]::Match($line, "$arrow\s*([a-z0-9-]+\.md)#([a-z0-9-]+)\s*$")
    if ($m.Success) {
        $units.Add(@{ Line = $startLine; Text = ($buffer -join "`n"); Target = @($m.Groups[1].Value, $m.Groups[2].Value) })
        $buffer.Clear()
    }
}
if ($buffer.Count -gt 0) { $units.Add(@{ Line = $startLine; Text = ($buffer -join "`n"); Target = $null }) }

$results = New-Object System.Collections.Generic.List[object]
$noTarget = New-Object System.Collections.Generic.List[string]
foreach ($unit in $units) {
    if ($null -eq $unit.Target) { $noTarget.Add("features.md:$($unit.Line): " + $unit.Text.Substring(0, [Math]::Min(110, $unit.Text.Length)).Replace("`n", ' / ')); continue }
    $text = $unit.Text
    $text = [regex]::Replace($text, "$arrow\s*[a-z0-9-]+\.md#[a-z0-9-]+\s*$", '')
    $text = [regex]::Replace($text, '\[[^\]]*\]', ' ')
    $tokens = New-Object System.Collections.Generic.List[string]
    foreach ($m in [regex]::Matches($text, '"([^"]{4,})"')) { $tokens.Add($m.Groups[1].Value) }
    foreach ($m in [regex]::Matches($text, '`([^`]{3,})`')) { $tokens.Add($m.Groups[1].Value) }
    foreach ($m in [regex]::Matches($text, '\*\*([^*]{4,})\*\*')) { $tokens.Add($m.Groups[1].Value) }
    $section = Get-Section $unit.Target[0] $unit.Target[1]
    $total = 0
    $missing = New-Object System.Collections.Generic.List[string]
    foreach ($token in $tokens) {
        foreach ($chunk in (Get-Chunks $token)) {
            $total += 1
            if (-not $section.Contains($chunk)) { $missing.Add($chunk) }
        }
    }
    $ratio = 1.0
    if ($total -gt 0) { $ratio = ($total - $missing.Count) / $total }
    $results.Add([pscustomobject]@{
        Line = $unit.Line; Target = "$($unit.Target[0])#$($unit.Target[1])"; Total = $total
        Missing = $missing.Count; Ratio = [Math]::Round($ratio, 2); Words = ($missing | Select-Object -First 5) -join ' | '; SectionLength = $section.Length
    })
}

Write-Output "Units with a target: $($results.Count). Units without a target: $($noTarget.Count)."
$empty = @($results | Where-Object { $_.SectionLength -eq 0 })
Write-Output "Targets whose section was not found: $($empty.Count)"
foreach ($r in $empty) { Write-Output "  features.md:$($r.Line) -> $($r.Target)" }
Write-Output "Units without a target:"
foreach ($n in $noTarget) { Write-Output "  $n" }
Write-Output "Weakest units (words found in the target section / words tested), worst first:"
$weak = @($results | Where-Object { $_.Total -gt 0 -and $_.Missing -gt 0 } | Sort-Object Ratio, @{ Expression = 'Missing'; Descending = $true } | Select-Object -First $Show)
foreach ($r in $weak) { Write-Output ("  features.md:{0} -> {1}  {2}/{3} missing; e.g. {4}" -f $r.Line, $r.Target, $r.Missing, $r.Total, $r.Words) }

# ---- Part 2 (rules): every rule block's quoted messages must appear somewhere in the guide ----
$allText = ""
foreach ($page in Get-ChildItem $guide -Filter *.md) {
    if ($page.Name -eq "features.md") { continue }
    $allText += "`n" + (Get-Plain (Get-Content -LiteralPath $page.FullName -Raw -Encoding UTF8))
}
$all = Get-Content -LiteralPath (Join-Path $guide "features.md") -Encoding UTF8
$partTwo = -1; $partThree = -1
for ($i = 0; $i -lt $all.Count; $i++) {
    if ($all[$i] -match '^# Part 2') { $partTwo = $i }
    if ($all[$i] -match '^# Part 3') { $partThree = $i }
}
$blocks = New-Object System.Collections.Generic.List[object]
$current = $null
for ($i = $partTwo; $i -lt $partThree; $i++) {
    $line = $all[$i]
    if ($line -match '^(?:- )?\*\*([A-Z]\d+)\.') {
        if ($current) { $blocks.Add($current) }
        $current = @{ Id = $Matches[1]; Line = $i + 1; Text = $line }
    } elseif ($line -match '^#{1,3}\s' -or $line -eq '---') {
        if ($current) { $blocks.Add($current) }
        $current = $null
    } elseif ($current) { $current.Text += "`n" + $line }
}
if ($current) { $blocks.Add($current) }
Write-Output ""
Write-Output "Rule blocks: $($blocks.Count). Words of their messages not found anywhere in the guide:"
foreach ($block in $blocks) {
    $text = [regex]::Replace($block.Text, '\[[^\]]*\]', ' ')
    $tokens = New-Object System.Collections.Generic.List[string]
    foreach ($m in [regex]::Matches($text, '"([^"]{6,})"')) { $tokens.Add($m.Groups[1].Value) }
    $missing = New-Object System.Collections.Generic.List[string]
    $total = 0
    foreach ($token in $tokens) {
        foreach ($chunk in (Get-Chunks $token)) {
            $total += 1
            if (-not $allText.Contains($chunk)) { $missing.Add($chunk) }
        }
    }
    if ($missing.Count -gt 0) {
        Write-Output ("  features.md:{0} {1}: {2}/{3} missing; e.g. {4}" -f $block.Line, $block.Id, $missing.Count, $total, (($missing | Select-Object -First 3) -join ' | '))
    }
}

# ---- Part 3 (words): every word must be in the glossary of README.md ----
$glossary = Get-Plain (Get-Content -LiteralPath (Join-Path $guide "README.md") -Raw -Encoding UTF8)
Write-Output ""
Write-Output "Words of Part 3 that are not in the glossary:"
for ($i = $partThree; $i -lt $all.Count; $i++) {
    if ($all[$i] -match '^# Part') { if ($i -gt $partThree) { break } }
    foreach ($m in [regex]::Matches($all[$i], '^\- \*\*([^*]+)\*\*')) {
        foreach ($name in ($m.Groups[1].Value -split ' / ')) {
            $n = (Get-Plain $name).Trim(' :.')
            $n = [regex]::Replace($n, '\s*\(.*\)$', '')
            if ($n.Length -gt 1 -and -not $glossary.Contains($n)) { Write-Output "  features.md:$($i + 1): $name" }
        }
    }
}
