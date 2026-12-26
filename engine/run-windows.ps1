param(
    [ValidateSet("run", "test", "snapshot")][string]$Action = "run",
    [string]$File,
    [string]$Url
)

$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
$rust = Join-Path $root "werkzeuge/rust/portable/bin"
$llvm = Join-Path $root "werkzeuge/llvm-mingw/llvm-mingw-20261215-ucrt-x86_64/bin"
$env:PATH = "$rust;$llvm;$env:PATH"
$env:CARGO_HOME = Join-Path $root "bau/engine-cargo"
$env:CARGO_TARGET_DIR = Join-Path $root "bau/engine-target"
$env:CARGO_BUILD_JOBS = "2"
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = Join-Path $llvm "x86_64-w64-mingw32-clang.exe"
$env:CC_x86_64_pc_windows_gnu = $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER
$env:AR_x86_64_pc_windows_gnu = Join-Path $llvm "llvm-ar.exe"
$gccLibs = Join-Path $root "bau/engine-gcc-libs"
New-Item -ItemType Directory -Force $gccLibs | Out-Null
foreach ($lib in "libgcc.a", "libgcc_eh.a") {
    Copy-Item -LiteralPath (Join-Path $root "werkzeuge/rust/portable/lib/rustlib/x86_64-pc-windows-gnu/lib/self-contained/$lib") -Destination $gccLibs -Force
}
$env:RUSTFLAGS = "-C link-self-contained=no -L native=$gccLibs"
$cargo = Join-Path $rust "cargo.exe"
if (!(Test-Path $cargo) -or !(Test-Path $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER)) {
    throw "Portable Rust and LLVM-MinGW are required. See README.md."
}
Push-Location $PSScriptRoot
try {
    if ($Action -eq "test") {
        & $cargo test --workspace --locked -- --test-threads=2
    } elseif ($Action -eq "snapshot") {
        if (!$File) { throw "Provide a snapshot output path with -File." }
        & $cargo run --locked -p marder-browser -- --snapshot $File
    } elseif ($File -and $Url) {
        throw "Choose either -File or -Url."
    } elseif ($File) {
        & $cargo run --locked -p marder-browser -- --file $File
    } elseif ($Url) {
        & $cargo run --locked -p marder-browser -- --url $Url
    } else {
        & $cargo run --locked -p marder-browser
    }
    if ($LASTEXITCODE) { throw "Cargo exited with code $LASTEXITCODE." }
} finally {
    Pop-Location
}
