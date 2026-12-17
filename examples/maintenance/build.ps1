param([string]$RsiPath)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
if (-not $RsiPath) {
    cargo build --release --locked --manifest-path (Join-Path $root 'Cargo.toml') --target-dir (Join-Path $root 'target')
    if ($LASTEXITCODE) { throw 'RS Installer build failed' }
    $RsiPath = Join-Path $root 'target\release\rsi.exe'
}
$rsi = (Resolve-Path -LiteralPath $RsiPath).Path
$project = Join-Path $PSScriptRoot 'project'
$id = 'dev.pnpcrow.rsi-maintenance-demo'
if (!(Test-Path -LiteralPath $project)) {
    & $rsi init $project --name 'RS Maintenance Demo' --id $id | Out-Null
    if ($LASTEXITCODE) { throw 'Demo creation failed' }
}
$manifest = Join-Path $project 'installer.json'
$original = Get-Content -LiteralPath $manifest -Raw -Encoding UTF8 | ConvertFrom-Json
if ($original.app.id -ne $id -or $original.script -ne 'hooks.js' -or $original.package_format -ne 'exe') {
    throw 'Unexpected project, refusing to change it.'
}
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'hooks.js') -Destination (Join-Path $project 'hooks.js') -Force
foreach ($version in '1.0.0','2.0.0') {
    $patch = @{app=@{version=$version;publisher='pnpcrow'};settings=@{files=@('settings.json')}}
    $patch | ConvertTo-Json -Depth 5 -Compress | & $rsi apply $project | Out-Null
    if ($LASTEXITCODE) { throw 'Project update failed' }
    & $rsi build $project --both
    if ($LASTEXITCODE) { throw 'Demo build failed' }
}
