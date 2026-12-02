# Renders every design screen to design\png\ with Microsoft Edge (headless). No Node or Playwright needed.
# Usage (from the repository root):  powershell -ExecutionPolicy Bypass -File design\render.ps1 [-Only 1.3d]
param([string]$Only = "")
$ErrorActionPreference = "Stop"
$edge = @(
  "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe",
  "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) { throw "Microsoft Edge not found." }
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$out = Join-Path $root "png"
New-Item -ItemType Directory -Force -Path $out | Out-Null
Get-ChildItem (Join-Path $root "screens") -Filter *.html | ForEach-Object {
  $num = $_.BaseName.Split("-")[0]
  if ($Only -and $num -ne $Only) { return }
  $html = Get-Content $_.FullName -Raw
  $size = "1100x640"
  if ($html -match 'name="pendevo-size" content="(\d+x\d+)"') { $size = $Matches[1] }
  $w, $h = $size.Split("x")
  $png = Join-Path $out ($_.BaseName + ".png")
  $url = "file:///" + ($_.FullName -replace "\\", "/")
  # Edge writes harmless warnings to stderr, which "Stop" would turn into an error.
  $ErrorActionPreference = "Continue"
  & $edge --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=1 `
    "--window-size=$w,$h" "--screenshot=$png" $url 2>$null | Out-Null
  Write-Host "$num -> $png"
}
