param([Parameter(Mandatory)][string]$Output)
# Original enamel stencil at print resolution. The packer applies corrosion.
Add-Type -AssemblyName System.Drawing
$canvas = [Drawing.Bitmap]::new(4096,4096)
$g = [Drawing.Graphics]::FromImage($canvas)
$g.SmoothingMode = 'AntiAlias'
$g.TextRenderingHint = 'AntiAliasGridFit'
$g.Clear([Drawing.Color]::FromArgb(225,219,206))
$black = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(22,21,17))
$red = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(145,35,16))
$yellow = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(241,172,26))
$tri = [Drawing.Point[]]@([Drawing.Point]::new(2048,140),[Drawing.Point]::new(1100,1490),[Drawing.Point]::new(2996,1490))
$g.FillPolygon($yellow, $tri)
$pen = [Drawing.Pen]::new($black,84)
$pen.LineJoin = 'Round'
$g.DrawPolygon($pen, $tri)
$g.TranslateTransform(2048,992)
$g.ScaleTransform(1,0.83)
foreach($a in 60,180,300){$g.FillPie($black,-495,-495,990,990,$a,60)}
$g.FillEllipse($yellow,-160,-160,320,320)
$g.FillEllipse($black,-112,-112,224,224)
$g.ResetTransform()
$pen.Width=12
$g.DrawLine($pen,310,2710,3786,2710)
$g.DrawRectangle($pen,65,65,3966,3966)
$font=[Drawing.Font]::new('Arial',503,[Drawing.FontStyle]::Bold,[Drawing.GraphicsUnit]::Pixel)
$format=[Drawing.StringFormat]::new()
$format.Alignment='Center'
foreach($line in @(@('ЯДЕРНЫЙ',1545,$black),@('ПОЛИГОН',2075,$black),@('ПРОХОД',2750,$red),@('ЗАПРЕЩЁН',3285,$red))){
    $g.DrawString($line[0],$font,$line[2],[Drawing.PointF]::new(2048,$line[1]),$format)
}
$canvas.Save([IO.Path]::GetFullPath($Output),[Drawing.Imaging.ImageFormat]::Png)
foreach($item in $pen,$black,$red,$yellow,$font,$format,$g,$canvas){$item.Dispose()}
