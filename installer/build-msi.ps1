param(
    [switch]$SkipBuild,
    [switch]$Portable,
    [switch]$SkipMsi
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
    $iconPath = Join-Path $root 'assets\vela.ico'
    if (-not (Test-Path $exePath)) {
        throw "Executable not found: $exePath"
    }

    $distDir = Join-Path $root 'dist'
    New-Item -ItemType Directory -Force -Path $distDir | Out-Null

    $artifacts = @()

    if ($Portable) {
        $stageDir = Join-Path $distDir "Vela-$version-windows-x64"
        $zipPath = Join-Path $distDir "Vela-$version-windows-x64.zip"
        if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
        if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
        New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
        Copy-Item $exePath (Join-Path $stageDir 'vela.exe')
        foreach ($doc in @('README.md', 'LICENSE', 'CHANGELOG.md')) {
            $docPath = Join-Path $root $doc
            if (Test-Path $docPath) { Copy-Item $docPath (Join-Path $stageDir $doc) }
        }
        Write-Host "Packaging $zipPath..." -ForegroundColor Cyan
        Compress-Archive -Path "$stageDir\*" -DestinationPath $zipPath -CompressionLevel Optimal
        Remove-Item -Recurse -Force $stageDir
        Copy-Item $exePath (Join-Path $distDir 'vela.exe') -Force
        $artifacts += $zipPath
        $artifacts += (Join-Path $distDir 'vela.exe')
        Write-Host "Portable ZIP built successfully: $zipPath" -ForegroundColor Green
    }

    if (-not $SkipMsi) {
        $wixCmd = Get-Command wix -ErrorAction SilentlyContinue
        if (-not $wixCmd) {
            Write-Warning 'WiX CLI (wix) is not installed. Install with: dotnet tool install --global wix'
            if (-not $Portable) { exit 1 }
        } else {
            $outMsi = Join-Path $distDir "Vela-$version-x64.msi"
            $wxsPath = Join-Path $PSScriptRoot 'vela.wxs'

            Write-Host "Packaging $outMsi..." -ForegroundColor Cyan
            wix build $wxsPath -d ProductVersion=$version -d ExePath=$exePath -d IconPath=$iconPath -arch x64 -o $outMsi
            if ($LASTEXITCODE -ne 0) {
                throw "wix build failed ($LASTEXITCODE)"
            }
            $artifacts += $outMsi
            Write-Host "MSI built successfully: $outMsi" -ForegroundColor Green
        }
    }

    if ($artifacts.Count -gt 0) {
        $sumFile = Join-Path $distDir 'SHA256SUMS.txt'
        $lines = foreach ($file in $artifacts) {
            $hash = (Get-FileHash -Path $file -Algorithm SHA256).Hash.ToLower()
            $name = Split-Path -Leaf $file
            "$hash  $name"
        }
        Set-Content -Path $sumFile -Value $lines -Encoding ascii
        Write-Host "Checksums written: $sumFile" -ForegroundColor Green
    }
} finally {
    Pop-Location
}
