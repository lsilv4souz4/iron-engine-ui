# Creates or updates the Iron Gallery shortcuts on the Desktop:
#   - "Iron Gallery - Tests": native version (release executable);
#   - "Iron Gallery Web": web version (starts a local server and opens Chrome/Edge).
# Runs from any folder: the paths come from this script.
# Build first:  cargo build --release -p iron-gallery
#               sh tools/build-web.sh        (only for the web shortcut)
param(
    [string]$Name = 'Iron Gallery - Tests',
    [string]$WebName = 'Iron Gallery Web',
    [switch]$SkipWeb
)
$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath($PSScriptRoot)
$exe = Join-Path $root 'target\release\iron-gallery.exe'
$icon = Join-Path $root 'examples\iron-gallery\assets\iron-gallery.ico'
$webLauncher = Join-Path $root 'run_gallery_web.bat'
$webBundle = Join-Path $root 'examples\iron-gallery\web\pkg\iron_gallery_bg.wasm'

if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw "Executable not found at '$exe'. Run first: cargo build --release -p iron-gallery"
}
if (-not (Test-Path -LiteralPath $icon -PathType Leaf)) {
    throw "Icon not found at '$icon'. Generate it with: powershell -File tools\make-icon.ps1 -Source <png> -Output '$icon'"
}

$desktop = [Environment]::GetFolderPath('Desktop')
$shell = New-Object -ComObject WScript.Shell

function Save-Shortcut($path, $target, $description, $windowStyle) {
    $shortcut = $shell.CreateShortcut($path)
    $shortcut.TargetPath = $target
    $shortcut.WorkingDirectory = $root
    $shortcut.Description = $description
    $shortcut.IconLocation = "$icon,0"
    $shortcut.WindowStyle = $windowStyle
    $shortcut.Save()
    Write-Host "Shortcut updated: $path -> $target"
}

Save-Shortcut (Join-Path $desktop ($Name + '.lnk')) $exe `
    'Gallery of iron-engine-ui components and animations' 1

if (-not $SkipWeb) {
    if (-not (Test-Path -LiteralPath $webBundle -PathType Leaf)) {
        throw "Web version not built at '$webBundle'. Run first: sh tools/build-web.sh (or use -SkipWeb)"
    }
    # Minimized server window: closing it stops the web gallery.
    Save-Shortcut (Join-Path $desktop ($WebName + '.lnk')) $webLauncher `
        'Iron Gallery in the browser (local server at 127.0.0.1:8765)' 7
}
