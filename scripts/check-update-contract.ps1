<#
.SYNOPSIS
    Checks a packed release against the update contract (docs/update-contract.md) before it is
    published.

.DESCRIPTION
    An installed PenDevo updates itself with its own, never-changing code, so every release must
    look the way the oldest PenDevo in use expects. This script fails, naming each problem, when
    any of these is not true:
    - the release is made in the repository pencodio/pendevo (checked on GitHub Actions, where
      GITHUB_REPOSITORY is set);
    - the tag, when given, reads vMAJOR.MINOR.PATCH and names the manifest's version;
    - pendevo-manifest.json has version (MAJOR.MINOR.PATCH, the same as -Version when given),
      file, size and sha256, and file, size and sha256 are those of the zip;
    - the zip is named pendevo-<version>-windows-x64.zip;
    - pendevo.exe and pendevo-cli.exe are at the top of the zip, and the rest of it is only the
      documents an old updater may leave behind (OFL.txt, LICENSE).
    scripts/make-release.ps1 runs it; scripts/test-update-contract.ps1 tests it.

.PARAMETER Zip
    The release zip.

.PARAMETER Manifest
    The release's pendevo-manifest.json.

.PARAMETER Tag
    The git tag being released, for example v0.2.0. Leave it empty to skip the tag checks.

.PARAMETER Version
    The version the release must have (from Cargo.toml). Leave it empty to skip that check.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/check-update-contract.ps1 -Zip target\dist\pendevo-0.2.0-windows-x64.zip -Manifest target\dist\pendevo-manifest.json -Tag v0.2.0
#>
param(
    [Parameter(Mandatory = $true)] [string] $Zip,
    [Parameter(Mandatory = $true)] [string] $Manifest,
    [string] $Tag = '',
    [string] $Version = ''
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

# The repository old versions read their releases from (rule 1).
$repository = 'pencodio/pendevo'
# The two files an old updater takes from the top of the zip (rule 5).
$programs = @('pendevo.exe', 'pendevo-cli.exe')
# Other files the zip may carry: documents nothing in PenDevo reads.
$documents = @('OFL.txt', 'LICENSE')
$versionPattern = '^[0-9]+\.[0-9]+\.[0-9]+$'

$problems = New-Object System.Collections.Generic.List[string]

<#
.SYNOPSIS
    Computes the SHA-256 of a file (with .NET, so it works where Get-FileHash is not loaded).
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
    Returns whether a value read from JSON is a whole number.
.PARAMETER Value
    The value.
#>
function Test-WholeNumber($Value) {
    return ($Value -is [int]) -or ($Value -is [long]) -or ($Value -is [decimal] -and $Value -eq [math]::Floor($Value))
}

# Rule 1: the repository.
if ($env:GITHUB_REPOSITORY -and $env:GITHUB_REPOSITORY -ne $repository) {
    $problems.Add("The release is made in $env:GITHUB_REPOSITORY; installed PenDevo versions read releases only from $repository (rule 1).")
}

# Rule 2: the tag.
$tagVersion = ''
if ($Tag) {
    if ($Tag -match '^v([0-9]+\.[0-9]+\.[0-9]+)$') {
        $tagVersion = $Matches[1]
    } else {
        $problems.Add("The tag '$Tag' does not read vMAJOR.MINOR.PATCH (for example v0.2.0); installed PenDevo versions cannot read its version (rule 2).")
    }
}

# Rule 3: the manifest.
$manifestData = $null
if (-not (Test-Path -LiteralPath $Manifest -PathType Leaf)) {
    $problems.Add("$Manifest is missing; every release needs pendevo-manifest.json (rule 3).")
} else {
    if ((Split-Path -Leaf $Manifest) -ne 'pendevo-manifest.json') {
        $problems.Add("The manifest is named $(Split-Path -Leaf $Manifest); installed PenDevo versions look for pendevo-manifest.json (rule 3).")
    }
    try {
        $manifestData = Get-Content -LiteralPath $Manifest -Raw | ConvertFrom-Json
    } catch {
        $problems.Add("pendevo-manifest.json is not valid JSON: $($_.Exception.Message) (rule 3).")
    }
}

$manifestVersion = ''
$manifestFile = ''
if ($null -ne $manifestData) {
    $fields = @($manifestData.PSObject.Properties | ForEach-Object { $_.Name })
    foreach ($field in @('version', 'file', 'size', 'sha256')) {
        if ($fields -notcontains $field) {
            $problems.Add("pendevo-manifest.json has no '$field'; the fields version, file, size and sha256 are never renamed or dropped (rule 3).")
        }
    }
    if ($fields -contains 'version') {
        $manifestVersion = [string] $manifestData.version
        if ($manifestVersion -notmatch $versionPattern) {
            $problems.Add("The manifest's version '$manifestVersion' is not MAJOR.MINOR.PATCH (rule 3).")
        }
        if ($tagVersion -and $manifestVersion -ne $tagVersion) {
            $problems.Add("The manifest's version is $manifestVersion but the tag is $Tag (rule 3).")
        }
        if ($Version -and $manifestVersion -ne $Version) {
            $problems.Add("The manifest's version is $manifestVersion but the release is $Version (rule 3).")
        }
    }
    if ($fields -contains 'file') {
        $manifestFile = [string] $manifestData.file
        if ($manifestVersion -and $manifestFile -ne "pendevo-$manifestVersion-windows-x64.zip") {
            $problems.Add("The manifest names the file '$manifestFile'; it must be pendevo-$manifestVersion-windows-x64.zip (rules 3 and 4).")
        }
    }
    if (($fields -contains 'size') -and -not (Test-WholeNumber $manifestData.size)) {
        $problems.Add("The manifest's size '$($manifestData.size)' is not a number of bytes (rule 3).")
    }
    if (($fields -contains 'sha256') -and ([string] $manifestData.sha256 -notmatch '^[0-9a-fA-F]{64}$')) {
        $problems.Add("The manifest's sha256 '$($manifestData.sha256)' is not 64 hex characters (rule 3).")
    }
}

# Rule 4: the zip's name, and the manifest matching it.
if (-not (Test-Path -LiteralPath $Zip -PathType Leaf)) {
    $problems.Add("$Zip is missing (rule 4).")
} else {
    $Zip = (Resolve-Path -LiteralPath $Zip).Path
    $zipName = Split-Path -Leaf $Zip
    $expectedName = if ($manifestVersion) { "pendevo-$manifestVersion-windows-x64.zip" } elseif ($Version) { "pendevo-$Version-windows-x64.zip" } else { '' }
    if ($zipName -notmatch '^pendevo-[0-9]+\.[0-9]+\.[0-9]+-windows-x64\.zip$' -or ($expectedName -and $zipName -ne $expectedName)) {
        $problems.Add("The zip is named $zipName; it must be pendevo-<version>-windows-x64.zip of the release's version (rule 4).")
    }
    if ($manifestFile -and $manifestFile -ne $zipName) {
        $problems.Add("The manifest names $manifestFile, but the zip is $zipName (rule 4).")
    }
    $size = (Get-Item -LiteralPath $Zip).Length
    if (($null -ne $manifestData) -and (Test-WholeNumber $manifestData.size) -and ([long] $manifestData.size -ne $size)) {
        $problems.Add("The manifest's size is $($manifestData.size) bytes but the zip is $size bytes (rule 3).")
    }
    $sha256 = Get-Sha256 $Zip
    if (($null -ne $manifestData) -and ([string] $manifestData.sha256 -match '^[0-9a-fA-F]{64}$') -and ([string] $manifestData.sha256).ToLower() -ne $sha256) {
        $problems.Add("The manifest's sha256 is $($manifestData.sha256) but the zip's is $sha256 (rule 3).")
    }

    # Rule 5: the two programs at the top of the zip, nothing else PenDevo needs.
    $archive = $null
    try {
        $archive = [System.IO.Compression.ZipFile]::OpenRead($Zip)
        $entries = @($archive.Entries | ForEach-Object { $_.FullName })
        foreach ($program in $programs) {
            $entry = $archive.Entries | Where-Object { $_.FullName -ceq $program } | Select-Object -First 1
            if ($null -eq $entry) {
                $problems.Add("$program is not at the top of the zip; installed PenDevo versions take it from there (rule 5).")
            } elseif ($entry.Length -eq 0) {
                $problems.Add("$program in the zip is empty (rule 5).")
            }
        }
        foreach ($name in $entries) {
            if (($programs -ccontains $name) -or ($documents -ccontains $name)) {
                continue
            }
            $problems.Add("The zip holds '$name'. Installed PenDevo versions copy only pendevo.exe and pendevo-cli.exe from the zip, so PenDevo must not need anything else in it; only $($documents -join ' and ') may come along (rule 5).")
        }
    } catch {
        $problems.Add("The zip cannot be read: $($_.Exception.Message) (rule 5).")
    } finally {
        if ($null -ne $archive) {
            $archive.Dispose()
        }
    }
}

if ($problems.Count -gt 0) {
    Write-Host 'The release breaks the update contract (docs/update-contract.md):'
    foreach ($problem in $problems) {
        Write-Host "FAIL: $problem"
    }
    Write-Host 'Nothing may be published until this is fixed.'
    exit 1
}
Write-Host "OK: the release keeps the update contract ($Zip)"
exit 0
