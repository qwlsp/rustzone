Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
using System.Text;
public static class Associations {
    [DllImport("Shlwapi.dll", CharSet = CharSet.Unicode)]
    public static extern int AssocQueryString(uint flags, uint kind, string association,
        string verb, StringBuilder result, ref uint length);
}
'@
foreach ($ext in $env:RUSTZONE_EXTENSIONS.Split(' ')) {
    try {
        $association = ".$ext"
        $flags = 0
        if ($ext -eq 'link') { $association = 'https'; $flags = 0x1000 }
        $path = [Text.StringBuilder]::new(32768)
        [uint32]$length = $path.Capacity
        # ASSOCSTR_EXECUTABLE for the default open verb
        if ([Associations]::AssocQueryString($flags, 2, $association, 'open', $path, [ref]$length) -ne 0) { continue }
        $exe = $path.ToString()
        if ($exe -notmatch '^[a-z]:\\' -or $exe -match '\\(rundll32|ApplicationFrameHost|OpenWith)\.exe$') { continue }
        $icon = [Drawing.Icon]::ExtractAssociatedIcon($exe)
        $bitmap = $icon.ToBitmap()
        $stream = [IO.MemoryStream]::new()
        $bitmap.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
        Write-Output "$ext $([Convert]::ToBase64String($stream.ToArray()))"
        $stream.Dispose()
        $bitmap.Dispose()
        $icon.Dispose()
    } catch { continue }
}
