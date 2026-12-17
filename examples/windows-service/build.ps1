param([string]$RsiPath)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
if (-not $RsiPath) {
    cargo build --release --locked --manifest-path (Join-Path $root 'Cargo.toml') --target-dir (Join-Path $root 'target')
    if ($LASTEXITCODE -ne 0) { throw 'RS Installer build failed' }
    $RsiPath = Join-Path $root 'target\release\rsi.exe'
}
$rsi = (Resolve-Path -LiteralPath $RsiPath).Path
$target = Join-Path $PSScriptRoot 'target'
$arch = 'x86_64-pc-windows-msvc'
cargo build --release --locked --manifest-path (Join-Path $PSScriptRoot 'Cargo.toml') --target $arch --target-dir $target
if ($LASTEXITCODE -ne 0) { throw 'Service build failed' }

$payload = Join-Path $PSScriptRoot 'payload'
New-Item -ItemType Directory -Force -Path $payload | Out-Null
Copy-Item -LiteralPath (Join-Path $target "$arch\release\rsi-service-example.exe") -Destination $payload
& $rsi build $PSScriptRoot --both
if ($LASTEXITCODE -ne 0) { throw 'MSI build failed' }
