# Runs cargo with the project's toolchain, then keeps target\debug, target\release and target\tmp
# under their size limits (scripts\clean-target.ps1). Run it from anywhere:
#   powershell -ExecutionPolicy Bypass -File scripts\build.ps1
#       builds the release exes: cargo build --release -p pendevo -p pendevo-cli
#   powershell -ExecutionPolicy Bypass -File scripts\build.ps1 <cargo arguments>
#       any cargo command, for example: test -p pendevo-core
#                                       run -p pendevo --features design-preview -- --preview 1.3d
# The exit code is cargo's. The cleanup runs even when cargo fails.
$Toolchain = "1.100.1-x86_64-pc-windows-msvc"

$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $root

$cargoArgs = @($args)
if ($cargoArgs.Count -eq 0) {
    $cargoArgs = @("build", "--release", "-p", "pendevo", "-p", "pendevo-cli")
}

Write-Host ("cargo " + ($cargoArgs -join " ")) -ForegroundColor Cyan
& rustup run $Toolchain cargo @cargoArgs
$cargoExit = $LASTEXITCODE

& pwsh -NoProfile -File (Join-Path $root "scripts\clean-target.ps1")

exit $cargoExit
