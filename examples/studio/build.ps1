# Run from a PowerShell prompt. All inputs come from this checkout.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
Push-Location -LiteralPath $root
try {
    cargo build --locked --release
    if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }
    $exe = Join-Path $root 'target\release\rsi.exe'
    $payload = Join-Path $PSScriptRoot 'payload'
    $guides = Join-Path $payload 'docs'
    New-Item -ItemType Directory -Force -Path $guides | Out-Null
    Copy-Item -LiteralPath $exe -Destination $payload
    Copy-Item -LiteralPath 'README.md' -Destination $guides
    Copy-Item -LiteralPath 'docs' -Destination $guides -Recurse -Force
    & $exe build $PSScriptRoot --both
    if ($LASTEXITCODE -ne 0) { throw 'Installer build failed' }
} finally {
    Pop-Location
}
