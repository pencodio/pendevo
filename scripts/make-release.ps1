<#
.SYNOPSIS
    Builds and packs a PenDevo release: the zip, pendevo-manifest.json, the .sha256.txt and the
    release notes.

.DESCRIPTION
    The one packaging script for releases (roadmap 27.1, docs/releasing.md). The release workflow
    (.github/workflows/release.yml) runs it on GitHub Actions; run it on a PC only to try the
    packaging. It never uploads anything. It:
    1. checks, when -Tag is given, that the tag is v<version> of the root Cargo.toml;
    2. builds pendevo.exe and pendevo-cli.exe in release mode (--locked), with today's UTC date
       as their release day (PENDEVO_RELEASE_DATE; PenDevo asks to update six months after it);
    3. runs scripts/check-release.ps1;
    4. puts pendevo.exe, pendevo-cli.exe, OFL.txt (and LICENSE when there is one) in
       <OutDir>\pendevo-<version>-windows-x64.zip;
    5. writes <OutDir>\pendevo-manifest.json (version, file name, size, SHA-256 of the zip), which
       PenDevo's self-update reads, and <OutDir>\pendevo-<version>-windows-x64.sha256.txt
       (SHA-256 of pendevo.exe and of the zip) for people who check by hand;
    6. runs scripts/check-update-contract.ps1 on the zip and the manifest and stops when the
       release breaks the update contract (docs/update-contract.md);
    7. writes target\release-notes.md, the draft release's description.

.PARAMETER Tag
    The git tag being released, for example v0.2.0. The script stops when it does not match the
    version in Cargo.toml. Leave it empty to skip that check.

.PARAMETER OutDir
    Where the release files go. Default: target\dist.

.PARAMETER SkipBuild
    Uses the exes already in target\release instead of building them again.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/make-release.ps1
#>
param(
    [string] $Tag = '',
    [string] $OutDir = '',
    [switch] $SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

<#
.SYNOPSIS
    Reads the workspace version from the root Cargo.toml.
.OUTPUTS
    The version text, for example 0.1.0.
#>
function Get-WorkspaceVersion {
    $manifest = Get-Content (Join-Path $root 'Cargo.toml') -Raw
    if ($manifest -match '(?m)^version\s*=\s*"([^"]+)"') {
        return $Matches[1]
    }
    throw 'No version found in Cargo.toml'
}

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
    Writes a text file as UTF-8 without a byte order mark and with Windows line endings.
.PARAMETER Path
    The file to write.
.PARAMETER Text
    The content.
#>
function Write-TextFile([string] $Path, [string] $Text) {
    $normalized = $Text -replace "`r?`n", "`r`n"
    [System.IO.File]::WriteAllText($Path, $normalized, (New-Object System.Text.UTF8Encoding($false)))
}

<#
.SYNOPSIS
    Runs a native command and stops the script when it fails.
.PARAMETER Description
    What the command does, for the error message.
.PARAMETER Command
    The command to run.
#>
function Invoke-Checked([string] $Description, [scriptblock] $Command) {
    & $Command
    if ($LASTEXITCODE -ne 0) {
        throw "$Description failed (exit code $LASTEXITCODE)"
    }
}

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

$version = Get-WorkspaceVersion
if ($Tag -and $Tag -ne "v$version") {
    Write-Host "The tag $Tag does not match the version in Cargo.toml ($version); expected v$version."
    exit 1
}

if (-not $OutDir) {
    $OutDir = Join-Path $root 'target\dist'
}
$name = "pendevo-$version-windows-x64"
$zipName = "$name.zip"
$release = Join-Path $root 'target\release'
$zip = Join-Path $OutDir $zipName
$manifestPath = Join-Path $OutDir 'pendevo-manifest.json'
$hashesPath = Join-Path $OutDir "$name.sha256.txt"
$notesPath = Join-Path $root 'target\release-notes.md'

if (-not $SkipBuild) {
    $toolchain = Get-Toolchain
    # The release day built into both exes (roadmap 36.4): more than six months after it,
    # PenDevo shows a line asking to check for updates. A build without it never does.
    $env:PENDEVO_RELEASE_DATE = (Get-Date).ToUniversalTime().ToString('yyyy-MM-dd')
    Write-Host "Release day: $env:PENDEVO_RELEASE_DATE"
    Push-Location $root
    try {
        Invoke-Checked 'The release build' { rustup run $toolchain cargo build --release --locked -p pendevo -p pendevo-cli }
    } finally {
        Pop-Location
    }
}

Invoke-Checked 'check-release.ps1' { powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'check-release.ps1') -Exe (Join-Path $release 'pendevo.exe') }

# A clean output folder, so only this version's files are uploaded.
if (Test-Path $OutDir) {
    Remove-Item -Recurse -Force $OutDir
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$stage = Join-Path $OutDir $name
New-Item -ItemType Directory -Path $stage | Out-Null
Copy-Item (Join-Path $release 'pendevo.exe') $stage
Copy-Item (Join-Path $release 'pendevo-cli.exe') $stage
Copy-Item (Join-Path $root 'assets\fonts\OFL.txt') $stage
$license = Join-Path $root 'LICENSE'
if (Test-Path $license) {
    Copy-Item $license $stage
}
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
$exeSha256 = Get-Sha256 (Join-Path $stage 'pendevo.exe')
Remove-Item -Recurse -Force $stage

$sha256 = Get-Sha256 $zip
$size = (Get-Item $zip).Length
Write-TextFile $hashesPath "$exeSha256  pendevo.exe`n$sha256  $zipName`n"
$manifest = [ordered]@{
    version = $version
    file    = $zipName
    size    = $size
    sha256  = $sha256
}
Write-TextFile $manifestPath (($manifest | ConvertTo-Json) + "`n")

# Installed PenDevo versions update with their own code: the release must keep the update
# contract (docs/update-contract.md) before anything is published.
Invoke-Checked 'The update contract check' { powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'check-update-contract.ps1') -Zip $zip -Manifest $manifestPath -Tag $Tag -Version $version }

# A backtick is PowerShell's escape character, so the Markdown code marks come from $tick.
$tick = [char]96
$notes = @"
## PenDevo $version

<!-- What changed: write it here before publishing. -->

### Download

${tick}$zipName${tick} ($size bytes): unzip it into a folder of your choice and run ${tick}pendevo.exe${tick}.

SHA-256 of the zip: ${tick}$sha256${tick}

SHA-256 of pendevo.exe: ${tick}$exeSha256${tick}

PenDevo checks every update itself against ${tick}pendevo-manifest.json${tick}.
"@
Write-TextFile $notesPath ($notes + "`n")

Write-Host ''
Write-Host "Release files in ${OutDir}:"
Write-Host "  $zipName ($size bytes)"
Write-Host "  SHA-256 $sha256"
Write-Host '  pendevo-manifest.json'
Write-Host "  $name.sha256.txt"
Write-Host "Release notes: $notesPath"
Write-Host 'Nothing was uploaded.'

# Keep target\debug, target\release and target\tmp under their size limits.
& pwsh -NoProfile -File (Join-Path $root 'scripts\clean-target.ps1')
