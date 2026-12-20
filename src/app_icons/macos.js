ObjC.import('AppKit')
function run() {
    const ws = $.NSWorkspace.sharedWorkspace
    const fm = $.NSFileManager.defaultManager
    const temp = fm.temporaryDirectory.URLByAppendingPathComponent($.NSUUID.UUID.UUIDString)
    const results = []
    if (!fm.createDirectoryAtURLWithIntermediateDirectoriesAttributesError(temp, false, null, null)) return ''
    try {
        const extensions = ObjC.unwrap($.NSProcessInfo.processInfo.environment.objectForKey('RUSTZONE_EXTENSIONS'))
        for (const ext of extensions.split(' ')) {
            try {
                const url = ext === 'link' ? $.NSURL.URLWithString('https://example.org') :
                    temp.URLByAppendingPathComponent('resource.' + ext)
                if (ext !== 'link' && !fm.createFileAtPathContentsAttributes(url.path, null, null)) continue
                const app = ws.URLForApplicationToOpenURL(url)
                if (!app || app.isNil()) continue
                const icon = ws.iconForFile(app.path)
                if (!icon || icon.isNil()) continue
                icon.size = $.NSMakeSize(96, 96)
                const tiff = icon.TIFFRepresentation
                if (!tiff || tiff.isNil()) continue
                const bitmap = $.NSBitmapImageRep.imageRepWithData(tiff)
                if (!bitmap || bitmap.isNil()) continue
                const png = bitmap.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $({}))
                if (!png || png.isNil()) continue
                results.push(ext + ' ' + ObjC.unwrap(png.base64EncodedStringWithOptions(0)))
            } catch (_) {
                continue
            }
        }
    } finally {
        fm.removeItemAtURLError(temp, null)
    }
    return results.join('\n')
}
