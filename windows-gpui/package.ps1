param(
    [string]$Version = '0.1.0',
    [switch]$SkipBuild,
    [switch]$SkipInstaller
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$manifest = Join-Path $root 'Cargo.toml'

# Optional local toolchain override for machines without cargo on PATH.
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    $rustRoot = $env:NOVAPLAY_RUST_ROOT
    if (-not $rustRoot) {
        throw '找不到 cargo。请安装 Rust 工具链，或设置 NOVAPLAY_RUST_ROOT 指向本地 Rust 工具链目录。'
    }
    $localCargo = Join-Path $rustRoot 'cargo\bin\cargo.exe'
    if (-not (Test-Path -LiteralPath $localCargo)) {
        throw '找不到 cargo。请安装 Rust 工具链，或设置 PATH 包含 cargo.exe。'
    }
    $env:CARGO_HOME = Join-Path $rustRoot 'cargo'
    $env:RUSTUP_HOME = Join-Path $rustRoot 'rustup'
    $env:PATH = "$(Split-Path -Parent $localCargo);$env:PATH"
    $temp = Join-Path (Split-Path -Parent $rustRoot) 'temp'
    New-Item -ItemType Directory -Force -Path $temp | Out-Null
    $env:TEMP = $temp
    $env:TMP = $temp
}

if (-not $SkipBuild) {
    & cargo build --release --manifest-path $manifest --bin novaplay
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
}

$exe = Join-Path $root 'target\release\novaplay.exe'
if (-not (Test-Path -LiteralPath $exe)) {
    throw "找不到 release 程序：$exe（请先去掉 -SkipBuild）"
}

$stage = Join-Path $root 'dist\NovaPlay-win-x64'
if (Test-Path -LiteralPath $stage) {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'novaplay.exe')

# Bundle mpv beside the app so find_mpv() can locate <exe dir>\mpv\mpv.exe.
$mpvSource = $env:NOVAPLAY_MPV_DIR
if (-not $mpvSource) {
    $mpvSource = Join-Path $env:LOCALAPPDATA 'NovaPlay\mpv'
}
$mpvExe = Join-Path $mpvSource 'mpv.exe'
if (-not (Test-Path -LiteralPath $mpvExe)) {
    throw "找不到 mpv.exe（$mpvExe）。可设置 NOVAPLAY_MPV_DIR 指向包含 mpv.exe 的目录。"
}
$mpvStage = Join-Path $stage 'mpv'
New-Item -ItemType Directory -Force -Path $mpvStage | Out-Null
foreach ($name in @('mpv.exe', 'd3dcompiler_43.dll', 'LICENSE-mpv.txt', 'LICENSE-mpv-GPL.txt', 'SOURCE.txt')) {
    $sourceFile = Join-Path $mpvSource $name
    if (Test-Path -LiteralPath $sourceFile) {
        Copy-Item -LiteralPath $sourceFile -Destination (Join-Path $mpvStage $name)
    }
}

Copy-Item -LiteralPath (Join-Path $root 'README.md') -Destination (Join-Path $stage 'README.md')
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $stage 'LICENSE')
Copy-Item -LiteralPath (Join-Path $root 'installer\app.ico') -Destination (Join-Path $stage 'app.ico')

$sizeKb = [int][Math]::Ceiling(
    ((Get-ChildItem -LiteralPath $stage -Recurse -File | Measure-Object -Property Length -Sum).Sum) / 1KB
)
Write-Output "Staged: $stage ($sizeKb KB)"

if ($SkipInstaller) {
    return
}

$nsis = Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'
if (-not (Test-Path -LiteralPath $nsis)) {
    $command = Get-Command makensis.exe -ErrorAction SilentlyContinue
    if ($command) { $nsis = $command.Source }
}
if (-not (Test-Path -LiteralPath $nsis)) {
    throw '找不到 NSIS 的 makensis.exe。请安装 NSIS 3.x。'
}

$installerDir = Join-Path $root 'installer'
$nsisScript = Join-Path $installerDir 'NovaPlay.nsi'
$outDir = Join-Path $root 'dist'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$outFile = Join-Path $outDir "NovaPlay-Setup-$Version-x64.exe"

Push-Location $installerDir
try {
    & $nsis "/DVERSION=$Version" "/DSTAGE=$stage" "/DOUT_FILE=$outFile" "/DSTAGE_SIZE_KB=$sizeKb" $nsisScript
    if ($LASTEXITCODE -ne 0) {
        throw "makensis 失败，exit $LASTEXITCODE"
    }
}
finally {
    Pop-Location
}

if (-not (Test-Path -LiteralPath $outFile)) {
    throw "安装包没有生成：$outFile"
}
$hash = (Get-FileHash -LiteralPath $outFile -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $(Split-Path -Leaf $outFile)" |
    Set-Content -LiteralPath "$outFile.sha256" -Encoding ascii
Write-Output "Installer: $outFile"
Write-Output "SHA256: $hash"
