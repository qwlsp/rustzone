use image::ImageEncoder;
use windows_sys::Win32::{
    Graphics::Gdi::*,
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub(super) fn resolve(batch: Vec<String>) -> Vec<(String, Vec<u8>)> {
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    // SHGetFileInfoW loads shell extensions, which need COM on this thread.
    let com = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0;
    let icons = batch
        .into_iter()
        .filter_map(|ext| Some((ext.clone(), icon(&ext)?)))
        .collect();
    if com {
        unsafe { CoUninitialize() };
    }
    icons
}

fn icon(ext: &str) -> Option<Vec<u8>> {
    let (association, flags) = if ext == "link" {
        ("https".to_string(), ASSOCF_IS_PROTOCOL)
    } else {
        (format!(".{ext}"), 0)
    };
    let key: Vec<_> = association.encode_utf16().chain([0]).collect();
    let mut exe = vec![0u16; 32768];
    let mut len = exe.len() as u32;
    // SAFETY: key and verb are terminated, and len describes the writable exe buffer.
    if unsafe {
        AssocQueryStringW(
            flags,
            ASSOCSTR_EXECUTABLE,
            key.as_ptr(),
            windows_sys::w!("open"),
            exe.as_mut_ptr(),
            &mut len,
        )
    } != 0
    {
        return None;
    }
    if exe[1] != 58 || exe[2] != 92 {
        return None;
    }
    let mut info = SHFILEINFOW::default();
    // SAFETY: SHGetFileInfoW initializes the owned icon on success. Restore the
    // original selected object and release all GDI resources before encoding.
    let mut bytes = unsafe {
        if SHGetFileInfoW(
            exe.as_ptr(),
            0,
            &mut info,
            std::mem::size_of_val(&info) as u32,
            SHGFI_ICON,
        ) == 0
        {
            return None;
        }
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let mut bitmap = BITMAPINFO::default();
        bitmap.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bitmap.bmiHeader.biWidth = 64;
        bitmap.bmiHeader.biHeight = -64;
        bitmap.bmiHeader.biPlanes = 1;
        bitmap.bmiHeader.biBitCount = 32;
        let mut bits = std::ptr::null_mut();
        let dib = CreateDIBSection(
            dc,
            &bitmap,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        let mut out = None;
        if !dc.is_null() && !dib.is_null() && !bits.is_null() {
            let old = SelectObject(dc, dib);
            bits.cast::<u8>().write_bytes(0, 64 * 64 * 4);
            if DrawIconEx(
                dc,
                0,
                0,
                info.hIcon,
                64,
                64,
                0,
                std::ptr::null_mut(),
                DI_NORMAL,
            ) != 0
            {
                GdiFlush();
                out = Some(std::slice::from_raw_parts(bits.cast::<u8>(), 64 * 64 * 4).to_vec());
            }
            SelectObject(dc, old);
        }
        if !dib.is_null() {
            DeleteObject(dib);
        }
        if !dc.is_null() {
            DeleteDC(dc);
        }
        DestroyIcon(info.hIcon);
        out?
    };
    for px in bytes.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&bytes, 64, 64, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(png)
}
