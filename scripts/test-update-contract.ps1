<#
.SYNOPSIS
    Tests scripts/check-update-contract.ps1 with a good release and with broken zips and
    manifests.

.DESCRIPTION
    Makes small fake releases in a work folder and runs the contract check on each: the good one
    must pass, and each broken one must fail with a message naming what is wrong. The release
    workflow runs it before it builds, and the core's tests run it (release_contract in
    crates/core/tests/all). Exits with 1 when any case does not behave as expected.

.PARAMETER WorkDir
    Where the fake releases are made. Default: a new folder in the temp folder. It is emptied
    first.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/test-update-contract.ps1
#>
param(
    [string] $WorkDir = ''
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$check = Join-Path $PSScriptRoot 'check-update-contract.ps1'
if (-not $WorkDir) {
    $WorkDir = Join-Path ([System.IO.Path]::GetTempPath()) "pendevo-update-contract-$PID"
}
if (Test-Path -LiteralPath $WorkDir) {
    Remove-Item -Recurse -Force -LiteralPath $WorkDir
}
New-Item -ItemType Directory -Force -Path $WorkDir | Out-Null

$failures = New-Object System.Collections.Generic.List[string]

<#
.SYNOPSIS
    Computes the SHA-256 of a file.
.PARAMETER Path
    The file to hash.
.OUTPUTS
    The hash as 64 lowercase hex characters.
#>
function Get-Sha256([string] $Path) {
    $algorithm = [System.Security.Cryptography.SHA256]::Create()
    $stream = [System.IO.File]::OpenRead($Path)
    try {
        $bytes = $algorithm.ComputeHash($stream)
    } finally {
        $stream.Dispose()
        $algorithm.Dispose()
    }
    return ([System.BitConverter]::ToString($bytes) -replace '-', '').ToLower()
}

<#
.SYNOPSIS
    Makes a fake release: a zip with the given entries and a manifest that matches it.
.PARAMETER Name
    The case's folder name.
.PARAMETER Entries
    The names of the files in the zip; each holds a few bytes.
.PARAMETER ZipName
    The zip's file name.
.OUTPUTS
    A hashtable with Zip, ManifestPath and Manifest (an ordered hashtable to change and write
    with Write-Manifest).
#>
function New-Release([string] $Name, [string[]] $Entries, [string] $ZipName = 'pendevo-0.2.0-windows-x64.zip') {
    $folder = Join-Path $WorkDir $Name
    New-Item -ItemType Directory -Force -Path $folder | Out-Null
    $zip = Join-Path $folder $ZipName
    $archive = [System.IO.Compression.ZipFile]::Open($zip, [System.IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($entryName in $Entries) {
            $entry = $archive.CreateEntry($entryName)
            $writer = New-Object System.IO.StreamWriter($entry.Open())
            try {
                $writer.Write("fake $entryName")
            } finally {
                $writer.Dispose()
            }
        }
    } finally {
        $archive.Dispose()
    }
    $manifest = [ordered]@{
        version = '0.2.0'
        file    = 'pendevo-0.2.0-windows-x64.zip'
        size    = (Get-Item -LiteralPath $zip).Length
        sha256  = Get-Sha256 $zip
    }
    $release = @{ Zip = $zip; ManifestPath = (Join-Path $folder 'pendevo-manifest.json'); Manifest = $manifest }
    Write-Manifest $release
    return $release
}

<#
.SYNOPSIS
    Writes a fake release's manifest as make-release.ps1 does.
.PARAMETER Release
    The release from New-Release.
#>
function Write-Manifest($Release) {
    $text = ($Release.Manifest | ConvertTo-Json) + "`n"
    [System.IO.File]::WriteAllText($Release.ManifestPath, $text, (New-Object System.Text.UTF8Encoding($false)))
}

<#
.SYNOPSIS
    Runs the contract check on a fake release and records whether it did what the case expects.
.PARAMETER Case
    What the case is, for the report.
.PARAMETER Release
    The release from New-Release.
.PARAMETER Tag
    The tag to pass.
.PARAMETER Expected
    Empty when the check must pass; else a piece of text the failure must contain.
.PARAMETER Repository
    The value of GITHUB_REPOSITORY during the check; empty to leave it unset.
#>
function Test-Case([string] $Case, $Release, [string] $Tag, [string] $Expected, [string] $Repository = '') {
    $savedRepository = $env:GITHUB_REPOSITORY
    if ($Repository) { $env:GITHUB_REPOSITORY = $Repository } else { Remove-Item Env:GITHUB_REPOSITORY -ErrorAction SilentlyContinue }
    try {
        $global:LASTEXITCODE = 0
        $output = (& $check -Zip $Release.Zip -Manifest $Release.ManifestPath -Tag $Tag 6>&1 | Out-String)
        $code = $LASTEXITCODE
    } finally {
        if ($savedRepository) { $env:GITHUB_REPOSITORY = $savedRepository } else { Remove-Item Env:GITHUB_REPOSITORY -ErrorAction SilentlyContinue }
    }
    if (-not $Expected) {
        if ($code -ne 0) {
            $failures.Add("$Case should pass, but failed:`n$output")
            return
        }
    } elseif ($code -ne 1 -or -not $output.Contains($Expected)) {
        $failures.Add("$Case should fail with '$Expected', but ended with exit code $($code):`n$output")
        return
    }
    Write-Host "PASS: $Case"
}

$good = @('pendevo.exe', 'pendevo-cli.exe', 'OFL.txt', 'LICENSE')

$release = New-Release 'good' $good
Test-Case 'a good release' $release 'v0.2.0' ''
Test-Case 'a good release without a tag' $release '' ''
Test-Case 'a good release made in pencodio/pendevo' $release 'v0.2.0' '' 'pencodio/pendevo'
Test-Case 'a release made in another repository' $release 'v0.2.0' 'is made in someone/fork' 'someone/fork'
Test-Case 'a tag without v' $release '0.2.0' 'does not read vMAJOR.MINOR.PATCH'
Test-Case 'a tag with two numbers' $release 'v0.2' 'does not read vMAJOR.MINOR.PATCH'
Test-Case 'a pre-release tag' $release 'v0.2.0-beta.1' 'does not read vMAJOR.MINOR.PATCH'
Test-Case 'a tag of another version' $release 'v0.2.1' 'but the tag is v0.2.1'

$release = New-Release 'no-sha256' $good
$release.Manifest.Remove('sha256')
Write-Manifest $release
Test-Case 'a manifest without sha256' $release 'v0.2.0' "has no 'sha256'"

$release = New-Release 'renamed-field' $good
$release.Manifest.Remove('size')
$release.Manifest['bytes'] = (Get-Item -LiteralPath $release.Zip).Length
Write-Manifest $release
Test-Case 'a manifest with size renamed' $release 'v0.2.0' "has no 'size'"

$release = New-Release 'size-as-text' $good
$release.Manifest['size'] = 'large'
Write-Manifest $release
Test-Case 'a manifest with size as text' $release 'v0.2.0' 'is not a number of bytes'

$release = New-Release 'wrong-size' $good
$release.Manifest['size'] = $release.Manifest['size'] + 1
Write-Manifest $release
Test-Case 'a manifest with a wrong size' $release 'v0.2.0' 'but the zip is'

$release = New-Release 'wrong-sha256' $good
$release.Manifest['sha256'] = 'ab' * 32
Write-Manifest $release
Test-Case 'a manifest with a wrong sha256' $release 'v0.2.0' "but the zip's is"

$release = New-Release 'wrong-file' $good
$release.Manifest['file'] = 'pendevo-0.2.0.zip'
Write-Manifest $release
Test-Case 'a manifest naming another file' $release 'v0.2.0' 'it must be pendevo-0.2.0-windows-x64.zip'

$release = New-Release 'bad-json' $good
[System.IO.File]::WriteAllText($release.ManifestPath, '{ "version": ')
Test-Case 'a manifest that is not JSON' $release 'v0.2.0' 'is not valid JSON'

$release = New-Release 'zip-name' $good 'pendevo-0.2.0.zip'
Test-Case 'a zip with another name' $release 'v0.2.0' 'must be pendevo-<version>-windows-x64.zip'

$release = New-Release 'in-a-folder' @('pendevo-0.2.0/pendevo.exe', 'pendevo-0.2.0/pendevo-cli.exe')
Test-Case 'a zip with the programs in a folder' $release 'v0.2.0' 'pendevo.exe is not at the top of the zip'

$release = New-Release 'no-cli' @('pendevo.exe', 'OFL.txt')
Test-Case 'a zip without pendevo-cli.exe' $release 'v0.2.0' 'pendevo-cli.exe is not at the top of the zip'

$release = New-Release 'extra-dll' @('pendevo.exe', 'pendevo-cli.exe', 'webview.dll')
Test-Case 'a zip with a DLL PenDevo would need' $release 'v0.2.0' "The zip holds 'webview.dll'"

$release = New-Release 'extra-folder' @('pendevo.exe', 'pendevo-cli.exe', 'assets/catalog.json')
Test-Case 'a zip with an assets folder' $release 'v0.2.0' "The zip holds 'assets/catalog.json'"

Remove-Item -Recurse -Force -LiteralPath $WorkDir -ErrorAction SilentlyContinue

if ($failures.Count -gt 0) {
    foreach ($failure in $failures) {
        Write-Host "FAIL: $failure"
    }
    exit 1
}
Write-Host 'OK: the update contract check passes a good release and stops every broken one'
exit 0
