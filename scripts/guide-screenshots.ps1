# Takes every screen the user guide uses and saves it to docs\guide\images\ as a PNG, all
# scaled to one width (1100 px). The app screens come from the app's design-preview mode
# (sample data, no real folder or name); the start page is a web page, so it comes from its own
# HTML rendered by design\render.ps1.
# Usage (from the repository root):
#   powershell -ExecutionPolicy Bypass -File scripts\guide-screenshots.ps1 [-Only projects-hero]
# Needs: the pinned Rust toolchain, Microsoft Edge (for the start page).
param([string]$Only = "")
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $root
Add-Type -AssemblyName System.Drawing

$width = 1100
$toolchain = "1.100.1-x86_64-pc-windows-msvc"
$images = Join-Path $root "docs\guide\images"
$scratch = Join-Path $root "target\preview\guide"
New-Item -ItemType Directory -Force -Path $images, $scratch | Out-Null

# The list: file name, source, screen id, and where the guide uses it.
# Source "app" = design-preview mode (--preview <screen>); "html" = design\screens\<screen>-*.html
# rendered by design\render.ps1.
$screens = @(
    @{ Name = "projects-hero";          Source = "app";  Screen = "1.1fh"; Page = "README.md (large picture), projects.md" },
    @{ Name = "new-project";            Source = "app";  Screen = "1.4";  Page = "README.md, projects.md" },
    @{ Name = "start-page";             Source = "html"; Screen = "6.1";  Page = "README.md, projects.md" },
    @{ Name = "databases-postgresql";   Source = "app";  Screen = "2.1p"; Page = "README.md, databases.md" },
    @{ Name = "databases-mysql";          Source = "app";  Screen = "2.1";  Page = "databases.md" },
    @{ Name = "databases-many";           Source = "app";  Screen = "2.1g"; Page = "databases.md" },
    @{ Name = "databases-slow-start";     Source = "app";  Screen = "2.1t"; Page = "databases.md" },
    @{ Name = "databases-connection-strip"; Source = "app"; Screen = "2.1c"; Page = "databases.md" },
    @{ Name = "databases-mongodb";        Source = "app";  Screen = "2.1mb"; Page = "databases.md" },
    @{ Name = "databases-meilisearch";    Source = "app";  Screen = "2.1sb"; Page = "databases.md" },
    @{ Name = "add-instance";             Source = "app";  Screen = "2.2";  Page = "databases.md" },
    @{ Name = "create-database";          Source = "app";  Screen = "2.3";  Page = "databases.md" },
    @{ Name = "create-user";              Source = "app";  Screen = "2.4";  Page = "databases.md" },
    @{ Name = "edit-access";              Source = "app";  Screen = "2.5";  Page = "databases.md" },
    @{ Name = "reset-password";           Source = "app";  Screen = "2.6";  Page = "databases.md" },
    @{ Name = "import-database";          Source = "app";  Screen = "2.7e"; Page = "databases.md" },
    @{ Name = "instance-config";          Source = "app";  Screen = "2.8";  Page = "databases.md" },
    @{ Name = "remove-instance";          Source = "app";  Screen = "2.9";  Page = "databases.md" },
    @{ Name = "share-qr";               Source = "app";  Screen = "1.1r"; Page = "README.md, projects.md" },
    @{ Name = "components";             Source = "app";  Screen = "3.2";  Page = "README.md, components-services-settings.md" },
    @{ Name = "terminal-path-command";  Source = "app";  Screen = "5.1h"; Page = "README.md, components-services-settings.md, command.md" },
    @{ Name = "first-run";              Source = "app";  Screen = "1.1h"; Page = "getting-started.md" },
    @{ Name = "project-page";           Source = "app";  Screen = "1.3";  Page = "projects.md" },
    @{ Name = "settings";               Source = "app";  Screen = "4.1";  Page = "components-services-settings.md" },
    @{ Name = "update-confirm";         Source = "app";  Screen = "4.2";  Page = "getting-started.md" },
    @{ Name = "install-proxy";          Source = "app";  Screen = "0.1";  Page = "getting-started.md" },
    @{ Name = "update-available";       Source = "app";  Screen = "4.1f"; Page = "getting-started.md" },
    @{ Name = "old-build-notice";       Source = "app";  Screen = "1.1q"; Page = "getting-started.md" },
    @{ Name = "project-list-filter";    Source = "app";  Screen = "1.1d"; Page = "projects.md" },
    @{ Name = "project-menu";           Source = "app";  Screen = "1.2";  Page = "projects.md" },
    @{ Name = "new-project-blank-php";  Source = "app";  Screen = "1.4g"; Page = "projects.md" },
    @{ Name = "new-project-blank-node"; Source = "app";  Screen = "1.4b"; Page = "projects.md" },
    @{ Name = "new-project-laravel";    Source = "app";  Screen = "1.4f"; Page = "projects.md" },
    @{ Name = "new-project-start-with"; Source = "app";  Screen = "1.4c"; Page = "projects.md" },
    @{ Name = "project-blank-not-set-up"; Source = "app"; Screen = "1.1g"; Page = "projects.md" },
    @{ Name = "project-tab-runtime";    Source = "app";  Screen = "1.3b"; Page = "projects.md" },
    @{ Name = "project-tab-php";        Source = "app";  Screen = "1.3h"; Page = "projects.md" },
    @{ Name = "project-tab-node";       Source = "app";  Screen = "1.3c"; Page = "projects.md" },
    @{ Name = "project-tab-logs";       Source = "app";  Screen = "1.3d"; Page = "projects.md" },
    @{ Name = "project-tab-behaviour";  Source = "app";  Screen = "1.3f"; Page = "projects.md" },
    @{ Name = "project-live-reload";    Source = "app";  Screen = "1.3v";  Page = "projects.md" },
    @{ Name = "project-live-reload-on"; Source = "app";  Screen = "1.3vb"; Page = "projects.md" },
    @{ Name = "project-tab-proxy";      Source = "app";  Screen = "1.3q"; Page = "projects.md" },
    @{ Name = "project-runtime-start-with"; Source = "app"; Screen = "1.3j"; Page = "projects.md" },
    @{ Name = "on-start-commands";      Source = "app";  Screen = "1.5";  Page = "projects.md" },
    @{ Name = "duplicate-project";      Source = "app";  Screen = "1.7";  Page = "projects.md" },
    @{ Name = "delete-project";         Source = "app";  Screen = "1.6b"; Page = "projects.md" },
    @{ Name = "project-check-band";     Source = "app";  Screen = "1.3o"; Page = "projects.md" },
    @{ Name = "project-check-dialog";   Source = "app";  Screen = "1.3p"; Page = "projects.md" },
    @{ Name = "parked-folders-list";    Source = "app";  Screen = "1.1u"; Page = "projects.md" },
    @{ Name = "settings-parked-folders"; Source = "app"; Screen = "4.1l"; Page = "projects.md" },
    @{ Name = "settings-web-and-domains"; Source = "app"; Screen = "4.1c"; Page = "projects.md" },
    @{ Name = "settings-dns-rule";      Source = "app";  Screen = "4.1o"; Page = "projects.md" },
    @{ Name = "settings-local-https";   Source = "app";  Screen = "4.1j"; Page = "projects.md" },
    @{ Name = "share-dialog";           Source = "app";  Screen = "1.8b"; Page = "projects.md" },
    @{ Name = "components-checking";      Source = "app";  Screen = "3.2c"; Page = "components-services-settings.md" },
    @{ Name = "components-check-failed";  Source = "app";  Screen = "3.2d"; Page = "components-services-settings.md" },
    @{ Name = "install-component";        Source = "app";  Screen = "3.3";  Page = "components-services-settings.md" },
    @{ Name = "install-component-old-build"; Source = "app"; Screen = "3.3b"; Page = "components-services-settings.md" },
    @{ Name = "install-component-installing"; Source = "app"; Screen = "3.3c"; Page = "components-services-settings.md" },
    @{ Name = "services";                 Source = "app";  Screen = "3.1";  Page = "components-services-settings.md" },
    @{ Name = "services-mailpit-build";   Source = "app";  Screen = "3.1b"; Page = "components-services-settings.md" },
    @{ Name = "service-log";              Source = "app";  Screen = "3.4";  Page = "components-services-settings.md" },
    @{ Name = "terminal-path";            Source = "app";  Screen = "5.1";  Page = "components-services-settings.md" },
    @{ Name = "terminal-path-pipe-taken"; Source = "app";  Screen = "5.1p"; Page = "components-services-settings.md" },
    @{ Name = "quit-pendevo";             Source = "app";  Screen = "quit"; Page = "components-services-settings.md" },
    @{ Name = "stopping-services";        Source = "app";  Screen = "closing"; Page = "components-services-settings.md" },
    @{ Name = "stopping-services-limit";  Source = "app";  Screen = "closing-limit"; Page = "components-services-settings.md" },
    @{ Name = "leftovers";                Source = "app";  Screen = "leftovers"; Page = "components-services-settings.md" },
    @{ Name = "orphans";                  Source = "app";  Screen = "orphans"; Page = "components-services-settings.md" },
    @{ Name = "toasts";                   Source = "app";  Screen = "toasts"; Page = "components-services-settings.md" },
    @{ Name = "settings-new-projects";    Source = "app";  Screen = "4.1b"; Page = "components-services-settings.md" },
    @{ Name = "settings-ports-and-network"; Source = "app"; Screen = "4.1d"; Page = "components-services-settings.md" },
    @{ Name = "settings-changed-elsewhere"; Source = "app"; Screen = "4.1e"; Page = "components-services-settings.md" },
    @{ Name = "settings-sharing";         Source = "app";  Screen = "sharing"; Page = "components-services-settings.md" },
    @{ Name = "settings-folder-warnings"; Source = "app";  Screen = "4.1w"; Page = "getting-started.md" },
    @{ Name = "project-logs-high-rate";   Source = "app";  Screen = "1.3er"; Page = "projects.md" },
    @{ Name = "new-project-wordpress";    Source = "app";  Screen = "1.4wp"; Page = "projects.md" },
    @{ Name = "new-project-nextjs";       Source = "app";  Screen = "1.4nx"; Page = "projects.md" },
    @{ Name = "new-project-nuxt";         Source = "app";  Screen = "1.4nu"; Page = "projects.md" },
    @{ Name = "new-project-vite";         Source = "app";  Screen = "1.4vi"; Page = "projects.md" },
    @{ Name = "new-project-existing-folder"; Source = "app"; Screen = "1.4ex"; Page = "projects.md" },
    @{ Name = "project-shared";           Source = "app";  Screen = "1.3n"; Page = "projects.md" },
    @{ Name = "databases-empty";          Source = "app";  Screen = "2.1n"; Page = "databases.md" },
    @{ Name = "root-password";            Source = "app";  Screen = "2.6r"; Page = "databases.md" },
    @{ Name = "delete-user";              Source = "app";  Screen = "2.1du"; Page = "databases.md" },
    @{ Name = "import-no-user";           Source = "app";  Screen = "2.7f"; Page = "databases.md" },
    @{ Name = "tray-menu";                Source = "app";  Screen = "tray"; Page = "components-services-settings.md" }
)

# Saves a PNG scaled to the guide width.
function Save-Scaled([string]$from, [string]$to) {
    $source = [System.Drawing.Image]::FromFile($from)
    try {
        $height = [int][Math]::Round($source.Height * $width / $source.Width)
        $bitmap = New-Object System.Drawing.Bitmap($width, $height)
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        $graphics.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $graphics.DrawImage($source, 0, 0, $width, $height)
        $graphics.Dispose()
        $bitmap.Save($to, [System.Drawing.Imaging.ImageFormat]::Png)
        $bitmap.Dispose()
    } finally {
        $source.Dispose()
    }
}

foreach ($entry in $screens) {
    if ($Only -and $entry.Name -ne $Only) { continue }
    $target = Join-Path $images ($entry.Name + ".png")
    $raw = Join-Path $scratch ($entry.Name + ".png")
    if ($entry.Source -eq "app") {
        & rustup run $toolchain cargo run -q -p pendevo --features design-preview -- `
            --preview $entry.Screen --screenshot $raw
        if ($LASTEXITCODE -ne 0) { throw "Preview of screen $($entry.Screen) failed." }
    } else {
        & powershell -ExecutionPolicy Bypass -File (Join-Path $root "design\render.ps1") -Only $entry.Screen | Out-Null
        $rendered = Get-ChildItem (Join-Path $root "design\png") -Filter ($entry.Screen + "-*.png") | Select-Object -First 1
        if (-not $rendered) { throw "No render for screen $($entry.Screen)." }
        Copy-Item $rendered.FullName $raw -Force
    }
    Save-Scaled $raw $target
    Write-Host ("{0} <- {1} {2} ({3} KB)" -f $entry.Name, $entry.Source, $entry.Screen, [int]((Get-Item $target).Length / 1KB))
}

# Keep target\debug, target\release and target\tmp under their size limits.
& pwsh -NoProfile -File (Join-Path $root "scripts\clean-target.ps1")
