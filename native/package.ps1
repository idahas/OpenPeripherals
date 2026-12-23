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
    cargo build --release --locked --bin OpenPeripherals
    if ($LASTEXITCODE -ne 0) { throw 'OpenPeripherals build failed.' }
    $zip = 'target/release/OpenPeripherals-Windows-x64.zip'
    Compress-Archive -Path 'target/release/OpenPeripherals.exe', $source, "$vendor/License.txt", '../LICENSE', 'THIRD_PARTY.md' -DestinationPath $zip -Force
    Get-Item $zip
} finally {
    Pop-Location
}
