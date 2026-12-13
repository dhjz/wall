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

$dist = Join-Path $PSScriptRoot 'dist'
$stage = Join-Path $dist 'wall'

Write-Host "==> 组装 dist" -ForegroundColor Cyan
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
New-Item -ItemType Directory -Path $stage -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $stage 'assets') -Force | Out-Null

Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'wall.exe')
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'assets\settings') -Destination (Join-Path $stage 'assets\settings') -Recurse
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'assets\wallpapers') -Destination (Join-Path $stage 'assets\wallpapers') -Recurse
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'README.md') -Destination (Join-Path $stage 'README.md')

# 首次运行时若不存在，程序也会自己生成；这里预置一份方便用户直接改。
$cfg = Join-Path $stage 'config.json'
if (-not (Test-Path -LiteralPath $cfg)) {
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
