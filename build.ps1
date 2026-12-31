
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot

$cargo = Get-Command cargo.exe -ErrorAction SilentlyContinue
if ($cargo) {
    $cargo = $cargo.Source
} else {
    $cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
}
if (-not (Test-Path -LiteralPath $cargo)) {
    throw 'Установите Rust через rustup и инструменты сборки C++ для Visual Studio.'
}

& $cargo build --release --locked
if ($LASTEXITCODE -ne 0) { throw 'Сборка плеера завершилась ошибкой.' }
$metadata = & $cargo metadata --locked --format-version 1 --no-deps | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'Не удалось определить каталог сборки.' }
$source = Join-Path $metadata.target_directory 'release\waven-custom.exe'
$dist = Join-Path $PSScriptRoot 'dist'
New-Item -ItemType Directory -Force -Path $dist | Out-Null
$destination = Join-Path $dist 'Waven Custom.exe'
Copy-Item -LiteralPath $source -Destination $destination -Force
Write-Output $destination
