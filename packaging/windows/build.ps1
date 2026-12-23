<#
Builds the Windows release: a portable zip, and an installer when NSIS is installed.
Usage: pwsh packaging/windows/build.ps1 [-Target x86_64-pc-windows-msvc]
#>
param([string]$Target = 'x86_64-pc-windows-msvc')
$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot/../.."
$version = (cargo metadata --manifest-path "$root/Cargo.toml" --no-deps --format-version 1 | ConvertFrom-Json).packages.Where({ $_.name -eq 'uyuflow-app' }).version
$arch = if ($Target -like 'aarch64*') { 'arm64' } else { 'x64' }
$dist = "$root/dist"
$stage = "$dist/uyuflow-$version-windows-$arch"

# No Visual C++ runtime needed on the target computer.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked --package uyuflow-app --target $Target --manifest-path "$root/Cargo.toml"
if ($LASTEXITCODE) { throw 'The build failed.' }

# Start empty, so that files of an earlier build do not get into the package.
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item "$root/target/$Target/release/uyuflow.exe", "$root/LICENSE", "$root/NOTICE.md", "$root/README.md", "$root/CHANGELOG.md" $stage
Copy-Item -Recurse -Force "$root/licenses", "$root/docs" $stage
Compress-Archive -Force "$stage/*" "$stage.zip"
Write-Host "Portable: $stage.zip"

$nsis = (Get-Command makensis -ErrorAction SilentlyContinue).Source ?? "${env:ProgramFiles(x86)}/NSIS/makensis.exe"
if (Test-Path $nsis) {
    & $nsis "/DVERSION=$version" "/DSTAGE=$stage" "/DOUT=$dist/uyuflow-$version-windows-$arch-setup.exe" "$PSScriptRoot/uyuflow.nsi"
    if ($LASTEXITCODE) { throw 'The installer could not be built.' }
} else {
    Write-Warning 'NSIS is not installed, so only the portable zip was built (winget install NSIS.NSIS).'
}
