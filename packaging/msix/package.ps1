# Run after cargo build --release --locked on Windows x64.
$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '../..')
$release = Join-Path $root 'target/release'
$cargo = Get-Content (Join-Path $root 'Cargo.toml') -Raw
if ($cargo -notmatch '(?m)^version\s*=\s*"(?<version>\d+\.\d+\.\d+)"\s*$') {
    throw 'The Store build needs a stable Cargo version in major.minor.patch form.'
}
$version = $Matches['version']

$makeAppx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" -File |
    Sort-Object { [version]$_.Directory.Parent.Name } -Descending |
    Select-Object -First 1
if (-not $makeAppx) {
    throw 'Install the Windows SDK with MakeAppx.exe before packaging RustZone.'
}

[xml]$manifest = Get-Content (Join-Path $PSScriptRoot 'AppxManifest.xml') -Raw
$manifest.Package.Identity.SetAttribute('Version', "$version.0")

$stage = Join-Path ([System.IO.Path]::GetTempPath()) "rustzone-msix-$([guid]::NewGuid())"
try {
    New-Item -ItemType Directory -Path (Join-Path $stage 'Assets') | Out-Null
    $manifest.Save((Join-Path $stage 'AppxManifest.xml'))
    Copy-Item -LiteralPath (Join-Path $release 'rustzone.exe'), (Join-Path $root 'LICENSE'), (Join-Path $root 'THIRD_PARTY_NOTICES.md') -Destination $stage
    Copy-Item (Join-Path $PSScriptRoot 'logo-*.png') -Destination (Join-Path $stage 'Assets')
    $output = Join-Path $release "RustZone-$version-x86_64.msix"
    & $makeAppx.FullName pack /o /d $stage /p $output
    if ($LASTEXITCODE -ne 0) {
        throw "MakeAppx failed with exit code $LASTEXITCODE."
    }
} finally {
    if (Test-Path -LiteralPath $stage) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
