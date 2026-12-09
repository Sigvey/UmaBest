$ErrorActionPreference = "Stop"

$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (-not (Test-Path (Join-Path $cargoBin "cargo.exe"))) {
    throw "cargo.exe not found at $cargoBin"
}

$extraPaths = @($cargoBin)
$winGetPkg = Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Packages"
if (Test-Path $winGetPkg) {
    $llvmBin = Get-ChildItem -Path $winGetPkg -Directory -Filter "MartinStorsjo.LLVM-MinGW*" -ErrorAction SilentlyContinue |
        ForEach-Object { Get-ChildItem -Path $_.FullName -Directory -ErrorAction SilentlyContinue } |
        ForEach-Object { Join-Path $_.FullName "bin" } |
        Where-Object { Test-Path (Join-Path $_ "x86_64-w64-mingw32-clang.exe") } |
        Select-Object -First 1
    if ($llvmBin) {
        $extraPaths += $llvmBin
    }
}
$env:PATH = ($extraPaths -join ";") + ";" + $env:PATH

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$target = "x86_64-pc-windows-gnullvm"
$builtExe = Join-Path $root "target\$target\release\umabest.exe"
$outExe = Join-Path $root "UmaBest.exe"

Write-Host "Building UmaBest (Rust / eframe native GUI)..."
Push-Location $root
try {
    & cargo build --release --target $target --offline
    if ($LASTEXITCODE -ne 0) {
        & cargo build --release --target $target
    }
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo build failed with exit code $LASTEXITCODE"
    }
}
finally {
    Pop-Location
}

if (-not (Test-Path $builtExe)) {
    throw "Built binary not found: $builtExe"
}

Copy-Item -Path $builtExe -Destination $outExe -Force
Write-Host "Successfully built: $outExe"
