param([string]$RsiPath)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..\..')).Path
if (-not $RsiPath) {
    cargo build --release --locked --manifest-path (Join-Path $root 'Cargo.toml') --target-dir (Join-Path $root 'target')
    if ($LASTEXITCODE -ne 0) { throw 'RS Installer build failed' }
    $RsiPath = Join-Path $root 'target\release\rsi.exe'
}
$rsi = (Resolve-Path -LiteralPath $RsiPath).Path
$payload = Join-Path $PSScriptRoot 'payload'
$guides = Join-Path $payload 'docs'
New-Item -ItemType Directory -Force -Path (Join-Path $guides 'docs') | Out-Null

# Preserve the README links and reject stale files in the packaged directory.
$files = @('README.md', 'docs\studio.png', 'docs\msi-service.png', 'docs\repair.png', 'docs\rollback.png', 'docs\settings.png', 'docs\autoupdate.png',
           'docs\welcome.png', 'docs\classic.png', 'docs\studio-poster.png', 'docs\studio-setup.png', 'docs\project-icon.png',
           'docs\controls-resizable.png', 'docs\controls-fixed.png', 'docs\grip.png', 'docs\grip-hover.png',
           'docs\eula-studio.png', 'docs\eula.png', 'docs\eula-accepted.png', 'docs\languages.png', 'docs\translations.png', 'docs\progress.png',
           'docs\restart-app.png', 'docs\startup-script.png', 'docs\startup-fresh.png',
           'docs\migration-settings.png', 'docs\migration-wizard.png')
$files += Get-ChildItem -LiteralPath (Join-Path $root 'docs') -Filter '*.md' -File |
    ForEach-Object { Join-Path 'docs' $_.Name }
$destinations = $files | ForEach-Object { Join-Path $guides $_ }
Get-ChildItem -LiteralPath $guides -File -Recurse -Force | ForEach-Object {
    if ($_.FullName -notin $destinations) { throw "Unexpected guide file: $($_.FullName)" }
}
foreach ($file in $files) {
    Copy-Item -LiteralPath (Join-Path $root $file) -Destination (Join-Path $guides $file) -Force
}
Copy-Item -LiteralPath $rsi -Destination (Join-Path $payload 'rsi.exe') -Force
& $rsi build $PSScriptRoot --both
if ($LASTEXITCODE -ne 0) { throw 'Studio MSI build failed' }
