$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    $vendor = 'vendor/EqualizerAPO'
    $source = "$vendor/EqualizerAPO-src-1.4.2.zip"
    $installer = "$vendor/EqualizerAPO-x64-1.4.2.exe"
    if ((Get-FileHash $installer).Hash -ne '7403be7427bbe1936a40dded082829b6e217fc4f5990fee5cba501f0ae055afa') {
        throw 'Unexpected Equalizer APO installer.'
    }
    if ((Get-FileHash $source).Hash -ne 'bacd5c78be71f3aaab010684ab39f0e5c1bbb45fcd75cbb92c103a145a731dc4') {
        throw 'Unexpected Equalizer APO source archive.'
    }
    # Without the folders of this PC in the program. Kept apart from the ordinary build,
    # which would otherwise start over after every package.
    $before = $env:RUSTFLAGS, $env:CFLAGS
    $env:RUSTFLAGS = "-C target-feature=+crt-static --remap-path-prefix=$env:USERPROFILE=home --remap-path-prefix=$PSScriptRoot=perimate"
    $env:ADDON_RUSTFLAGS = $env:RUSTFLAGS
    # The same for the parts written in C.
    $env:CFLAGS = "/d1trimfile:$env:USERPROFILE\"
    try { cargo build --release --locked --bin Perimate --target-dir target/package -j 6 }
    finally { $env:RUSTFLAGS, $env:CFLAGS = $before; $env:ADDON_RUSTFLAGS = $null }
    if ($LASTEXITCODE -ne 0) { throw 'Perimate build failed.' }
    $exe = 'target/package/release/Perimate.exe'
    $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes("$PSScriptRoot/$exe"))
    if ($text.Contains($env:USERPROFILE) -or $text.Contains($env:USERPROFILE.Replace('\', '/'))) {
        throw 'The program contains the path of your user folder.'
    }
    $zip = 'target/package/Perimate-Windows-x64.zip'
    # Compress-Archive writes a zip that some scanners mistake for malware. The .NET zip writer
    # packs the same files without that false alarm.
    $stage = 'target/package/zip'
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    New-Item -ItemType Directory -Force -Path $stage | Out-Null
    Copy-Item -Path $exe, $source, "$vendor/License.txt", '../LICENSE', 'THIRD_PARTY.md' -Destination $stage
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    if (Test-Path $zip) { Remove-Item -Force $zip }
    [IO.Compression.ZipFile]::CreateFromDirectory(
        (Join-Path $PSScriptRoot $stage),
        (Join-Path $PSScriptRoot $zip),
        [IO.Compression.CompressionLevel]::Optimal,
        $false)
    Remove-Item -Recurse -Force $stage
    Get-Item $zip
} finally {
    Pop-Location
}
