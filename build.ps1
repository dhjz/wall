#Requires -Version 5.1
<#
  构建 + 打包便携版。
  用法：
    .\build.ps1              编译 release 并打包
    .\build.ps1 -ZipOnly     跳过编译，只用现有 exe 重新打包
#>
[CmdletBinding()]
param(
    [switch]$ZipOnly
)

$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot

if (-not $ZipOnly) {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw "未找到 cargo。请先安装 Rust：https://rustup.rs （默认 msvc 工具链），并安装 VS Build Tools 的「使用 C++ 的桌面开发」工作负载。"
    }

    Write-Host "==> cargo build --release" -ForegroundColor Cyan
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build 失败（exit $LASTEXITCODE）" }
}

$exe = Join-Path $PSScriptRoot 'target\release\wall.exe'
if (-not (Test-Path -LiteralPath $exe)) {
    throw "找不到 $exe，请先完整执行一次 .\build.ps1（不带 -ZipOnly）。"
}

# 结束本项目里正在运行的 wall，否则 dist\wall\wall.exe / WebView2Loader.dll 被锁，
# Remove-Item 会失败或只删掉一半文件。
$running = Get-Process wall -ErrorAction SilentlyContinue | Where-Object {
    $_.Path -and $_.Path.StartsWith($PSScriptRoot + '\', [StringComparison]::OrdinalIgnoreCase)
}
foreach ($p in $running) {
    Write-Host "==> 结束 wall.exe (PID $($p.Id))" -ForegroundColor Cyan
    & taskkill /PID $p.Id /T /F | Out-Null
}
if ($running) { Start-Sleep -Milliseconds 500 }

$dist = Join-Path $PSScriptRoot 'dist'
$stage = Join-Path $dist 'wall'

Write-Host "==> 组装 dist" -ForegroundColor Cyan
# 先备份配置：重新打包不应该把用户选的壁纸重置回默认。
$oldCfg = Join-Path $stage 'config.json'
$savedCfg = if (Test-Path -LiteralPath $oldCfg) { [IO.File]::ReadAllBytes($oldCfg) } else { $null }
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
if (Test-Path -LiteralPath $stage) {
    throw "无法删除 $stage，wall.exe 或 WebView2 可能仍在运行。"
}
New-Item -ItemType Directory -Path $stage -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $stage 'assets') -Force | Out-Null

Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'wall.exe')

# GNU 工具链的 wall.exe 动态导入 WebView2Loader.dll，必须和 exe 同级。
# 优先用本次编译产出的那一份（版本和 Cargo.lock 一致），找不到再退回 registry。
$loader = Get-ChildItem -Path (Join-Path $PSScriptRoot 'target\release\build\webview2-com-sys') `
    -Recurse -Filter 'WebView2Loader.dll' -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match '\\out\\x64\\' } |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1
if (-not $loader) {
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $loader = Get-ChildItem -Path (Join-Path $cargoHome 'registry\src') `
        -Recurse -Filter 'WebView2Loader.dll' -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match '\\x64\\' } |
        Sort-Object LastWriteTime -Descending |
        Select-Object -First 1
}
if (-not $loader) {
    throw "找不到 WebView2Loader.dll。GNU 工具链必须把它放到 wall.exe 同级；请先完成一次 cargo build --release。"
}
Copy-Item -LiteralPath $loader.FullName -Destination (Join-Path $stage 'WebView2Loader.dll')

Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'assets\settings') -Destination (Join-Path $stage 'assets\settings') -Recurse
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'assets\wallpapers') -Destination (Join-Path $stage 'assets\wallpapers') -Recurse
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'README.md') -Destination (Join-Path $stage 'README.md')

# 优先沿用上一次的配置；首次打包或没有旧配置时才写默认值。
$cfg = Join-Path $stage 'config.json'
if ($savedCfg) {
    [IO.File]::WriteAllBytes($cfg, $savedCfg)
} else {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'config.default.json') -Destination $cfg
}

$zip = Join-Path $dist 'wall-portable.zip'
Write-Host "==> 打包 $zip" -ForegroundColor Cyan
if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -CompressionLevel Optimal

$size = [math]::Round((Get-Item -LiteralPath $zip).Length / 1MB, 2)
Write-Host ""
Write-Host "完成：$zip ($size MB)" -ForegroundColor Green
Write-Host "解压后直接运行 wall.exe；exe 必须和 assets\ 目录待在一起。" -ForegroundColor DarkGray
