<#
.SYNOPSIS
    Builds vi-char-swap.asi (release) into .\dist\ and optionally deploys it to a runner mods folder.
.EXAMPLE
    .\build-and-deploy.ps1
    .\build-and-deploy.ps1 -DeployTo "C:\Path\To\Runner\mods"
#>
param(
    [string]$DeployTo = $env:VI_CHAR_SWAP_DEPLOY_DIR
)

$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath "$env:USERPROFILE\.cargo\bin") {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
}

$root = $PSScriptRoot
Push-Location (Join-Path $root 'source')
try {
    Write-Host '[1/2] Building vi_char_swap.dll (release)...' -ForegroundColor Cyan
    cargo build --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

$built = Join-Path $root 'source\target\release\vi_char_swap.dll'
$distDir = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $distDir | Out-Null
$outAsi = Join-Path $distDir 'vi-char-swap.asi'
Copy-Item -LiteralPath $built -Destination $outAsi -Force
Write-Host "[2/2] Built: $outAsi" -ForegroundColor Green

if ($DeployTo) {
    if (-not (Test-Path -LiteralPath $DeployTo)) {
        New-Item -ItemType Directory -Force $DeployTo | Out-Null
    }
    $oldMandy = Join-Path $DeployTo 'mandy-love.asi'
    if (Test-Path -LiteralPath $oldMandy) {
        Remove-Item -LiteralPath $oldMandy -Force
    }
    $dst = Join-Path $DeployTo 'vi-char-swap.asi'
    Copy-Item -LiteralPath $built -Destination $dst -Force
    Write-Host "[Deploy] Copied to: $dst" -ForegroundColor Green
}
