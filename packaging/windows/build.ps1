<#
.SYNOPSIS
    ImageViewer 를 릴리스 빌드하고, 포터블 exe · NSIS 설치 프로그램 · SHA256SUMS.txt 를 만든다.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1
    powershell -ExecutionPolicy Bypass -File packaging\windows\build.ps1 -SkipTests -SkipInstaller

    결과: artifacts\installer\ImageViewer-<버전>-portable.exe, ImageViewer-<버전>-setup.exe, SHA256SUMS.txt
    파일 이름은 v1.x(C# 판)와 같다. 자동 업데이트가 이 이름으로 파일을 찾는다.
#>
param(
    [string]$Version,
    [switch]$SkipTests,
    [switch]$SkipInstaller
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$artifacts = Join-Path $root "artifacts"
$publish = Join-Path $artifacts "publish\win-x64"
$installer = Join-Path $artifacts "installer"

if (-not $Version) {
    $cargo = Get-Content (Join-Path $root "Cargo.toml") -Encoding UTF8 -Raw
    if ($cargo -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw "Cargo.toml 에서 버전을 찾지 못했습니다." }
    $Version = $Matches[1]
}

Push-Location $root
try {
    if (-not $SkipTests) {
        Write-Host "== 테스트 실행" -ForegroundColor Cyan
        cargo test --workspace --locked
        if ($LASTEXITCODE -ne 0) { throw "테스트 실패" }
    }

    # C 런타임을 정적으로 넣어 VC++ 재배포 패키지 없이 실행되게 한다.
    Write-Host "== 릴리스 빌드 (v$Version)" -ForegroundColor Cyan
    $env:RUSTFLAGS = "-C target-feature=+crt-static"
    cargo build --release --locked -p iv-app
    if ($LASTEXITCODE -ne 0) { throw "빌드 실패" }
} finally {
    Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
    Pop-Location
}

# 실행 파일 이름은 v1.x(C# 판)와 같은 ImageViewer.exe (설치 폴더 · 탐색기 메뉴 · 포터블 교체가 이 이름을 쓴다).
if (Test-Path $publish) { Remove-Item $publish -Recurse -Force }
New-Item -ItemType Directory -Force $publish, $installer | Out-Null
$exe = Join-Path $publish "ImageViewer.exe"
Copy-Item (Join-Path $root "target\release\imageviewer.exe") $exe -Force
# 언어 파일 (설치 폴더의 lang). 한국어 · 영어는 실행 파일에도 들어 있어 포터블은 실행 파일 하나로 동작한다.
Copy-Item (Join-Path $root "lang") (Join-Path $publish "lang") -Recurse -Force

$portableExe = Join-Path $installer "ImageViewer-$Version-portable.exe"
Copy-Item $exe $portableExe -Force
Write-Host "== 포터블 실행 파일 -> $portableExe" -ForegroundColor Cyan
$releaseAssets = @($portableExe)

if (-not $SkipInstaller) {
    $makensis = @(
        "${env:ProgramFiles(x86)}\NSIS\makensis.exe",
        "$env:ProgramFiles\NSIS\makensis.exe"
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $makensis) { $makensis = (Get-Command makensis -ErrorAction SilentlyContinue).Source }

    if ($makensis) {
        Write-Host "== 설치 프로그램 생성 (NSIS, v$Version)" -ForegroundColor Cyan
        $numeric = ($Version -split '[-+]')[0]
        & $makensis /V2 /INPUTCHARSET UTF8 "/DVERSION=$Version" "/DVERSION_NUMERIC=$numeric" "/DPUBLISH_DIR=$publish" "/DOUT_DIR=$installer" (Join-Path $PSScriptRoot "ImageViewer.nsi")
        if ($LASTEXITCODE -ne 0) { throw "설치 프로그램 생성 실패" }
        $releaseAssets = @((Join-Path $installer "ImageViewer-$Version-setup.exe")) + $releaseAssets
    } else {
        Write-Warning "NSIS (makensis.exe) 를 찾지 못해 설치 프로그램 생성을 건너뜁니다. https://nsis.sourceforge.io"
    }
}

# 자동 업데이트용 확인값. 앱은 SHA256SUMS.txt.sig 를 앱에 들어 있는 공개키로 확인한 뒤에만 이 값을 믿는다.
$sumsFile = Join-Path $installer "SHA256SUMS.txt"
$sigFile = "$sumsFile.sig"
$lines = foreach ($file in $releaseAssets) {
    $hash = (Get-FileHash $file -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  $(Split-Path $file -Leaf)"
}
[IO.File]::WriteAllText($sumsFile, ($lines -join "`n") + "`n", (New-Object Text.UTF8Encoding $false))
Remove-Item $sigFile -ErrorAction SilentlyContinue

# 직접 배포할 때: 환경 변수 IMAGEVIEWER_UPDATE_SIGNING_KEY 에 서명 키(PEM) 경로를 넣으면 서명한다.
# (GitHub Actions 에서는 릴리스 단계가 모든 플랫폼 파일을 모아 따로 서명한다)
$signingKey = $env:IMAGEVIEWER_UPDATE_SIGNING_KEY
if ($signingKey) {
    $openssl = (Get-Command openssl -ErrorAction SilentlyContinue).Source
    if (-not $openssl) {
        $gitOpenssl = Join-Path $env:ProgramFiles "Git\usr\bin\openssl.exe"
        if (Test-Path $gitOpenssl) { $openssl = $gitOpenssl }
    }
    if (-not $openssl) { throw "openssl 을 찾지 못해 서명할 수 없습니다. (Git for Windows 에 들어 있습니다)" }

    $sigDer = "$sumsFile.der"
    & $openssl dgst -sha256 -sign $signingKey -out $sigDer $sumsFile
    if ($LASTEXITCODE -ne 0) { throw "SHA256SUMS.txt 서명 실패" }

    # 앱에 들어 있는 공개키(iv-update 의 PUBLIC_KEY)로 다시 확인한다 (키가 짝이 맞지 않으면 멈춘다).
    $lib = Get-Content (Join-Path $root "crates\iv-update\src\lib.rs") -Encoding UTF8 -Raw
    if ($lib -notmatch 'pub const PUBLIC_KEY: &str = "([^"]+)"') { throw "iv-update 에서 공개키를 찾지 못했습니다." }
    $pubDer = "$sumsFile.pub.der"
    [IO.File]::WriteAllBytes($pubDer, [Convert]::FromBase64String($Matches[1]))
    & $openssl dgst -sha256 -verify $pubDer -keyform DER -signature $sigDer $sumsFile
    $verified = $LASTEXITCODE -eq 0
    [IO.File]::WriteAllText($sigFile, [Convert]::ToBase64String([IO.File]::ReadAllBytes($sigDer)), (New-Object Text.UTF8Encoding $false))
    Remove-Item $sigDer, $pubDer -ErrorAction SilentlyContinue
    if (-not $verified) {
        Remove-Item $sigFile -ErrorAction SilentlyContinue
        throw "서명 키가 앱의 공개키(iv-update 의 PUBLIC_KEY)와 짝이 맞지 않습니다."
    }
    $releaseFiles = $releaseAssets + $sumsFile + $sigFile
} else {
    if (-not $env:GITHUB_ACTIONS) {
        Write-Warning "IMAGEVIEWER_UPDATE_SIGNING_KEY 가 없어 SHA256SUMS.txt 에 서명하지 않았습니다. 서명 없는 릴리스는 자동 업데이트되지 않습니다."
    }
    $releaseFiles = $releaseAssets + $sumsFile
}

Write-Host "== 릴리스에 올릴 파일 (v$Version)" -ForegroundColor Cyan
Get-Item $releaseFiles | Select-Object Name, Length | Format-Table -AutoSize
