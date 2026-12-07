# Builds everything that goes into a release, into dist/:
#   x-sniper.exe       the desktop app (one file, no install)
#   x-sniper-cli.zip   the terminal version with its word lists
#
#   powershell -ExecutionPolicy Bypass -File tools\package.ps1
#
# Needs Rust (https://rustup.rs). Python is only needed to rebuild word lists.

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root "dist"

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Rust isn't installed. Get it from https://rustup.rs and run this again."
}

New-Item -ItemType Directory -Force $dist | Out-Null

# desktop app. Rust bakes source file paths into the exe for error messages;
# rewriting them keeps your Windows username and folders out of the release.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
$env:RUSTFLAGS = "--remap-path-prefix=$cargoHome=cargo --remap-path-prefix=$root=x-sniper --remap-path-prefix=$env:USERPROFILE=home"
Push-Location (Join-Path $root "app\src-tauri")
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "target" }
    Copy-Item (Join-Path $target "release\x-sniper.exe") (Join-Path $dist "x-sniper.exe") -Force
} finally {
    Pop-Location
}

# terminal version: the script, its launchers and the word lists in one folder
$stage = Join-Path $dist "x-sniper-cli"
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item (Join-Path $root "cli\*") $stage -Exclude "config.json", "cookies.json", "x.json", "hits.txt", "checked.txt", "__pycache__"
Copy-Item (Join-Path $root "wordlists\*.tsv") $stage
$zip = Join-Path $dist "x-sniper-cli.zip"
Remove-Item $zip -ErrorAction SilentlyContinue
# Entries are added one by one with forward slashes: Windows PowerShell's own zip
# commands write backslashes into the paths, which breaks the zip on macOS and Linux.
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::Open($zip, "Create")
try {
    foreach ($file in Get-ChildItem $stage -File) {
        [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $file.FullName, "x-sniper-cli/$($file.Name)", "Optimal") | Out-Null
    }
} finally {
    $archive.Dispose()
}
Remove-Item -Recurse -Force $stage

Get-ChildItem $dist | Format-Table Name, @{ n = "MB"; e = { [math]::Round($_.Length / 1MB, 1) } }
