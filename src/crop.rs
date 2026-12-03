//! Auto-crop (replaces "S:\BIM Utilities\Windows Apps\BatchCrop").
//!
//! `winbelt.exe crop <files...>` overwrites each file with a cropped version, like BatchCrop did:
//! - PDF: every page gets a CropBox around what is visible on it. Nothing is rasterised; the
//!   drawing stays vector. The visible area is found by letting Windows' own PDF engine
//!   (Windows.Data.Pdf) draw the page and looking for non-white pixels, so white backgrounds
//!   (white images, white fills) count as empty. The new boxes are appended to the file as an
//!   incremental update (lopdf), so the original bytes are kept unchanged.
//! - PNG / JPG / JPEG / JFIF: trims the border that has the same colour as the top-left pixel
//!   (what `magick -trim` did), using Windows Imaging Component.
//! The right-click menu entry ("Auto-crop" on PDFs and images) is added/removed by the tray switch.
use crate::util::wide;
use std::path::Path;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Graphics::Imaging::BitmapEncoder;
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::core::GUID;

pub const EXTENSIONS: [&str; 5] = ["pdf", "png", "jpg", "jpeg", "jfif"];

/// Pages are drawn at most this many pixels on the long side (about 0.3 mm on an A1 sheet).
const RENDER_LONG_SIDE: f32 = 4000.0;
/// A pixel counts as content if any colour channel is darker than this.
const WHITE: u8 = 250;

pub fn run(files: &[String]) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let version = env!("CARGO_PKG_VERSION");
    let mut errors = Vec::new();
    for f in files {
        let path = Path::new(f);
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        // A crash in one file is reported like any other error and the rest still get cropped.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match ext.as_str() {
            "pdf" => crop_pdf(path),
            e if EXTENSIONS.contains(&e) => crop_image(path, e),
            _ => Err("not a PDF or image (png, jpg, jpeg, jfif)".into()),
        }))
        .unwrap_or_else(|_| {
            let what = crate::util::LAST_PANIC.lock().ok().and_then(|mut p| p.take()).unwrap_or_default();
            Err(format!("internal error: {}", what.replace('\n', " ")))
        });
        if let Err(e) = result {
            let size = match std::fs::metadata(path) {
                Ok(m) => format!("{} bytes", m.len()),
                Err(e) => format!("cannot read its size: {e}"),
            };
            crate::util::log("crop", &format!("WinBelt {version} FAILED {f} ({size}): {e}"));
            errors.push(format!("{f}\n    ({size})\n    {e}"));
        }
    }
    if !errors.is_empty() {
        // Everything needed to analyse a failure from a screenshot: version, full path, size and
        // the exact error with Windows' own error code. Long lists are cut so the box fits a screen.
        const SHOWN: usize = 5;
        let more = match errors.len().saturating_sub(SHOWN) {
            0 => String::new(),
            n => format!("... and {n} more (all are in the log).\n\n"),
        };
        let text = format!(
            "WinBelt {version} could not crop {} of {} file(s). The ones listed here were left unchanged.\n\n{}\n\n{more}Log: {}\n(Ctrl+C copies this message.)",
            errors.len(),
            files.len(),
            errors.iter().take(SHOWN).cloned().collect::<Vec<_>>().join("\n\n"),
            crate::util::log_path("crop").display(),
        );
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            MessageBoxW(std::ptr::null_mut(), wide(&text).as_ptr(), wide("WinBelt auto-crop").as_ptr(), MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST);
        }
    }
}

/// Write `data` next to `path` and then swap it in, so a failure never leaves a half-written file.
fn replace_file(path: &Path, write: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let name = path.file_name().ok_or("not a file")?.to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.winbelt-crop.tmp"));
    if let Err(e) = write(&tmp) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    swap_in(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("could not replace the file (is it open in another program, or read-only?): {e}")
    })
}

/// Put `tmp` in the place of `path`. ReplaceFile keeps the original's permissions, creation
/// date and attributes; where it is not supported (some network drives) a plain rename is used.
fn swap_in(tmp: &Path, path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW};
    let w = |p: &Path| p.as_os_str().encode_wide().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (old, new) = (w(path), w(tmp));
    let ok = unsafe {
        ReplaceFileW(old.as_ptr(), new.as_ptr(), std::ptr::null(), REPLACEFILE_IGNORE_MERGE_ERRORS, std::ptr::null(), std::ptr::null())
    };
    if ok != 0 {
        return Ok(());
    }
    let first = std::io::Error::last_os_error();
    // If the plain rename fails too, the first error is the more telling one.
    std::fs::rename(tmp, path).map_err(|e| std::io::Error::new(e.kind(), format!("{first}; then: {e}")))
}

// ------------------------------------------------------------------------------------------ PDF

/// Visible content of each page as fractions of the drawn page: (left, top, right, bottom),
/// in the page's on-screen orientation. None = blank page.
type Frac = Option<[f64; 4]>;

fn crop_pdf(path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let fracs = content_fractions(&bytes).map_err(|e| format!("Windows could not open the PDF: {e}"))?;

    let prev = lopdf::Document::load_mem(&bytes).map_err(|e| format!("could not read the PDF: {e}"))?;
    let mut inc = lopdf::IncrementalDocument::create_from(bytes.clone(), prev);
    if inc.get_prev_documents().is_encrypted() {
        return Err("the PDF is password-protected or encrypted".into());
    }
    let pages = inc.get_prev_documents().get_pages();
    if pages.len() != fracs.len() {
        return Err(format!("page count mismatch ({} vs {})", pages.len(), fracs.len()));
    }
    let mut changed = false;
    for ((_, &id), frac) in pages.iter().zip(&fracs) {
        let Some([x0, y0, x1, y1]) = *frac else { continue };
        let doc = inc.get_prev_documents();
        let base = page_box(doc, id, b"CropBox")
            .map(|c| match page_box(doc, id, b"MediaBox") {
                Some(m) => [c[0].max(m[0]), c[1].max(m[1]), c[2].min(m[2]), c[3].min(m[3])],
                None => c,
            })
            .or_else(|| page_box(doc, id, b"MediaBox"))
            .ok_or("a page has no size (MediaBox)")?;
        let rotate = inherited(doc, id, b"Rotate").and_then(|o| o.as_i64().ok()).unwrap_or(0).rem_euclid(360);
        // (u, v): fractions of the unrotated page, u to the right, v upwards.
        let (u0, u1, v0, v1) = match rotate {
            90 => (y0, y1, x0, x1),
            180 => (1.0 - x1, 1.0 - x0, y0, y1),
            270 => (1.0 - y1, 1.0 - y0, 1.0 - x1, 1.0 - x0),
            _ => (x0, x1, 1.0 - y1, 1.0 - y0),
        };
        let (w, h) = (base[2] - base[0], base[3] - base[1]);
        let new = [base[0] + u0 * w, base[1] + v0 * h, base[0] + u1 * w, base[1] + v1 * h];
        if (0..4).all(|i| (new[i] - base[i]).abs() < 0.5) {
            continue; // already tight
        }
        inc.opt_clone_object_to_new_document(id).map_err(|e| e.to_string())?;
        let page = inc.new_document.get_object_mut(id).and_then(lopdf::Object::as_dict_mut).map_err(|e| e.to_string())?;
        let rounded = |v: f64| lopdf::Object::Real(((v * 100.0).round() / 100.0) as f32);
        page.set("CropBox", lopdf::Object::Array(new.iter().map(|&v| rounded(v)).collect()));
        changed = true;
    }
    if !changed {
        return Ok(());
    }
    replace_file(path, |tmp| inc.save(tmp).map(|_| ()).map_err(|e| format!("could not write the PDF: {e}")))
}

/// A page attribute, looking up the page tree (Rotate, MediaBox and CropBox are inheritable).
fn inherited<'a>(doc: &'a lopdf::Document, mut id: lopdf::ObjectId, key: &[u8]) -> Option<&'a lopdf::Object> {
    for _ in 0..64 {
        let dict = doc.get_dictionary(id).ok()?;
        if let Ok(v) = dict.get(key) {
            return doc.dereference(v).ok().map(|(_, o)| o);
        }
        id = dict.get(b"Parent").and_then(lopdf::Object::as_reference).ok()?;
    }
    None
}

/// [left, bottom, right, top] of a page box.
fn page_box(doc: &lopdf::Document, id: lopdf::ObjectId, key: &[u8]) -> Option<[f64; 4]> {
    let arr = inherited(doc, id, key)?.as_array().ok()?;
    if arr.len() != 4 {
        return None;
    }
    let mut v = [0f64; 4];
    for (i, o) in arr.iter().enumerate() {
        v[i] = doc.dereference(o).ok()?.1.as_float().ok()? as f64;
    }
    Some([v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

fn content_fractions(bytes: &[u8]) -> windows::core::Result<Vec<Frac>> {
    let input = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&input)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    input.Seek(0)?;
    let doc = PdfDocument::LoadFromStreamAsync(&input)?.join()?;

    let mut out = Vec::new();
    for i in 0..doc.PageCount()? {
        let page = doc.GetPage(i)?;
        let size = page.Size()?;
        let scale = RENDER_LONG_SIDE / size.Width.max(size.Height);
        let opts = PdfPageRenderOptions::new()?;
        opts.SetDestinationWidth((size.Width * scale).round().max(1.0) as u32)?;
        opts.SetDestinationHeight((size.Height * scale).round().max(1.0) as u32)?;
        opts.SetBackgroundColor(windows::UI::Color { A: 255, R: 255, G: 255, B: 255 })?;
        opts.SetBitmapEncoderId(BitmapEncoder::BmpEncoderId()?)?;
        let stream = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&stream, &opts)?.join()?;
        let n = stream.Size()? as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(n)?.join()?;
        let mut bmp = vec![0u8; n as usize];
        reader.ReadBytes(&mut bmp)?;
        out.push(bmp_content(&bmp));
    }
    Ok(out)
}

/// Bounding box of non-white pixels in a 24/32-bit BMP, as fractions (left, top, right, bottom).
fn bmp_content(bmp: &[u8]) -> Frac {
    const WHOLE: Frac = Some([0.0, 0.0, 1.0, 1.0]);
    if bmp.len() < 54 {
        return WHOLE; // not a BMP: keep the whole page
    }
    let u32_at = |o: usize| u32::from_le_bytes(bmp[o..o + 4].try_into().unwrap());
    let offset = u32_at(10) as usize;
    let w = u32_at(18) as i32;
    let h_raw = u32_at(22) as i32;
    let bpp = u16::from_le_bytes([bmp[28], bmp[29]]) as usize;
    if w <= 0 || h_raw == 0 || (bpp != 24 && bpp != 32) {
        return WHOLE; // unexpected format: keep the whole page
    }
    let (w, h) = (w as usize, h_raw.unsigned_abs() as usize);
    let stride = (w * bpp / 8).div_ceil(4) * 4;
    let bytes_pp = bpp / 8;
    if offset + (h - 1) * stride + w * bytes_pp > bmp.len() {
        return WHOLE; // cut-off picture: keep the whole page
    }
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for row in 0..h {
        let y = if h_raw > 0 { h - 1 - row } else { row }; // bottom-up unless height is negative
        let line = &bmp[offset + row * stride..offset + row * stride + w * bytes_pp];
        let mut first = None;
        let mut last = 0;
        for x in 0..w {
            let p = &line[x * bytes_pp..x * bytes_pp + 3];
            if p[0] < WHITE || p[1] < WHITE || p[2] < WHITE {
                first.get_or_insert(x);
                last = x;
            }
        }
        if let Some(f) = first {
            x0 = x0.min(f);
            x1 = x1.max(last);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
    }
    if x0 == usize::MAX {
        return None;
    }
    // One pixel of margin so anti-aliased edges are never clipped.
    let (x0, y0) = (x0.saturating_sub(1), y0.saturating_sub(1));
    let (x1, y1) = ((x1 + 2).min(w), (y1 + 2).min(h));
    Some([x0 as f64 / w as f64, y0 as f64 / h as f64, x1 as f64 / w as f64, y1 as f64 / h as f64])
}

// --------------------------------------------------------------------------------------- images

fn crop_image(path: &Path, ext: &str) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    unsafe { crop_image_wic(path, ext, &bytes) }.map_err(|e| format!("image error: {e}"))?
}

unsafe fn crop_image_wic(path: &Path, ext: &str, bytes: &[u8]) -> windows::core::Result<Result<(), String>> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let input = wic.CreateStream()?;
        input.InitializeFromMemory(bytes)?;
        let decoder = wic.CreateDecoderFromStream(&input, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?;
        let frame = decoder.GetFrame(0)?;

        // Look at the pixels as 32-bit BGRA.
        let bgra = wic.CreateFormatConverter()?;
        bgra.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0u32, 0u32);
        bgra.GetSize(&mut w, &mut h)?;
        let stride = w * 4;
        let mut px = vec![0u8; (stride * h) as usize];
        bgra.CopyPixels(std::ptr::null(), stride, &mut px)?;

        let bg: [u8; 4] = px[0..4].try_into().unwrap();
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                if px[i..i + 4] != bg {
                    x0 = x0.min(x);
                    x1 = x1.max(x);
                    y0 = y0.min(y);
                    y1 = y1.max(y);
                }
            }
        }
        if x0 == u32::MAX || (x0 == 0 && y0 == 0 && x1 == w - 1 && y1 == h - 1) {
            return Ok(Ok(())); // one colour, or nothing to trim
        }
        let rect = WICRect { X: x0 as i32, Y: y0 as i32, Width: (x1 - x0 + 1) as i32, Height: (y1 - y0 + 1) as i32 };
        let clip = wic.CreateBitmapClipper()?;
        clip.Initialize(&frame, &rect)?;

        let container: GUID = if ext == "png" { GUID_ContainerFormatPng } else { GUID_ContainerFormatJpeg };
        let (mut dpi_x, mut dpi_y) = (96.0, 96.0);
        let _ = frame.GetResolution(&mut dpi_x, &mut dpi_y);
        let mut format = frame.GetPixelFormat()?;
        // Keep the photo's metadata (EXIF orientation, camera, colour profile reference).
        let metadata = frame.GetMetadataQueryReader().ok();

        Ok(replace_file(path, |tmp| {
            let mut encode = || -> windows::core::Result<()> {
                let out = wic.CreateStream()?;
                out.InitializeFromFilename(&windows::core::HSTRING::from(tmp.as_os_str()), 0x4000_0000 /* GENERIC_WRITE */)?;
                let encoder = wic.CreateEncoder(&container, std::ptr::null())?;
                encoder.Initialize(&out, WICBitmapEncoderNoCache)?;
                let mut fe = None;
                let mut props = None;
                encoder.CreateNewFrame(&mut fe, &mut props)?;
                let fe = fe.unwrap();
                if let (Some(props), true) = (&props, container == GUID_ContainerFormatJpeg) {
                    set_jpeg_quality(props, 0.95)?;
                }
                fe.Initialize(props.as_ref())?;
                fe.SetSize(rect.Width as u32, rect.Height as u32)?;
                fe.SetPixelFormat(&mut format)?;
                fe.SetResolution(dpi_x, dpi_y)?;
                if let Some(md) = &metadata {
                    if let Ok(writer) = wic.CreateQueryWriterFromReader(md, std::ptr::null()) {
                        if let Ok(fw) = fe.GetMetadataQueryWriter() {
                            copy_metadata(&writer, &fw);
                        }
                    }
                }
                fe.WriteSource(&clip, std::ptr::null())?;
                fe.Commit()?;
                encoder.Commit()?;
                out.Commit(STGC_DEFAULT)?;
                Ok(())
            };
            encode().map_err(|e| format!("could not write the image: {e}"))
        }))
    }
}

/// Copy the top-level metadata blocks (e.g. /app1 EXIF, /xmp) that the new frame accepts.
unsafe fn copy_metadata(from: &IWICMetadataQueryWriter, to: &IWICMetadataQueryWriter) {
    unsafe {
        let Ok(names) = from.GetEnumerator() else { return };
        loop {
            let mut item = [windows::core::PWSTR::null()];
            let mut fetched = 0;
            if names.Next(&mut item, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let name = item[0];
            let mut value = windows::Win32::System::Com::StructuredStorage::PROPVARIANT::default();
            if from.GetMetadataByName(windows::core::PCWSTR(name.0), &mut value).is_ok() {
                let _ = to.SetMetadataByName(windows::core::PCWSTR(name.0), &value);
            }
            CoTaskMemFree(Some(name.0 as *const _));
        }
    }
}

unsafe fn set_jpeg_quality(props: &windows::Win32::System::Com::StructuredStorage::IPropertyBag2, q: f32) -> windows::core::Result<()> {
    use windows::Win32::System::Com::StructuredStorage::PROPBAG2;
    use windows::Win32::System::Variant::VARIANT;
    let name = wide("ImageQuality");
    let bag = PROPBAG2 { pstrName: windows::core::PWSTR(name.as_ptr() as *mut u16), ..Default::default() };
    let value = VARIANT::from(q);
    unsafe { props.Write(1, &bag, &value) }
}

// ------------------------------------------------------------------------- right-click menu

const MENU_KEY: &str = r"Software\Classes\SystemFileAssociations\.{ext}\shell\WinBelt.Crop";

/// Bring the right-click entry in line with the tray switch. With the WinBelt package installed
/// the item comes from the package (Windows 11 menu, see shellmenu.rs) and the switch hides it;
/// without the package, a classic entry is written ("Show more options" menu on Windows 11).
pub fn sync_menu() {
    let on = crate::settings::get_bool(crate::settings::CROP_MENU, true);
    use crate::shellmenu::*;
    let installed = package_installed();
    let msix = package_file();
    if on && !installed && msix.is_some() {
        // Added in the background; if Windows refuses it, set_package writes the classic entry.
        set_package(true, msix.as_deref());
        return;
    }
    if !on && installed {
        set_package(false, None);
    }
    // Classic entry only when the Windows 11 item can't be used.
    set_classic_menu(on && !installed);
}

pub fn set_classic_menu(on: bool) {
    use windows_sys::Win32::System::Registry::*;
    let exe = std::env::current_exe().unwrap_or_default().display().to_string();
    let set = |key: &str, name: Option<&str>, value: &str| {
        let v = wide(value);
        let n = name.map(wide);
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                n.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
                REG_SZ,
                v.as_ptr() as *const _,
                (v.len() * 2) as u32,
            );
        }
    };
    for ext in EXTENSIONS {
        let key = MENU_KEY.replace("{ext}", ext);
        if on {
            set(&key, Some("MUIVerb"), "Auto-crop");
            set(&key, Some("Icon"), &format!("\"{exe}\",0"));
            set(&key, Some("MultiSelectModel"), "Player");
            set(&format!(r"{key}\command"), None, &format!("\"{exe}\" crop \"%1\""));
        } else {
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
        }
    }
    // Tell Explorer that associations changed so the menu updates at once.
    unsafe {
        use windows_sys::Win32::UI::Shell::*;
        SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
    }
}
