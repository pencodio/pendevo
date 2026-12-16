<#
.SYNOPSIS
    Updates PenDevo's catalog data files from the official sources and runs the catalog tests.

.DESCRIPTION
    The logic of the weekly catalog workflow (.github/workflows/catalog.yml, roadmap 36.7); it
    runs the same way on a PC. It builds the catalog tool (crates/catalog-tool) in release, runs
    "update --drop-dead-links" (assets/catalog.json, pecl.json, lifecycle.json, templates.json),
    checks that only assets/*.json files changed, then runs the catalog tests: PenDevo core's
    catalog:: and templates:: tests and the catalog tool's own tests (its parsers and the data
    files). Last it runs the config tests of every catalog version (Apache, Nginx, MySQL, PHP,
    Redis) with INSTA_UPDATE=unseen: a new version gets its config snapshot written, while an
    existing snapshot that no longer matches still fails the tests.

    The tool writes every file it could update even when a page could not be read; such a page
    is always reported (page_error=true, exit code 2), never hidden.

    The Markdown summary is written to -SummaryPath (the pull request or issue body). The result
    is printed as key=value lines and, with -ResultPath, appended to that file (the workflow
    passes $env:GITHUB_OUTPUT):
      changed=true|false             assets/*.json data files changed
      changed_files=<a,b>            the changed data files and the new config snapshots
      page_error=true|false          a page or source could not be read (tool exit 2)
      tool_failed=true|false         the tool stopped (exit 1) or left dead links (exit 3)
      unexpected_changes=true|false  a file other than assets/*.json changed
      tests_failed=true|false        the catalog tests failed
      summary=<path>                 the Markdown summary

.PARAMETER SummaryPath
    Where the Markdown summary goes. Default: target\catalog-tool\summary.md.

.PARAMETER ResultPath
    A file the key=value result lines are appended to (UTF-8, no BOM).

.OUTPUTS
    Exit code 0 when nothing went wrong (whether files changed or not); otherwise, by priority:
    1 the tool or this script failed, 4 a file other than assets/*.json changed, 3 the tests
    failed, 2 a page could not be read.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/update-catalog.ps1
#>
param(
    [string] $SummaryPath = '',
    [string] $ResultPath = ''
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if ($SummaryPath -eq '') {
    $SummaryPath = Join-Path $root 'target\catalog-tool\summary.md'
}
$SummaryPath = [System.IO.Path]::GetFullPath($SummaryPath)
$dataFiles = @('assets/catalog.json', 'assets/pecl.json', 'assets/lifecycle.json', 'assets/templates.json')

<#
.SYNOPSIS
    Reads the pinned toolchain from rust-toolchain.toml, as rustup names it on Windows.
.OUTPUTS
    The toolchain name, for example 1.100.1-x86_64-pc-windows-msvc.
#>
function Get-Toolchain {
    $text = Get-Content (Join-Path $root 'rust-toolchain.toml') -Raw
    if ($text -match '(?m)^channel\s*=\s*"([^"]+)"') {
        return "$($Matches[1])-x86_64-pc-windows-msvc"
    }
    throw 'No channel found in rust-toolchain.toml'
}

<#
.SYNOPSIS
    Lists the files git sees as changed or new in the repository.
.OUTPUTS
    The paths, relative to the repository with forward slashes.
#>
function Get-ChangedFiles {
    $lines = & git -c core.quotepath=off status --porcelain --untracked-files=all
    if ($LASTEXITCODE -ne 0) { throw 'git status failed' }
    $paths = @()
    foreach ($line in $lines) {
        if ($line.Length -lt 4) { continue }
        $path = $line.Substring(3)
        if ($path -match ' -> (.+)$') { $path = $Matches[1] }
        $paths += $path.Trim('"')
    }
    return $paths
}

<#
.SYNOPSIS
    Writes a text file as UTF-8 without a byte order mark.
.PARAMETER Path
    The file.
.PARAMETER Text
    The text.
.PARAMETER Append
    Adds the text to the end instead of replacing the file.
#>
function Write-Utf8 {
    param([string] $Path, [string] $Text, [switch] $Append)
    $folder = Split-Path $Path -Parent
    if ($folder -ne '' -and -not (Test-Path $folder)) {
        New-Item -ItemType Directory -Path $folder | Out-Null
    }
    $encoding = New-Object System.Text.UTF8Encoding($false)
    if ($Append) {
        [System.IO.File]::AppendAllText($Path, $Text, $encoding)
    } else {
        [System.IO.File]::WriteAllText($Path, $Text, $encoding)
    }
}

Push-Location $root
try {
    $toolchain = Get-Toolchain

    # The data files must be clean before the run, so every change after it is the tool's.
    $before = @(Get-ChangedFiles)
    $dirtyData = @($before | Where-Object { $dataFiles -contains $_ })
    if ($dirtyData.Count -gt 0) {
        Write-Host "These data files have changes of their own; commit or restore them first: $($dirtyData -join ', ')"
        exit 1
    }

    Write-Host 'Building the catalog tool (release)'
    & rustup run $toolchain cargo build --release --locked -p pendevo-catalog-tool
    if ($LASTEXITCODE -ne 0) {
        Write-Host 'The catalog tool did not build'
        exit 1
    }

    if (Test-Path $SummaryPath) { Remove-Item $SummaryPath }
    $summaryFolder = Split-Path $SummaryPath -Parent
    if (-not (Test-Path $summaryFolder)) { New-Item -ItemType Directory -Path $summaryFolder | Out-Null }

    Write-Host 'Running: pendevo-catalog-tool update --drop-dead-links'
    $tool = Join-Path $root 'target\release\pendevo-catalog-tool.exe'
    & $tool --repo $root --summary $SummaryPath update --drop-dead-links
    $toolExit = $LASTEXITCODE
    Write-Host "The catalog tool ended with exit code $toolExit"
    $pageError = ($toolExit -eq 2)
    $toolFailed = ($toolExit -ne 0 -and -not $pageError)

    $after = @(Get-ChangedFiles)
    $new = @($after | Where-Object { $before -notcontains $_ })
    $changedData = @($new | Where-Object { $_ -match '^assets/[^/]+\.json$' })
    $unexpected = @($new | Where-Object { $_ -notmatch '^assets/[^/]+\.json$' })

    Write-Host 'Running the catalog tests'
    & rustup run $toolchain cargo test --locked -p pendevo-core --lib -- catalog:: templates::
    $coreTests = $LASTEXITCODE
    & rustup run $toolchain cargo test --locked -p pendevo-catalog-tool
    $toolTests = $LASTEXITCODE

    Write-Host 'Running the config tests of every catalog version'
    $beforeConfigTests = @(Get-ChangedFiles)
    $env:INSTA_UPDATE = 'unseen'
    & rustup run $toolchain cargo test --locked -p pendevo-core --lib -- for_every_catalog_version
    $configTests = $LASTEXITCODE
    Remove-Item Env:INSTA_UPDATE
    $snapshotPattern = '^crates/core/src/(services|runtime)/snapshots/[^/]+\.snap$'
    $newSnapshots = @(Get-ChangedFiles | Where-Object {
        $beforeConfigTests -notcontains $_ -and $_ -match $snapshotPattern
    })
    $testsFailed = ($coreTests -ne 0 -or $toolTests -ne 0 -or $configTests -ne 0)

    # The tool writes no summary when it stops early (exit 1); say so instead.
    if (-not (Test-Path $SummaryPath)) {
        Write-Utf8 $SummaryPath "## Catalog update`n`nThe catalog tool stopped with exit code $toolExit before writing its summary; see the run log.`n`n"
    }
    $notes = ''
    if ($toolExit -eq 3) {
        $notes += "### The catalog tool left dead links (exit code 3)`n`nSee the run log.`n`n"
    }
    if ($unexpected.Count -gt 0) {
        $notes += "### Files changed that are not assets/*.json data files`n`n"
        foreach ($path in $unexpected) { $notes += "- ``$path```n" }
        $notes += "`n"
    }
    if ($testsFailed) {
        $notes += "### The catalog tests failed`n`n"
        if ($coreTests -ne 0) { $notes += "- ``cargo test -p pendevo-core --lib -- catalog:: templates::```n" }
        if ($toolTests -ne 0) { $notes += "- ``cargo test -p pendevo-catalog-tool```n" }
        if ($configTests -ne 0) { $notes += "- ``cargo test -p pendevo-core --lib -- for_every_catalog_version`` (a config snapshot no longer matches)`n" }
        $notes += "`nSee the run log.`n`n"
    }
    if ($newSnapshots.Count -gt 0) {
        $notes += "### New config snapshots`n`n"
        foreach ($path in $newSnapshots) { $notes += "- ``$path```n" }
        $notes += "`n"
    }
    if ($notes -ne '') { Write-Utf8 $SummaryPath $notes -Append }

    $word = @{ $true = 'true'; $false = 'false' }
    $result = @(
        "changed=$($word[$changedData.Count -gt 0])",
        "changed_files=$(($changedData + $newSnapshots) -join ',')",
        "page_error=$($word[$pageError])",
        "tool_failed=$($word[$toolFailed])",
        "unexpected_changes=$($word[$unexpected.Count -gt 0])",
        "tests_failed=$($word[$testsFailed])",
        "summary=$SummaryPath"
    )
    Write-Host ''
    $result | ForEach-Object { Write-Host $_ }
    if ($ResultPath -ne '') {
        Write-Utf8 $ResultPath (($result -join "`n") + "`n") -Append
    }

    if ($toolFailed) { exit 1 }
    if ($unexpected.Count -gt 0) { exit 4 }
    if ($testsFailed) { exit 3 }
    if ($pageError) { exit 2 }
    exit 0
}
finally {
    Pop-Location
    # Keep target\debug, target\release and target\tmp under their size limits.
    & pwsh -NoProfile -File (Join-Path $root 'scripts\clean-target.ps1')
}
