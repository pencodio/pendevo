<#
.SYNOPSIS
    Builds the programs the self-update test (real_update in crates/core/tests/all) needs.

.DESCRIPTION
    Builds pendevo.exe and pendevo-cli.exe with the release-test feature (they read their
    releases from the test's local fake of GitHub) three times, into target\release-test:
    - old\debug: this workspace at its own version;
    - new\debug: this workspace calling itself 9.9.9 (PENDEVO_TEST_VERSION), the release the
      test serves;
    - oldest\debug: the oldest kept build, from the git commit or tag in
      crates/core/tests/samples/release-0.1/oldest-kept-build.txt. Its source is taken with
      git archive into target\release-test\oldest-src (never a worktree, nothing in .git
      changes) and built with the toolchain its own rust-toolchain.toml names. It is built again
      only when that file names another commit.
    Nothing here is a release: these builds take their releases from 127.0.0.1 only.

.PARAMETER Only
    Builds only one of old, new and oldest.

.PARAMETER Clean
    Builds nothing: deletes target\release-test and the folders the test leaves in target\tmp
    (real-update*). Run it after the test passed; the next run builds everything again.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/build-update-test.ps1

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts/build-update-test.ps1 -Clean
#>
param(
    [ValidateSet('', 'old', 'new', 'oldest')]
    [string] $Only = '',
    [switch] $Clean
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$testBuilds = Join-Path $root 'target\release-test'

if ($Clean) {
    $folders = @($testBuilds)
    $folders += Get-ChildItem (Join-Path $root 'target\tmp') -Directory -Filter 'real-update*' -ErrorAction SilentlyContinue |
        ForEach-Object { $_.FullName }
    foreach ($folder in $folders) {
        if (-not (Test-Path $folder)) {
            continue
        }
        # rmdir removes a junction itself: the test's bin leads to the builds other tests share.
        cmd /c rmdir /s /q "$folder"
        if (Test-Path $folder) {
            throw "$folder could not be deleted; a program in it may still be running."
        }
        Write-Host "Deleted $folder"
    }
    exit 0
}

<#
.SYNOPSIS
    Reads the pinned toolchain from a workspace's rust-toolchain.toml, as rustup names it on
    Windows.
.PARAMETER Workspace
    The workspace folder.
.OUTPUTS
    The toolchain name, for example 1.100.1-x86_64-pc-windows-msvc.
#>
function Get-Toolchain([string] $Workspace) {
    $text = Get-Content (Join-Path $Workspace 'rust-toolchain.toml') -Raw
    if ($text -match '(?m)^channel\s*=\s*"([^"]+)"') {
        return "$($Matches[1])-x86_64-pc-windows-msvc"
    }
    throw "No channel found in $Workspace\rust-toolchain.toml"
}

<#
.SYNOPSIS
    Builds both programs of a workspace with the release-test feature.
.PARAMETER Workspace
    The workspace folder.
.PARAMETER Which
    old, new or oldest: the folder in target\release-test the build goes to.
.PARAMETER TestVersion
    The version the build calls itself; empty for the workspace's own.
#>
function Invoke-TestBuild([string] $Workspace, [string] $Which, [string] $TestVersion) {
    $toolchain = Get-Toolchain $Workspace
    $targetDir = Join-Path $testBuilds $Which
    if ($TestVersion) {
        $env:PENDEVO_TEST_VERSION = $TestVersion
    } else {
        Remove-Item Env:PENDEVO_TEST_VERSION -ErrorAction SilentlyContinue
    }
    Write-Host "Building $Which ($Workspace) into $targetDir"
    Push-Location $Workspace
    try {
        rustup run $toolchain cargo build --locked -p pendevo -p pendevo-cli --features pendevo/release-test --target-dir $targetDir
        if ($LASTEXITCODE -ne 0) {
            throw "The $Which build failed (exit code $LASTEXITCODE)"
        }
    } finally {
        Pop-Location
        Remove-Item Env:PENDEVO_TEST_VERSION -ErrorAction SilentlyContinue
    }
}

try {
    if (-not $Only -or $Only -eq 'old') {
        Invoke-TestBuild $root 'old' ''
    }
    if (-not $Only -or $Only -eq 'new') {
        Invoke-TestBuild $root 'new' '9.9.9'
    }
    if (-not $Only -or $Only -eq 'oldest') {
        $refFile = Join-Path $root 'crates\core\tests\samples\release-0.1\oldest-kept-build.txt'
        $ref = (Get-Content $refFile -Raw).Trim()
        $commit = (git -C $root rev-parse "$ref^{commit}").Trim()
        if ($LASTEXITCODE -ne 0) {
            throw "The oldest kept build '$ref' is not in this repository; fetch it first."
        }
        $source = Join-Path $testBuilds 'oldest-src'
        $stamp = Join-Path $source '.pendevo-commit'
        $current = if (Test-Path $stamp) { (Get-Content $stamp -Raw).Trim() } else { '' }
        if ($current -ne $commit) {
            if (Test-Path $source) {
                Remove-Item -Recurse -Force $source
            }
            New-Item -ItemType Directory -Force -Path $testBuilds | Out-Null
            $archive = Join-Path $testBuilds 'oldest-src.zip'
            git -C $root archive --format=zip -o $archive $commit
            if ($LASTEXITCODE -ne 0) {
                throw "git archive of $commit failed (exit code $LASTEXITCODE)"
            }
            Expand-Archive -Path $archive -DestinationPath $source
            Remove-Item $archive
            Set-Content -Path $stamp -Value $commit
        }
        Write-Host "Oldest kept build: $ref ($commit)"
        Invoke-TestBuild $source 'oldest' ''
    }
} finally {
    & pwsh -NoProfile -File (Join-Path $root 'scripts\clean-target.ps1')
}
Write-Host 'The self-update test builds are ready.'
