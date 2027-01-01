# Windows-only asset conversion. Commit the outputs so Linux builds need no SDK.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$dir = Join-Path $PSScriptRoot '..\crates\rv-ui-rune\assets'
$source = [Drawing.Bitmap]::new((Join-Path $dir 'RocketViewer-Q.png'))
$frames = [ordered]@{}
try {
    foreach ($s in 16,20,24,32,40,48,64,96,128,256,512,1024) {
        $bitmap = [Drawing.Bitmap]::new($s,$s)
        $g = [Drawing.Graphics]::FromImage($bitmap)
        $buf = [IO.MemoryStream]::new()
        try {
            $g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $g.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::Half
            $g.DrawImage($source,0,0,$s,$s)
            $bitmap.Save($buf,[Drawing.Imaging.ImageFormat]::Png)
            [IO.File]::WriteAllBytes("$dir\rocketviewer-$s.png",$buf.ToArray())
            if ($s -gt 256) { continue }
            if ($s -eq 256) {
                $frames["$s"] = $buf.ToArray()
                continue
            }
            # Bitmap ICO entries use bottom-up BGRA followed by a DWORD-aligned AND mask.
            $buf.SetLength(0)
            $writer = [IO.BinaryWriter]::new($buf)
            foreach ($value in @(40,$s,($s*2),2097153,0,($s*$s*4),0,0,0,0)) { $writer.Write([int]$value) }
            $stride = [int]([Math]::Ceiling($s/32)*4)
            $mask = [byte[]]::new($stride*$s)
            for ($y=0; $y -lt $s; $y++) {
                for ($x=0; $x -lt $s; $x++) {
                    $color = $bitmap.GetPixel($x,($s-1-$y))
                    $writer.Write($color.ToArgb())
                    if (!$color.A) { $mask[$stride*$y+($x -shr 3)] = $mask[$stride*$y+($x -shr 3)] -bor (128 -shr ($x%8)) }
                }
            }
            $writer.Write($mask)
            $frames["$s"] = $buf.ToArray()
            $writer.Dispose()
        } finally { $g.Dispose(); $bitmap.Dispose(); $buf.Dispose() }
    }
    $ico = [IO.BinaryWriter]::new([IO.File]::Create("$dir\rocketviewer.ico"))
    try {
        $ico.Write([int]65536)
        $ico.Write([uint16]$frames.Count)
        $offset = 6+16*$frames.Count
        foreach ($size in $frames.Keys) {
            $ico.Write([int](([int]$size%256)*257))
            $ico.Write([int]2097153)
            $ico.Write($frames[$size].Length)
            $ico.Write([int]$offset)
            $offset += $frames[$size].Length
        }
        foreach ($data in $frames.Values) { $ico.Write($data) }
    } finally { $ico.Dispose() }

    # WiX artwork uses the standard 493 x 312 welcome and 493 x 58 banner layouts.
    foreach ($height in 312,58) {
        $bitmap = [Drawing.Bitmap]::new(493,$height,[Drawing.Imaging.PixelFormat]::Format24bppRgb)
        $g = [Drawing.Graphics]::FromImage($bitmap)
        try {
            $g.Clear([Drawing.Color]::White)
            $g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            if ($height -eq 312) {
                $brush = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(45,5,72))
                $g.FillRectangle($brush,0,0,164,312)
                $brush.Dispose()
                $g.DrawImage($source,8,73,148,148)
            } else { $g.DrawImage($source,430,0,56,56) }
            $bitmap.Save("$dir\wizard-$height.bmp",[Drawing.Imaging.ImageFormat]::Bmp)
        } finally { $g.Dispose(); $bitmap.Dispose() }
    }
} finally { $source.Dispose() }
