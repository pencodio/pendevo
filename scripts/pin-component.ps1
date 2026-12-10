<#
.SYNOPSIS
    Pins one component file by hand through the catalog tool (crates/catalog-tool).

.DESCRIPTION
    Downloads the file, computes its SHA-256 and size, looks inside the archive (the folder
    PenDevo installs must hold the component's main program) and prints the catalog entry, built
    from the newest entry of the same line in assets/catalog.json. With -Add the entry goes into
    assets/catalog.json (in place of the same version, else after the component's last entry).
    With -Sha256 the download must match that official hash; without it the entry says
    sha256_source "pendevo" (the source publishes none).

.PARAMETER Kind
    The component, as PenDevo names it: php, nginx, mysql, postgresql, ca_bundle, ...

.PARAMETER Url
    The HTTPS address of the file.

.PARAMETER Version
    The version; guessed from the file name when left out.

.PARAMETER Sha256
    The official SHA-256 the source publishes, to check the download against.

.PARAMETER Add
    Adds the entry to assets/catalog.json instead of only printing it.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/pin-component.ps1 php https://windows.php.net/downloads/releases/archives/php-5.6.40-nts-Win32-VC11-x64.zip
#>
param(
    [Parameter(Mandatory = $true, Position = 0)] [string] $Kind,
    [Parameter(Mandatory = $true, Position = 1)] [string] $Url,
    [string] $Version = '',
    [string] $Sha256 = '',
    [switch] $Add
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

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

$toolArguments = @('--repo', $root, 'pin', $Kind, $Url)
if ($Version -ne '') { $toolArguments += @('--version', $Version) }
if ($Sha256 -ne '') { $toolArguments += @('--sha256', $Sha256) }
if ($Add) { $toolArguments += '--add' }

Push-Location $root
try {
    & rustup run (Get-Toolchain) cargo run --quiet --locked -p pendevo-catalog-tool -- @toolArguments
    exit $LASTEXITCODE
}
finally {
    Pop-Location
    # Keep target\debug, target\release and target\tmp under their size limits.
    & pwsh -NoProfile -File (Join-Path $root 'scripts\clean-target.ps1')
}
