# Generates the ChummaTag Android launcher icon set (legacy, round and
# adaptive foreground layers) from one vector mark: a tag with a heart hole.
# Usage: powershell -File apps/mobile/rune/android/icon/make-icon.ps1
Add-Type -AssemblyName System.Drawing

$Res = Join-Path (Split-Path -Parent $PSScriptRoot) 'res'
$Bg = [System.Drawing.Color]::FromArgb(255, 8, 8, 10)     # app bg token, dark
$Ink = [System.Drawing.Color]::FromArgb(255, 245, 245, 247) # app text token, dark

function New-Canvas([int]$size, $clear) {
    $bmp = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
    $g.Clear($clear)
    return @{ Bitmap = $bmp; Graphics = $g }
}

function Save-Canvas($canvas, [string]$path) {
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $path) | Out-Null
    $canvas.Bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $canvas.Graphics.Dispose()
    $canvas.Bitmap.Dispose()
}

# Tag outline in unit space: tip at (-290, 0), body right edge x = 200.
function Get-TagPath {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $p.AddLine(-290, 0, -80, -130)
    $p.AddLine(-60, -130, 144, -130)
    $p.AddArc(88, -130, 112, 112, 270, 90)
    $p.AddLine(200, -74, 200, 74)
    $p.AddArc(88, 74, 112, 112, 0, 90)
    $p.AddLine(144, 130, -80, 130)
    $p.CloseFigure()
    return $p
}

# Heart in a 100 x 100 design space.
function Get-HeartPath {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $p.AddBezier(50, 95, 20, 70, 0, 45, 0, 30)
    $p.AddBezier(0, 30, 0, 10, 15, 0, 30, 0)
    $p.AddBezier(30, 0, 42, 0, 48, 7, 50, 12)
    $p.AddBezier(50, 12, 52, 7, 58, 0, 70, 0)
    $p.AddBezier(70, 0, 85, 0, 100, 10, 100, 30)
    $p.AddBezier(100, 30, 100, 45, 80, 70, 50, 95)
    $p.CloseFigure()
    return $p
}

function Draw-Mark($g, [double]$cx, [double]$cy, [double]$width, $ink) {
    $k = $width / 490.0
    $rot = -45.0 * [Math]::PI / 180.0
    $tag = Get-TagPath
    $m = New-Object System.Drawing.Drawing2D.Matrix
    # Matrix ops apply to points in reverse call order, so translate last.
    $m.Translate([float]$cx, [float]$cy)
    $m.Scale([float]$k, [float]$k)
    $m.Rotate(-45)
    $tag.Transform($m)

    # The heart hole rides the tag's -45 degree rotation; its width is fixed
    # in tag units so it always fits inside the pointed end.
    $heart = Get-HeartPath
    $hu = (66.0 * $k) / 100.0
    $hx = $cx + (-180.0 * $k) * [Math]::Cos($rot)
    $hy = $cy + (-180.0 * $k) * [Math]::Sin($rot)
    $hm = New-Object System.Drawing.Drawing2D.Matrix
    $hm.Translate([float]($hx - 50 * $hu), [float]($hy - 50 * $hu))
    $hm.Scale([float]$hu, [float]$hu)
    $heart.Transform($hm)

    # Alternate fill mode turns the inner heart into a real hole.
    $tag.AddPath($heart, $false)

    # Center on the real bounds, not the rotation origin, so the mark sits
    # optically centered in the icon.
    $b = $tag.GetBounds()
    $fix = New-Object System.Drawing.Drawing2D.Matrix
    $fix.Translate([float]($cx - ($b.X + $b.Width / 2)), [float]($cy - ($b.Y + $b.Height / 2)))
    $tag.Transform($fix)

    $inkBrush = New-Object System.Drawing.SolidBrush($ink)
    $g.FillPath($inkBrush, $tag)
    $inkBrush.Dispose(); $m.Dispose(); $hm.Dispose(); $fix.Dispose()
    $tag.Dispose(); $heart.Dispose()
}

function Get-RoundedRect([double]$x, [double]$y, [double]$w, [double]$h, [double]$r) {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = $r * 2
    $p.AddArc($x, $y, $d, $d, 180, 90)
    $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    return $p
}

# Legacy launcher icons: full square, drawn at each density bucket.
$densities = @{ 'mdpi' = 48; 'hdpi' = 72; 'xhdpi' = 96; 'xxhdpi' = 144; 'xxxhdpi' = 192 }
foreach ($d in $densities.Keys) {
    $s = $densities[$d]
    $c = New-Canvas $s ([System.Drawing.Color]::Transparent)
    $bgBrush = New-Object System.Drawing.SolidBrush($Bg)
    $rect = Get-RoundedRect 0 0 $s $s ($s * 0.22)
    $c.Graphics.FillPath($bgBrush, $rect)
    Draw-Mark $c.Graphics ($s / 2) ($s / 2) ($s * 0.62) $Ink
    Save-Canvas $c (Join-Path $Res "mipmap-$d\ic_launcher.png")

    $c = New-Canvas $s ([System.Drawing.Color]::Transparent)
    $c.Graphics.FillEllipse($bgBrush, 0, 0, $s, $s)
    Draw-Mark $c.Graphics ($s / 2) ($s / 2) ($s * 0.56) $Ink
    Save-Canvas $c (Join-Path $Res "mipmap-$d\ic_launcher_round.png")
    $bgBrush.Dispose(); $rect.Dispose()
}

# Adaptive foreground: transparent canvas, mark inside the 66dp safe zone.
$fg = @{ 'mdpi' = 108; 'hdpi' = 162; 'xhdpi' = 216; 'xxhdpi' = 324; 'xxxhdpi' = 432 }
foreach ($d in $fg.Keys) {
    $s = $fg[$d]
    $c = New-Canvas $s ([System.Drawing.Color]::Transparent)
    Draw-Mark $c.Graphics ($s / 2) ($s / 2) ($s * 0.46) $Ink
    Save-Canvas $c (Join-Path $Res "mipmap-$d\ic_launcher_foreground.png")
}

Write-Host "Icon set written to $Res"
