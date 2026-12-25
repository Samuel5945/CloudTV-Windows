param(
    [string]$Output = (Join-Path $PSScriptRoot '..\artifacts\screenshots'),
    [int]$TimeoutSeconds = 900
)

$ErrorActionPreference = 'Stop'

$bin = Join-Path $PSScriptRoot '..\CloudTv.Desktop\bin\x64\Debug\net10.0-windows10.0.19041.0\win-x64'
$exe = [System.IO.Path]::GetFullPath((Join-Path $bin 'CloudTv.exe'))
if (-not (Test-Path $exe)) {
    throw '还没构建 Debug 版本。请先在 windows 目录运行：pwsh .\build.ps1'
}

$outputPath = [System.IO.Path]::GetFullPath($Output)
New-Item -ItemType Directory -Force -Path $outputPath | Out-Null
Get-ChildItem $outputPath -File -ErrorAction SilentlyContinue |
    Where-Object { $_.Extension -in '.png', '.json', '.txt' } |
    Remove-Item -Force

$log = Join-Path (Split-Path -Parent $exe) 'startup.log'
Remove-Item $log -ErrorAction SilentlyContinue

$commandLine = '"' + $exe + '" --smoke "' + $outputPath + '"'
$launch = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = $commandLine }
if ($launch.ReturnValue -ne 0 -or -not $launch.ProcessId) {
    throw "无法启动 CloudTv.exe（Win32_Process.Create 返回 $($launch.ReturnValue)）。"
}
$processId = [int]$launch.ProcessId
$deadline = (Get-Date).AddSeconds($TimeoutSeconds)
$liveCaptured = $false

while ((Get-Process -Id $processId -ErrorAction SilentlyContinue) -and (Get-Date) -lt $deadline) {
    Start-Sleep -Milliseconds 200
    if (-not $liveCaptured -and (Test-Path $log)) {
        if (Select-String -Path $log -SimpleMatch 'Captured 16-player.png' -Quiet) {
            # The in-app renderer cannot see the video surface. Grab the real
            # window pixels during the short hold that follows that capture.
            Start-Sleep -Milliseconds 500
            & (Join-Path $PSScriptRoot 'capture-live-window.ps1') `
                -ProcessId $processId `
                -Output (Join-Path $outputPath '16-player-live.png')
            $liveCaptured = $true
        }
    }
}

if (Get-Process -Id $processId -ErrorAction SilentlyContinue) {
    try { Stop-Process -Id $processId -Force } catch { }
    throw "冒烟测试在 $TimeoutSeconds 秒内没有结束。"
}

$reportPath = Join-Path $outputPath 'smoke-report.json'
if (-not (Test-Path $reportPath)) {
    throw '没有生成 smoke-report.json。'
}

# The live window capture is the canonical player screenshot; the in-app
# RenderTargetBitmap version cannot contain the hardware video surface.
$livePath = Join-Path $outputPath '16-player-live.png'
if (Test-Path $livePath) {
    Copy-Item $livePath (Join-Path $outputPath '16-player.png') -Force
}

$report = Get-Content $reportPath -Raw -Encoding UTF8 | ConvertFrom-Json
$failed = @($report.checks | Where-Object { -not $_.Pass })
if (-not $report.passed -or $failed.Count -gt 0) {
    $failed | Format-List
    throw '冒烟测试存在失败项。'
}

Write-Output "Smoke passed: $($report.checks.Count) checks, $($report.screenshots.Count) screenshots -> $outputPath"
