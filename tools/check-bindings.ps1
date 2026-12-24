# Checks the iron-ffi C header/DLL and the Python bindings end to end.
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\check-bindings.ps1 [-Profile debug|release] [-TargetDir <dir>] [-RequirePython] [-RequireNode]
# Steps: cargo build -p iron-ffi -> locate iron_ffi.dll + import lib ->
# compile examples\hello.c with MSVC (warnings are errors) and run "hello --check" ->
# Python: examples\headless_check.py and unittest discover (IRON_FFI_DLL set).
# Node: bindings\node build.mjs (iron-js to wasm32 + wasm-bindgen) and node --test.
# Prints a PASS/FAIL/SKIP table; exits 1 if any step FAILs.
# Windows PowerShell 5.1 compatible. Native command stderr does not abort the script.
param(
    [ValidateSet('debug', 'release')][string]$Profile = 'release',
    [string]$TargetDir,
    [switch]$RequirePython,
    [switch]$RequireNode
)

$ErrorActionPreference = 'Continue'
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
if (-not $TargetDir) {
    if ($env:CARGO_TARGET_DIR) { $TargetDir = $env:CARGO_TARGET_DIR }
    else { $TargetDir = Join-Path $root 'target' }
}
$TargetDir = [IO.Path]::GetFullPath($TargetDir)
$results = New-Object System.Collections.ArrayList

function Add-Result([string]$step, [string]$status, [string]$detail) {
    [void]$results.Add([pscustomobject]@{ Step = $step; Status = $status; Detail = $detail })
    Write-Host ("[{0}] {1} {2}" -f $status, $step, $detail)
}

# 1. cargo build -p iron-ffi
$buildOk = $false
$cargo = Get-Command cargo -ErrorAction SilentlyContinue
if (-not $cargo) {
    Add-Result 'cargo build' 'FAIL' 'cargo not found on PATH'
} else {
    $env:CARGO_TARGET_DIR = $TargetDir
    $cargoArgs = @('build', '-p', 'iron-ffi')
    if ($Profile -eq 'release') { $cargoArgs += '--release' }
    Push-Location $root
    try {
        & cargo @cargoArgs
        $code = $LASTEXITCODE
    } finally {
        Pop-Location
    }
    if ($code -eq 0) {
        $buildOk = $true
        Add-Result 'cargo build' 'PASS' ("cargo build -p iron-ffi ({0}) -> {1}" -f $Profile, $TargetDir)
    } else {
        Add-Result 'cargo build' 'FAIL' ("exit code {0}" -f $code)
    }
}

# 2. Locate the DLL and its import library
$dll = Join-Path $TargetDir (Join-Path $Profile 'iron_ffi.dll')
$lib = Join-Path $TargetDir (Join-Path $Profile 'iron_ffi.dll.lib')
$artifactsOk = $false
if ($buildOk) {
    if ((Test-Path $dll) -and (Test-Path $lib)) {
        $artifactsOk = $true
        Add-Result 'locate dll' 'PASS' $dll
    } else {
        Add-Result 'locate dll' 'FAIL' ("missing: {0} or {1}" -f $dll, $lib)
    }
} else {
    Add-Result 'locate dll' 'SKIP' 'cargo build did not succeed'
}

# 3. C compile + hello --check
function Find-Vcvars {
    if ($env:IRON_VCVARS -and (Test-Path $env:IRON_VCVARS)) { return $env:IRON_VCVARS }
    $vswhere = 'C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path $vswhere) {
        $installs = & $vswhere -latest -products '*' -property installationPath
        foreach ($inst in @($installs)) {
            if (-not $inst) { continue }
            $candidate = Join-Path $inst 'VC\Auxiliary\Build\vcvars64.bat'
            if (Test-Path $candidate) { return $candidate }
        }
    }
    $editions = 'BuildTools', 'Community', 'Professional', 'Enterprise'
    foreach ($ed in $editions) {
        $candidate = "C:\Program Files (x86)\Microsoft Visual Studio\2022\$ed\VC\Auxiliary\Build\vcvars64.bat"
        if (Test-Path $candidate) { return $candidate }
    }
    return $null
}

$hasCl = [bool](Get-Command cl -ErrorAction SilentlyContinue)
$vcvars = $null
if (-not $hasCl) { $vcvars = Find-Vcvars }

if (-not $artifactsOk) {
    Add-Result 'compile hello.c' 'SKIP' 'DLL not available'
    Add-Result 'hello --check' 'SKIP' 'DLL not available'
} elseif (-not $hasCl -and -not $vcvars) {
    Add-Result 'compile hello.c' 'FAIL' 'cl not on PATH and vcvars64.bat not found (set IRON_VCVARS)'
    Add-Result 'hello --check' 'SKIP' 'hello.exe not built'
} else {
    $tmp = Join-Path $env:TEMP 'iron-check-bindings'
    if (Test-Path $tmp) { Remove-Item -Recurse -Force $tmp }
    New-Item -ItemType Directory -Force -Path $tmp | Out-Null
    $hello = Join-Path $tmp 'hello.exe'
    $include = Join-Path $root 'crates\iron-ffi\include'
    $source = Join-Path $root 'crates\iron-ffi\examples\hello.c'

    $lines = @('@echo off')
    if (-not $hasCl) {
        $lines += "call `"$vcvars`" >nul"
        $lines += 'if errorlevel 1 exit /b 1'
    }
    $lines += "cl /nologo /W4 /WX /I `"$include`" `"$source`" /Fe`"$hello`" /link `"$lib`""
    $lines += 'if errorlevel 1 exit /b 1'
    $buildCmd = Join-Path $tmp 'build.cmd'
    Set-Content -Path $buildCmd -Value $lines -Encoding ASCII

    Push-Location $tmp
    try {
        & cmd.exe /c "$buildCmd"
        $code = $LASTEXITCODE
    } finally {
        Pop-Location
    }
    if ($code -ne 0 -or -not (Test-Path $hello)) {
        Add-Result 'compile hello.c' 'FAIL' ("cl exit code {0}" -f $code)
        Add-Result 'hello --check' 'SKIP' 'hello.exe not built'
    } else {
        Add-Result 'compile hello.c' 'PASS' $hello
        Copy-Item -Force $dll (Join-Path $tmp 'iron_ffi.dll')
        & $hello --check
        $code = $LASTEXITCODE
        if ($code -eq 0) {
            Add-Result 'hello --check' 'PASS' 'exit 0'
        } else {
            Add-Result 'hello --check' 'FAIL' ("exit code {0}" -f $code)
        }
    }
}

# 4/5. Python bindings
$pyDir = Join-Path $root 'bindings\python'
$launcher = $null
$uvCmd = Get-Command uv -ErrorAction SilentlyContinue
if ($uvCmd) {
    $launcher = 'uv'; $uvPath = $uvCmd.Source
} elseif (Test-Path "$env:USERPROFILE\.local\bin\uv.exe") {
    $launcher = 'uv'; $uvPath = "$env:USERPROFILE\.local\bin\uv.exe"
}
if (-not $launcher) {
    $pyCmd = Get-Command python -ErrorAction SilentlyContinue
    if ($pyCmd) {
        & $pyCmd.Source -c "import sys" 2>$null | Out-Null
        if ($LASTEXITCODE -eq 0) { $launcher = 'python' }
    }
}
if (-not $launcher) {
    $pyLauncher = Get-Command py -ErrorAction SilentlyContinue
    if ($pyLauncher) {
        & $pyLauncher.Source -3 -c "import sys" 2>$null | Out-Null
        if ($LASTEXITCODE -eq 0) { $launcher = 'py' }
    }
}

function Invoke-Py([string[]]$pyArgs) {
    switch ($launcher) {
        'uv' { & $uvPath run --no-project --python 3.13 python @pyArgs | Out-Host }
        'python' { & python @pyArgs | Out-Host }
        'py' { & py -3 @pyArgs | Out-Host }
    }
    return $LASTEXITCODE
}

function Skip-Or-Fail([string]$step, [string]$why) {
    if ($RequirePython) { Add-Result $step 'FAIL' $why }
    else { Add-Result $step 'SKIP' $why }
}

if (-not $artifactsOk) {
    Skip-Or-Fail 'python headless_check' 'DLL not available'
    Skip-Or-Fail 'python unittest' 'DLL not available'
} elseif (-not $launcher) {
    Skip-Or-Fail 'python headless_check' 'no uv, python or py -3 found'
    Skip-Or-Fail 'python unittest' 'no uv, python or py -3 found'
} elseif (-not (Test-Path $pyDir)) {
    Add-Result 'python headless_check' 'FAIL' "missing $pyDir"
    Add-Result 'python unittest' 'FAIL' "missing $pyDir"
} else {
    $env:IRON_FFI_DLL = $dll
    Push-Location $pyDir
    try {
        $code = Invoke-Py @('examples/headless_check.py')
        if ($code -eq 0) { Add-Result 'python headless_check' 'PASS' "via $launcher" }
        else { Add-Result 'python headless_check' 'FAIL' ("exit code {0}" -f $code) }

        $code = Invoke-Py @('-m', 'unittest', 'discover', '-s', 'tests', '-v')
        if ($code -eq 0) { Add-Result 'python unittest' 'PASS' "via $launcher" }
        else { Add-Result 'python unittest' 'FAIL' ("exit code {0}" -f $code) }
    } finally {
        Pop-Location
    }
}

# 6/7. Node: the iron-js .wasm through bindings\node (build.mjs, then
# node --test). SKIP without node or wasm-bindgen, unless -RequireNode.
$nodeCmd = Get-Command node -ErrorAction SilentlyContinue
$bindgenCmd = Get-Command wasm-bindgen -ErrorAction SilentlyContinue
$nodeDir = Join-Path $root 'bindings\node'
if (-not $nodeCmd -or -not $bindgenCmd) {
    $why = if (-not $nodeCmd) { 'node not found' } else { 'wasm-bindgen not found' }
    if ($RequireNode) { Add-Result 'node build' 'FAIL' $why } else { Add-Result 'node build' 'SKIP' $why }
    Add-Result 'node test' 'SKIP' 'not built'
} else {
    Push-Location $nodeDir
    try {
        & $nodeCmd.Source build.mjs | Out-Host
        if ($LASTEXITCODE -eq 0) {
            Add-Result 'node build' 'PASS' 'iron-js wasm32 + wasm-bindgen --target nodejs'
            & $nodeCmd.Source --test | Out-Host
            if ($LASTEXITCODE -eq 0) { Add-Result 'node test' 'PASS' 'node --test' }
            else { Add-Result 'node test' 'FAIL' ("exit code {0}" -f $LASTEXITCODE) }
        } else {
            Add-Result 'node build' 'FAIL' ("exit code {0}" -f $LASTEXITCODE)
            Add-Result 'node test' 'SKIP' 'not built'
        }
    } finally {
        Pop-Location
    }
}

# The browser .d.ts against what the wasm packages export. Needs only
# node; also uses bindings\js\pkg-web when it has been built.
if (-not $nodeCmd) {
    Add-Result 'browser d.ts' 'SKIP' 'node not found'
} else {
    Push-Location (Join-Path $root 'bindings\js')
    try {
        & $nodeCmd.Source --test | Out-Host
        if ($LASTEXITCODE -eq 0) { Add-Result 'browser d.ts' 'PASS' 'node --test (bindings\js)' }
        else { Add-Result 'browser d.ts' 'FAIL' ("exit code {0}" -f $LASTEXITCODE) }
    } finally {
        Pop-Location
    }
}

Write-Host ''
$table = $results | Format-Table -AutoSize | Out-String
Write-Host $table.TrimEnd()

$failed = @($results | Where-Object { $_.Status -eq 'FAIL' }).Count
# What was built there is of use only to look into a failure.
$built = Join-Path $env:TEMP 'iron-check-bindings'
if ($failed -eq 0 -and (Test-Path $built)) { Remove-Item -Recurse -Force $built }
if ($failed -gt 0) { exit 1 }
exit 0
