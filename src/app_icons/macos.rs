use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
use objc2_foundation::{NSDictionary, NSString, NSURL};

pub(super) fn resolve(batch: Vec<String>) -> Vec<(String, Vec<u8>)> {
    // Worker threads have no run loop to release temporary objects such as the image data.
    batch
        .into_iter()
        .flat_map(|ext| objc2::rc::autoreleasepool(|_| resolve_one(vec![ext])))
        .collect()
}

fn resolve_one(batch: Vec<String>) -> Vec<(String, Vec<u8>)> {
    let ws = NSWorkspace::sharedWorkspace();
    batch
        .into_iter()
        .filter_map(|ext| {
            let url = if ext == "link" {
                NSURL::URLWithString(&NSString::from_str("https://example.org"))?
            } else {
                NSURL::fileURLWithPath_isDirectory(
                    &NSString::from_str(&format!("/resource.{ext}")),
                    false,
                )
            };
            let icon = if let Some(path) = ws
                .URLForApplicationToOpenURL(&url)
                .and_then(|app| app.path())
            {
                ws.iconForFile(&path)
            } else {
                #[allow(deprecated)]
                ws.iconForFileType(&NSString::from_str(&ext))
            };
            let bitmap = NSBitmapImageRep::imageRepWithData(&*icon.TIFFRepresentation()?)?;
            // SAFETY: the empty properties dictionary contains no mismatched key/value types.
            let png = unsafe {
                bitmap.representationUsingType_properties(
                    NSBitmapImageFileType::PNG,
                    &NSDictionary::new(),
                )
            }?;
            Some((ext, png.to_vec()))
        })
        .collect()
}
