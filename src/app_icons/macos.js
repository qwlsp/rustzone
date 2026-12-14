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
            const url = ext === 'link' ? $.NSURL.URLWithString('https://example.org') :
                temp.URLByAppendingPathComponent('resource.' + ext)
            if (ext !== 'link' && !fm.createFileAtPathContentsAttributes(url.path, null, null)) continue
            const app = ws.URLForApplicationToOpenURL(url)
            if (!app || app.isNil()) continue
            const icon = ws.iconForFile(app.path)
            icon.size = $.NSMakeSize(96, 96)
            const bitmap = $.NSBitmapImageRep.imageRepWithData(icon.TIFFRepresentation)
            const png = bitmap.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $({}))
            results.push(ext + ' ' + ObjC.unwrap(png.base64EncodedStringWithOptions(0)))
        }
    } finally {
        fm.removeItemAtURLError(temp, null)
    }
    return results.join('\n')
}
