$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Could not read Cargo metadata.' }
    $version = ($metadata.packages | Where-Object name -eq 'gridloom-desktop').version
    if (!$version) { throw 'Missing desktop package version.' }

    $compiler = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if (!$compiler) {
        $compiler = Get-Command "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
    }
    New-Item -ItemType Directory -Force target/dist | Out-Null
    magick assets/icon.png -define 'icon:auto-resize=256,128,64,48,32,16' target/GridLoom.ico
    if ($LASTEXITCODE -ne 0) { throw 'ImageMagick failed to generate the launcher icon.' }

    & $compiler.Source "/DAppVersion=$version" tools/packaging/gridloom.iss
    if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed to build the installer.' }
    Get-Item target/dist/GridLoom-Windows-x64.exe
} finally {
    Pop-Location
}
