<#
.SYNOPSIS
    Builds a PenDevo release: the zip, its manifest, its minisign signature and the release notes.

.DESCRIPTION
    Run by the owner on their own PC (roadmap 27.1, docs/releasing.md). It:
    1. builds pendevo.exe and pendevo-cli.exe in release mode;
    2. runs scripts/check-release.ps1;
    3. puts pendevo.exe, pendevo-cli.exe, OFL.txt (and LICENSE when there is one) in
       target\dist\pendevo-<version>-windows-x64.zip;
    4. writes target\dist\pendevo-<version>-windows-x64.json (version, file name, size, SHA-256)
       and pendevo-<version>-windows-x64.sha256.txt (SHA-256 of pendevo.exe and of the zip);
    5. signs the zip with minisign, which asks for the secret key's password in this terminal.
       The trusted comment is "version:<version> file:<zip name>"; PenDevo refuses an update
       whose signature carries another comment;
    6. writes target\dist\pendevo-<version>-release-notes.md to paste on GitHub.
    It never uploads anything: the owner makes the GitHub release and uploads the files by hand.

.PARAMETER SecretKey
    The minisign secret key. Default: D:\setup\sshkey\pendevo_sign\pendevo.key.

.PARAMETER SkipSign
    Makes everything except the signature (for trying the script; such a release must not be
    published, PenDevo would refuse it).

.PARAMETER SkipBuild
    Uses the exes already in target\release instead of building them again.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/make-release.ps1
#>
param(
    [string] $SecretKey = 'D:\setup\sshkey\pendevo_sign\pendevo.key',
    [switch] $SkipSign,
    [switch] $SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$toolchain = '1.100.1-x86_64-pc-windows-msvc'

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
$name = "pendevo-$version-windows-x64"
$zipName = "$name.zip"
$trustedComment = "version:$version file:$zipName"
$dist = Join-Path $root 'target\dist'
$release = Join-Path $root 'target\release'
$zip = Join-Path $dist $zipName
$signature = "$zip.minisig"
$manifestPath = Join-Path $dist "$name.json"
$hashesPath = Join-Path $dist "$name.sha256.txt"
$notesPath = Join-Path $dist "pendevo-$version-release-notes.md"

# Check minisign and the key first, so a missing tool does not waste a release build.
if (-not $SkipSign) {
    if (-not (Get-Command minisign -ErrorAction SilentlyContinue)) {
        Write-Host 'minisign was not found on PATH. Install it with:'
        Write-Host '    winget install --id jedisct1.minisign -e'
        Write-Host 'then open a new terminal and run this script again.'
        exit 1
    }
    if (-not (Test-Path $SecretKey)) {
        Write-Host "The secret key was not found: $SecretKey"
        Write-Host 'Pass the right path with -SecretKey <path>.'
        exit 1
    }
}

if (-not $SkipBuild) {
    Push-Location $root
    try {
        Invoke-Checked 'The release build' { rustup run $toolchain cargo build --release --locked -p pendevo -p pendevo-cli }
    } finally {
        Pop-Location
    }
}

Invoke-Checked 'check-release.ps1' { powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'check-release.ps1') -Exe (Join-Path $release 'pendevo.exe') }

# A clean folder for this version's files.
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$stage = Join-Path $dist $name
foreach ($old in @($stage, $zip, $signature, $manifestPath, $hashesPath, $notesPath)) {
    if (Test-Path $old) {
        Remove-Item -Recurse -Force $old
    }
}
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
# The checksum file the README tells users to compare against (same as the CI build's).
Write-TextFile $hashesPath "$exeSha256  pendevo.exe`n$sha256  $zipName`n"
$size = (Get-Item $zip).Length
$manifest = [ordered]@{
    version = $version
    file    = $zipName
    size    = $size
    sha256  = $sha256
}
Write-TextFile $manifestPath (($manifest | ConvertTo-Json) + "`n")

if (-not $SkipSign) {
    Write-Host ''
    Write-Host "Signing $zipName; minisign asks for the secret key's password."
    Invoke-Checked 'minisign' { minisign -S -s $SecretKey -m $zip -x $signature -t $trustedComment -c "signature from the PenDevo release key" }
}

# A backtick is PowerShell's escape character, so the Markdown code marks come from $tick.
$tick = [char]96
$fence = "$tick$tick$tick"
$notes = @"
## PenDevo $version

<!-- What changed: write it here. -->

### Download

${tick}$zipName${tick} ($size bytes): unzip it into a folder of your choice and run ${tick}pendevo.exe${tick}.

SHA-256 ($zipName): $sha256

### Check the download (optional)

PenDevo checks every update itself. To check this zip by hand, download it with
${tick}$zipName.minisig${tick} and run [minisign](https://jedisct1.github.io/minisign/)
(${tick}winget install --id jedisct1.minisign -e${tick}):

$fence
minisign -Vm $zipName -P RWTvW4yAQlLFG75FNd7t9N7jNENXXFU9GcA+9l57hMIA1m//VnaS56RZ
$fence

It must print "Signature and comment signature verified" and the trusted comment
${tick}$trustedComment${tick}.
"@
Write-TextFile $notesPath ($notes + "`n")

Write-Host ''
Write-Host "Release files in ${dist}:"
Write-Host "  $zipName ($size bytes)"
Write-Host "  SHA-256 $sha256"
if ($SkipSign) {
    Write-Host '  NOT SIGNED (-SkipSign): do not publish this release.'
} else {
    Write-Host "  $zipName.minisig"
}
Write-Host "  $name.json"
Write-Host "  $name.sha256.txt"
Write-Host "  $(Split-Path -Leaf $notesPath) (paste it as the release description)"
Write-Host ''
Write-Host 'Nothing was uploaded. See docs/releasing.md for the GitHub steps.'
