# Builds the `iron-web` package (mountScreen) for the browser into
# bindings/js/pkg-web. Equivalent of build-iron-web.sh.
#   tools/build-iron-web.ps1 [-NoOpt]
# Requires wasm-bindgen-cli 0.2.129 (the Cargo.lock version):
#   cargo install wasm-bindgen-cli --version =0.2.129 --locked
param([switch]$NoOpt)
$ErrorActionPreference = 'Continue'
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$pkg = Join-Path $root 'bindings/js/pkg-web'
$pinned = '0.2.129'
Push-Location $root
try {
    $cli = & wasm-bindgen --version 2>$null
    if ($LASTEXITCODE -ne 0 -or $cli -notmatch [regex]::Escape($pinned)) {
        throw "wasm-bindgen-cli $pinned is required (found: $cli). cargo install wasm-bindgen-cli --version =$pinned --locked"
    }
    & cargo build -p iron-web --lib --target wasm32-unknown-unknown --profile release-wasm --locked
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed.' }
    if (Test-Path $pkg) { Remove-Item -Recurse -Force $pkg }
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
    $wasm = Join-Path $target 'wasm32-unknown-unknown/release-wasm/iron_web.wasm'
    & wasm-bindgen $wasm --out-name iron_web --out-dir $pkg --target web --no-typescript --remove-name-section --remove-producers-section
    if ($LASTEXITCODE -ne 0) { throw 'wasm-bindgen failed.' }
    $bg = Join-Path $pkg 'iron_web_bg.wasm'
    if (-not $NoOpt -and (Get-Command wasm-opt -ErrorAction SilentlyContinue)) {
        & wasm-opt -Oz --enable-bulk-memory --enable-reference-types --enable-sign-ext --enable-mutable-globals --enable-nontrapping-float-to-int --enable-multivalue -o "$bg.opt" $bg
        if ($LASTEXITCODE -eq 0) { Move-Item -Force "$bg.opt" $bg }
    }
    Write-Host "iron-web: $pkg ($((Get-Item $bg).Length) bytes of .wasm)"
} finally {
    Pop-Location
}
