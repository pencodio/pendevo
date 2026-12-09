<#
.SYNOPSIS
    Checks a release build of pendevo.exe against the spec's release checklist.

.DESCRIPTION
    Fails when any of these is not true:
    - pendevo-cli.exe (the pendevo command) is next to pendevo.exe, as the release must ship it;
    - the version info names the company, the product and the version from Cargo.toml;
    - the C runtime is linked statically (no vcruntime, msvcp, ucrtbase or api-ms-win-crt import),
      so the app starts without the Visual C++ Redistributable;
    - the binary is not packed (no UPX or other packer sections);
    - neither program is a build of the self-update test (feature release-test), which would
      take its releases from a local server.

.PARAMETER Exe
    The executable to check. Default: target\release\pendevo.exe.

.PARAMETER DumpBin
    Path to dumpbin.exe. Default: found with vswhere, then on PATH.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/check-release.ps1
#>
param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\pendevo.exe'),
    [string] $DumpBin = ''
)

$ErrorActionPreference = 'Stop'
$problems = New-Object System.Collections.Generic.List[string]

<#
.SYNOPSIS
    Finds dumpbin.exe from the Visual Studio Build Tools.
.OUTPUTS
    The full path to dumpbin.exe, or an empty string when it cannot be found.
#>
function Find-DumpBin {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path $vswhere) {
        $found = & $vswhere -latest -products * -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' | Select-Object -First 1
        if ($found) {
            return $found
        }
    }
    $command = Get-Command dumpbin.exe -ErrorAction SilentlyContinue
    if ($command) {
        return $command.Source
    }
    return ''
}

<#
.SYNOPSIS
    Reads the workspace version from the root Cargo.toml.
.OUTPUTS
    The version text, for example 0.1.0.
#>
function Get-WorkspaceVersion {
    $manifest = Get-Content (Join-Path $PSScriptRoot '..\Cargo.toml') -Raw
    if ($manifest -match '(?m)^version\s*=\s*"([^"]+)"') {
        return $Matches[1]
    }
    throw 'No version found in Cargo.toml'
}

if (-not (Test-Path $Exe)) {
    throw "Not found: $Exe. Build it first with cargo build --release -p pendevo."
}
$Exe = (Resolve-Path $Exe).Path

# The pendevo command ships next to the app (roadmap 22.4).
$cli = Join-Path (Split-Path -Parent $Exe) 'pendevo-cli.exe'
if (-not (Test-Path $cli)) {
    $problems.Add("pendevo-cli.exe is missing next to $Exe; build it with cargo build --release")
}

# A build of the self-update test reads release-test-server.txt (roadmap 27.3); a release
# never does.
foreach ($program in @($Exe, $cli)) {
    if ((Test-Path $program) -and (Select-String -Path $program -Pattern 'release-test-server.txt' -SimpleMatch -Quiet)) {
        $problems.Add("$program is a release-test build; build it without --features release-test")
    }
}

# Version info.
$info = (Get-Item $Exe).VersionInfo
$version = Get-WorkspaceVersion
if ($info.CompanyName -ne 'PenCodio') { $problems.Add("CompanyName is '$($info.CompanyName)', expected 'PenCodio'") }
if ($info.ProductName -ne 'PenDevo') { $problems.Add("ProductName is '$($info.ProductName)', expected 'PenDevo'") }
if ($info.ProductVersion -ne $version) { $problems.Add("ProductVersion is '$($info.ProductVersion)', expected '$version'") }
if ($info.FileVersion -ne $version) { $problems.Add("FileVersion is '$($info.FileVersion)', expected '$version'") }

# Imports and sections.
if (-not $DumpBin) {
    $DumpBin = Find-DumpBin
}
if (-not $DumpBin) {
    throw 'dumpbin.exe not found. Install the Visual Studio Build Tools or pass -DumpBin.'
}

$imports = & $DumpBin -nologo -dependents $Exe | ForEach-Object { $_.Trim() } | Where-Object { $_ -like '*.dll' }
foreach ($import in $imports) {
    if ($import -match '^(vcruntime|msvcp|ucrtbase|api-ms-win-crt-)') {
        $problems.Add("Imports ${import}: the C runtime is not linked statically")
    }
}

$sections = & $DumpBin -nologo -headers $Exe | Where-Object { $_ -match '^\s+(\S+) name\s*$' } | ForEach-Object { $Matches[1] }
foreach ($section in $sections) {
    if ($section -match '^(UPX|\.UPX|\.aspack|\.adata|\.MPRESS|\.petite|\.themida|\.vmp)') {
        $problems.Add("Section $section looks like a packer")
    }
}

Write-Host "Checked $Exe"
Write-Host "  Version info: $($info.CompanyName) / $($info.ProductName) / $($info.FileVersion)"
Write-Host "  Imports:      $($imports -join ', ')"
Write-Host "  Sections:     $($sections -join ' ')"

if ($problems.Count -gt 0) {
    foreach ($problem in $problems) {
        Write-Host "FAIL: $problem"
    }
    exit 1
}
Write-Host 'OK: version info filled in, static C runtime, not packed, not a test build'
