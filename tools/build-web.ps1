# Builds the gallery for the browser.
#   tools/build-web.ps1 [-NoOpt] [-Symbols]
# Steps: cargo build (release-wasm profile) -> wasm-bindgen --target web ->
# wasm-opt -Oz (if present) -> examples/iron-gallery/web/pkg, plus .gz and .br
# to measure the transferred size. Requires: rustup target add
# wasm32-unknown-unknown and wasm-bindgen-cli 0.2.129 (the SAME version as in
# Cargo.lock): cargo install wasm-bindgen-cli --version =0.2.129 --locked
# -Symbols embeds the three Material Symbols fonts (+34 MB); without it the web
# gallery draws the SVG icons.
param([switch]$NoOpt, [switch]$Symbols)
# Continue: PowerShell 5.1 treats cargo's stderr output as an error with 'Stop'.
# Each native command has its exit code checked right after it.
$ErrorActionPreference = 'Continue'
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$pkg = Join-Path $root 'examples/iron-gallery/web/pkg'
$pinned = '0.2.129'
Push-Location $root
try {
    $cli = & wasm-bindgen --version 2>$null
    if ($LASTEXITCODE -ne 0 -or $cli -notmatch [regex]::Escape($pinned)) {
        throw "wasm-bindgen-cli $pinned is required (found: $cli). cargo install wasm-bindgen-cli --version =$pinned --locked"
    }
    # The web telemetry records the code revision (IRON_GIT_COMMIT).
    if (-not $env:IRON_GIT_COMMIT) {
        $commit = & git rev-parse --short=12 HEAD 2>$null
        if ($LASTEXITCODE -eq 0 -and $commit) { $env:IRON_GIT_COMMIT = "$commit".Trim() }
    }
    [string[]]$features = if ($Symbols) { @() } else { @('--no-default-features') }
    & cargo build -p iron-gallery --lib --target wasm32-unknown-unknown --profile release-wasm --locked @features
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed.' }
    if (Test-Path $pkg) { Remove-Item -Recurse -Force $pkg }
    & wasm-bindgen 'target/wasm32-unknown-unknown/release-wasm/iron_gallery_lib.wasm' --out-name iron_gallery --out-dir $pkg --target web --no-typescript --remove-name-section --remove-producers-section
    if ($LASTEXITCODE -ne 0) { throw 'wasm-bindgen failed.' }
    $wasm = Join-Path $pkg 'iron_gallery_bg.wasm'
    if (-not $NoOpt -and (Get-Command wasm-opt -ErrorAction SilentlyContinue)) {
        $before = (Get-Item $wasm).Length
        & wasm-opt -Oz --enable-bulk-memory --enable-reference-types --enable-sign-ext --enable-mutable-globals --enable-nontrapping-float-to-int --enable-multivalue -o "$wasm.opt" $wasm
        if ($LASTEXITCODE -ne 0) { throw 'wasm-opt failed.' }
        Move-Item -Force "$wasm.opt" $wasm
        Write-Host ("wasm-opt -Oz: {0:N0} -> {1:N0} bytes" -f $before, (Get-Item $wasm).Length)
    } elseif (-not $NoOpt) {
        Write-Host 'wasm-opt not found: skipping (optional; see crates/iron-host-web/README.md).'
    }
    # Transferred size: gzip -9 and brotli (Node's zlib includes brotli).
    $node = Get-Command node -ErrorAction SilentlyContinue
    if ($node) {
        $script = "const z=require('zlib'),fs=require('fs');const f=process.argv[1];const b=fs.readFileSync(f);const gz=z.gzipSync(b,{level:9});const br=z.brotliCompressSync(b,{params:{[z.constants.BROTLI_PARAM_QUALITY]:11,[z.constants.BROTLI_PARAM_SIZE_HINT]:b.length}});fs.writeFileSync(f+'.gz',gz);fs.writeFileSync(f+'.br',br);console.log('raw '+b.length+'  gzip '+gz.length+'  brotli '+br.length);"
        & node -e $script $wasm
    }
    Write-Host "Done: $pkg"
} finally {
    Pop-Location
}
