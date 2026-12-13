# 从 icons/wall.svg 生成 exe / 托盘需要的所有位图。
#
#   .\icons\render-icons.ps1
#
# 产物：
#   icons\icon-16.png … icon-256.png、icon-512.png   预览用
#   icons\wall.ico                                   多尺寸，windres 编译进 exe
#   icons\tray-64.rgba                               64×64 原始 RGBA，托盘 include_bytes!
#
# 依赖：Chrome（渲染 SVG）+ .NET System.Drawing（缩放/打包）。不需要 ImageMagick。

param(
    [string]$Chrome = 'C:\Program Files\Google\Chrome\Application\chrome.exe'
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$here = $PSScriptRoot
$svg = Join-Path $here 'wall.svg'
$master = Join-Path $here 'icon-512.png'
# Windows 实际会取这些尺寸：16（小图标/标题栏）、32（任务栏）、48（中图标）、256（大图标/高 DPI）。
# 中间尺寸（20/24/40/64/128）由系统按最近的尺寸缩放，肉眼几乎看不出差别，没必要全塞。
$sizes = @(16, 32, 48, 256)

if (-not (Test-Path $Chrome)) {
    throw "找不到 Chrome：$Chrome（SVG 需要它来渲染）"
}

# --- 1. 渲染 512 母图（透明背景） ------------------------------------------------
if (Test-Path $master) { Remove-Item $master -Force }
$url = 'file:///' + ($svg -replace '\\', '/')
# Chrome 会往 stderr 打一些无关的扩展告警，用 Start-Process 避免被 PowerShell 当错误。
Start-Process -FilePath $Chrome -NoNewWindow -Wait -ArgumentList @(
    '--headless=new',
    '--disable-gpu',
    '--hide-scrollbars',
    '--default-background-color=00000000',
    '--force-device-scale-factor=1',
    '--window-size=512,512',
    '--virtual-time-budget=2500',
    "--screenshot=$master",
    $url
)
if (-not (Test-Path $master)) { throw 'SVG 渲染失败：没有生成 icon-512.png' }

$masterBmp = [System.Drawing.Bitmap]::FromFile($master)
if ($masterBmp.Width -ne 512) {
    throw "母图尺寸不对：$($masterBmp.Width)x$($masterBmp.Height)（应为 512x512）"
}
"rendered 512x512, corner alpha = $($masterBmp.GetPixel(0, 0).A)"

# --- 2. 高质量缩放（逐级减半，避免直接 512→16 的锯齿） ---------------------------
function Scale-To([System.Drawing.Bitmap]$src, [int]$size) {
    $cur = $src
    $owned = $false
    while ($cur.Width -ge $size * 2) {
        $n = [Math]::Max($size, [int][Math]::Round($cur.Width / 2))
        $next = New-Object System.Drawing.Bitmap $n, $n, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $g = [System.Drawing.Graphics]::FromImage($next)
        $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
        $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
        $g.DrawImage($cur, 0, 0, $n, $n)
        $g.Dispose()
        if ($owned) { $cur.Dispose() }
        $cur = $next
        $owned = $true
    }
    if ($cur.Width -ne $size) {
        $next = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $g = [System.Drawing.Graphics]::FromImage($next)
        $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
        $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
        $g.DrawImage($cur, 0, 0, $size, $size)
        $g.Dispose()
        if ($owned) { $cur.Dispose() }
        $cur = $next
    }
    return $cur
}

# --- 3. 取像素（32bpp BGRA，行序自顶向下） ---------------------------------------
function Get-Pixels([System.Drawing.Bitmap]$bmp) {
    $rect = New-Object System.Drawing.Rectangle 0, 0, $bmp.Width, $bmp.Height
    $data = $bmp.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly,
        [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $bytes = New-Object byte[] ($data.Stride * $bmp.Height)
    [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)
    $bmp.UnlockBits($data)
    return @{ Bytes = $bytes; Stride = $data.Stride; Width = $bmp.Width; Height = $bmp.Height }
}

# ICO 里的 XOR 位图：BGRA，行倒序（DIB 自底向上）。
function Get-DibXor([System.Drawing.Bitmap]$bmp) {
    $p = Get-Pixels $bmp
    $row = $bmp.Width * 4
    $out = New-Object byte[] ($row * $bmp.Height)
    for ($y = 0; $y -lt $bmp.Height; $y++) {
        $src = ($bmp.Height - 1 - $y) * $p.Stride
        [Array]::Copy($p.Bytes, $src, $out, $y * $row, $row)
    }
    return , $out
}

# AND 掩码：1bit/px，1 表示透明；每行 4 字节对齐，自底向上。
function Get-DibAnd([System.Drawing.Bitmap]$bmp) {
    $p = Get-Pixels $bmp
    $rowBytes = [int](([Math]::Ceiling($bmp.Width / 8.0) + 3) -band -bnot 3)
    $out = New-Object byte[] ($rowBytes * $bmp.Height)
    for ($y = 0; $y -lt $bmp.Height; $y++) {
        $srcRow = ($bmp.Height - 1 - $y) * $p.Stride
        $dstRow = $y * $rowBytes
        for ($x = 0; $x -lt $bmp.Width; $x++) {
            $a = $p.Bytes[$srcRow + $x * 4 + 3]
            if ($a -lt 128) {
                # 注意不能用 [int]($x / 8)：PowerShell 的 [int] 会四舍五入（3.5→4）。
                $idx = $dstRow + ($x -shr 3)
                $out[$idx] = $out[$idx] -bor (1 -shl (7 - ($x -band 7)))
            }
        }
    }
    return , $out
}

# --- 4. 各尺寸 PNG + wall.ico -----------------------------------------------------
# 小尺寸（16/32/48）用经典 BMP 条目（体积极小且兼容性最好）；
# 256 用 PNG 压缩条目：windres 2.4x 支持，比 BMP 省 170KB+，资源管理器（Vista+）也认。
$bitmaps = @()
foreach ($s in $sizes) {
    $b = Scale-To $masterBmp $s
    $b.Save((Join-Path $here "icon-$s.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $bitmaps += $b
}

$entries = @()
foreach ($b in $bitmaps) {
    if ($b.Width -ge 128) {
        $png = [IO.File]::ReadAllBytes((Join-Path $here "icon-$($b.Width).png"))
        $entries += , @{ W = $b.Width; H = $b.Height; Data = $png }
        continue
    }

    $xor = Get-DibXor $b
    $and = Get-DibAnd $b

    $dib = New-Object System.IO.MemoryStream
    $dw = New-Object System.IO.BinaryWriter($dib)
    $dw.Write([UInt32]40)                 # biSize
    $dw.Write([Int32]$b.Width)            # biWidth
    $dw.Write([Int32]($b.Height * 2))     # biHeight（XOR+AND 两半）
    $dw.Write([UInt16]1)                  # biPlanes
    $dw.Write([UInt16]32)                 # biBitCount
    $dw.Write([UInt32]0)                  # BI_RGB
    $dw.Write([UInt32]($xor.Length + $and.Length))
    $dw.Write([Int32]0); $dw.Write([Int32]0)
    $dw.Write([UInt32]0); $dw.Write([UInt32]0)
    $dw.Write($xor)
    $dw.Write($and)
    $dw.Flush()
    $dibBytes = $dib.ToArray()
    $dw.Dispose(); $dib.Dispose()

    $entries += , @{ W = $b.Width; H = $b.Height; Data = $dibBytes }
}

$ms = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter($ms)
$bw.Write([UInt16]0)              # reserved
$bw.Write([UInt16]1)              # type = icon
$bw.Write([UInt16]$entries.Count)

$offset = 6 + 16 * $entries.Count
foreach ($e in $entries) {
    $bw.Write([byte]($(if ($e.W -ge 256) { 0 } else { $e.W })))
    $bw.Write([byte]($(if ($e.H -ge 256) { 0 } else { $e.H })))
    $bw.Write([byte]0)                    # colorCount
    $bw.Write([byte]0)                    # reserved
    $bw.Write([UInt16]1)                  # planes
    $bw.Write([UInt16]32)                 # bitCount
    $bw.Write([UInt32]$e.Data.Length)
    $bw.Write([UInt32]$offset)
    $offset += $e.Data.Length
}

foreach ($e in $entries) { $bw.Write([byte[]]$e.Data) }
$bw.Flush()
[IO.File]::WriteAllBytes((Join-Path $here 'wall.ico'), $ms.ToArray())
$bw.Dispose(); $ms.Dispose()

# --- 5. 托盘 64×64 原始 RGBA（Rust include_bytes! 直接喂给 tray-icon） ----------
$trayBmp = Scale-To $masterBmp 64
$tp = Get-Pixels $trayBmp
$rgba = New-Object byte[] ($trayBmp.Width * $trayBmp.Height * 4)
for ($i = 0; $i -lt $trayBmp.Width * $trayBmp.Height; $i++) {
    $s = $i * 4
    $rgba[$s] = $tp.Bytes[$s + 2]      # R <- B
    $rgba[$s + 1] = $tp.Bytes[$s + 1]  # G
    $rgba[$s + 2] = $tp.Bytes[$s]      # B <- R
    $rgba[$s + 3] = $tp.Bytes[$s + 3]  # A
}
[IO.File]::WriteAllBytes((Join-Path $here 'tray-64.rgba'), $rgba)

foreach ($b in $bitmaps) { $b.Dispose() }
if ($trayBmp -ne $masterBmp) { $trayBmp.Dispose() }
$masterBmp.Dispose()

$ico = Get-Item (Join-Path $here 'wall.ico')
"wall.ico: $([Math]::Round($ico.Length / 1024, 1)) KB, $($sizes.Count) sizes; tray-64.rgba: $($rgba.Length) bytes"
