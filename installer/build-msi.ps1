param(
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root

try {
    $cargo = Get-Content (Join-Path $root 'Cargo.toml') -Raw
    if ($cargo -match 'version\s*=\s*"([^"]+)"') {
        $version = $matches[1]
    } else {
        throw 'Could not parse version from Cargo.toml'
    }

    if (-not $SkipBuild) {
        Write-Host "Building vela $version (release)..." -ForegroundColor Cyan
        cargo build --release
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release failed ($LASTEXITCODE)"
        }
    }

    $exePath = Join-Path $root 'target\release\vela.exe'
    if (-not (Test-Path $exePath)) {
        throw "Executable not found: $exePath"
    }

    $wixCmd = Get-Command wix -ErrorAction SilentlyContinue
    if (-not $wixCmd) {
        Write-Warning 'WiX CLI (wix) is not installed. Install with: dotnet tool install --global wix'
        exit 1
    }

    $distDir = Join-Path $root 'dist'
    New-Item -ItemType Directory -Force -Path $distDir | Out-Null
    $outMsi = Join-Path $distDir "Vela-$version-x64.msi"
    $wxsPath = Join-Path $PSScriptRoot 'vela.wxs'

    Write-Host "Packaging $outMsi..." -ForegroundColor Cyan
    wix build $wxsPath -d ProductVersion=$version -d ExePath=$exePath -arch x64 -o $outMsi
    if ($LASTEXITCODE -ne 0) {
        throw "wix build failed ($LASTEXITCODE)"
    }

    Write-Host "MSI built successfully: $outMsi" -ForegroundColor Green
} finally {
    Pop-Location
}
