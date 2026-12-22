# Rebuild the multi-resolution Windows icons from the same vector geometry.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationCore, WindowsBase
$dest = Join-Path $PSScriptRoot '..\assets\icons'
New-Item -ItemType Directory -Force -Path $dest | Out-Null
function Get-IconFrame([int]$Size, [bool]$Setup) {
    $drawing = [Windows.Media.DrawingVisual]::new()
    $dc = $drawing.RenderOpen()
    $dc.PushTransform([Windows.Media.ScaleTransform]::new($Size / 256.0, $Size / 256.0))
    $silver = [Windows.Media.LinearGradientBrush]::new([Windows.Media.Color]'#FFFFFF',[Windows.Media.Color]'#AAAEB8',72)
    $ink = [Windows.Media.LinearGradientBrush]::new([Windows.Media.Color]'#323339',[Windows.Media.Color]'#08080B',70)
    $rim = [Windows.Media.LinearGradientBrush]::new([Windows.Media.Color]'#E6E7EA',[Windows.Media.Color]'#858690',90)
    $dc.DrawRoundedRectangle($rim,$null,[Windows.Rect]::new(6,6,244,244),58,58)
    if ($Setup) {
        $dc.DrawRoundedRectangle($ink,$null,[Windows.Rect]::new(10,10,236,236),54,54)
        $dc.DrawGeometry($silver,$null,[Windows.Media.Geometry]::Parse('M 114,48 H 142 V 129 L 175,96 195,116 128,183 61,116 81,96 114,129 Z'))
        $dc.DrawRoundedRectangle($silver,$null,[Windows.Rect]::new(56,194,144,18),7,7)
    } else {
        $dc.DrawRoundedRectangle($silver,$null,[Windows.Rect]::new(9,9,238,238),55,55)
        $dc.DrawGeometry($ink,$null,[Windows.Media.Geometry]::Parse('M 48,81 L 68,61 135,128 68,195 48,175 95,128 Z'))
        $dc.DrawRoundedRectangle($ink,$null,[Windows.Rect]::new(126,171,80,24),6,6)
        if ($Size -ge 24) {
            foreach ($point in @(@(150,72),@(185,72),@(150,107),@(185,107))) {
                $dc.DrawRoundedRectangle($ink,$null,[Windows.Rect]::new($point[0],$point[1],20,20),4,4)
            }
        }
    }
    $dc.Pop()
    $dc.Close()
    $bmp = [Windows.Media.Imaging.RenderTargetBitmap]::new($Size,$Size,96,96,[Windows.Media.PixelFormats]::Pbgra32)
    $bmp.Render($drawing)
    $png = [Windows.Media.Imaging.PngBitmapEncoder]::new()
    $png.Frames.Add([Windows.Media.Imaging.BitmapFrame]::Create($bmp))
    $ms = [IO.MemoryStream]::new()
    $png.Save($ms)
    return ,$ms.ToArray()
}
foreach ($name in 'asciify','setup') {
    $sizes = @(16,20,24,32,40,48,64,96,128,256)
    $frames = foreach ($size in $sizes) { Get-IconFrame $size ($name -eq 'setup') }
    $writer = [IO.BinaryWriter]::new([IO.File]::Create((Join-Path $dest "$name.ico")))
    try {
        $writer.Write([uint16]0)
        $writer.Write([uint16]1)
        $writer.Write([uint16]$sizes.Count)
        $offset = 6 + 16 * $sizes.Count
        for ($i=0; $i -lt $sizes.Count; $i++) {
            $writer.Write([byte]($sizes[$i] % 256))
            $writer.Write([byte]($sizes[$i] % 256))
            $writer.Write([uint16]0)
            $writer.Write([uint16]1)
            $writer.Write([uint16]32)
            $writer.Write([int]$frames[$i].Length)
            $writer.Write([int]$offset)
            $offset += $frames[$i].Length
        }
        foreach ($frame in $frames) { $writer.Write([byte[]]$frame) }
    } finally { $writer.Dispose() }
    [IO.File]::WriteAllBytes((Join-Path $dest "$name.png"),$frames[-1])
}
