//! What macOS reads better than we could: PDF, and pictures such as HEIC and AVIF.
//! Every function takes a while, so none belongs on the main thread.

use std::path::Path;

/// The most pages of a PDF that are listed.
pub const MAX_PAGES: usize = 5_000;

/// Width and height of a page in points.
pub type PageSize = (f32, f32);

#[cfg(target_os = "macos")]
mod mac {
    use objc2::{
        AnyThread,
        rc::{Retained, autoreleasepool},
    };
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
    use objc2_core_foundation::CGSize;
    use objc2_foundation::{NSData, NSDictionary, NSString, NSURL};
    use objc2_pdf_kit::{PDFDisplayBox, PDFDocument};

    use super::*;

    /// The most pixels of a picture.
    const MAX_PIXELS: isize = 100_000_000;

    fn png(bitmap: &NSBitmapImageRep) -> Option<Vec<u8>> {
        // SAFETY: A plain call with an empty dictionary.
        let data =
            unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
        Some(data?.to_vec())
    }

    pub fn picture(bytes: &[u8]) -> Option<Vec<u8>> {
        autoreleasepool(|_| {
            let bitmap = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(bytes))?;
            let pixels = bitmap.pixelsWide().checked_mul(bitmap.pixelsHigh())?;
            (pixels > 0 && pixels <= MAX_PIXELS).then(|| png(&bitmap))?
        })
    }

    /// Opened anew each time: a document may only be used by one thread, and opening reads just its directory.
    fn open(file: &Path) -> Result<Retained<PDFDocument>, String> {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
        // SAFETY: Plain calls on a document that only this thread has.
        unsafe {
            let document = PDFDocument::initWithURL(PDFDocument::alloc(), &url).ok_or("This PDF is damaged.")?;
            if document.isLocked() {
                return Err("This PDF needs a password.".into());
            }
            Ok(document)
        }
    }

    pub fn pdf_pages(file: &Path) -> Result<Vec<PageSize>, String> {
        autoreleasepool(|_| {
            let document = open(file)?;
            // SAFETY: As above.
            unsafe {
                let count = document.pageCount().min(MAX_PAGES);
                let mut pages = Vec::with_capacity(count);
                for i in 0..count {
                    let size = autoreleasepool(|_| {
                        let page = document.pageAtIndex(i)?;
                        let size = page.boundsForBox(PDFDisplayBox::CropBox).size;
                        let (w, h) = (size.width as f32, size.height as f32);
                        Some(if page.rotation() % 180 == 0 { (w, h) } else { (h, w) })
                    });
                    if let Some(size) = size {
                        pages.push(size);
                    }
                }
                if pages.is_empty() { Err("This PDF has no pages.".into()) } else { Ok(pages) }
            }
        })
    }

    pub fn pdf_page(file: &Path, page: usize, width: f32) -> Result<Vec<u8>, String> {
        autoreleasepool(|_| {
            let document = open(file)?;
            // SAFETY: As above.
            unsafe {
                let page = document.pageAtIndex(page).ok_or("This page is missing.")?;
                // It keeps the shape of the page.
                let size = CGSize::new(f64::from(width), f64::from(width) * 20.);
                let picture = page.thumbnailOfSize_forBox(size, PDFDisplayBox::CropBox);
                let data = picture.TIFFRepresentation().ok_or("This page can't be drawn.")?;
                let bitmap = NSBitmapImageRep::imageRepWithData(&data).ok_or("This page can't be drawn.")?;
                png(&bitmap).ok_or_else(|| "This page can't be drawn.".into())
            }
        })
    }

    pub fn pdf_text(file: &Path, page: usize) -> String {
        autoreleasepool(|_| {
            let Ok(document) = open(file) else { return String::new() };
            // SAFETY: As above.
            unsafe {
                document.pageAtIndex(page).and_then(|page| page.string()).map(|s| s.to_string()).unwrap_or_default()
            }
        })
    }
}

#[cfg(not(target_os = "macos"))]
mod mac {
    use super::*;

    const ONLY: &str = "Oxel shows PDFs only on a Mac. Download it to read it.";

    pub fn picture(_: &[u8]) -> Option<Vec<u8>> {
        None
    }

    pub fn pdf_pages(_: &Path) -> Result<Vec<PageSize>, String> {
        Err(ONLY.into())
    }

    pub fn pdf_page(_: &Path, _: usize, _: f32) -> Result<Vec<u8>, String> {
        Err(ONLY.into())
    }

    pub fn pdf_text(_: &Path, _: usize) -> String {
        String::new()
    }
}

/// A picture of a kind that only the system knows, as PNG.
pub fn system_picture(bytes: &[u8]) -> Option<Vec<u8>> {
    mac::picture(bytes)
}

/// The sizes of all pages of a PDF, or why it can't be read.
pub fn pdf_pages(file: &Path) -> Result<Vec<PageSize>, String> {
    mac::pdf_pages(file)
}

/// A page as PNG, about `width` pixels wide.
pub fn pdf_page(file: &Path, page: usize, width: f32) -> Result<Vec<u8>, String> {
    mac::pdf_page(file, page, width)
}

pub fn pdf_text(file: &Path, page: usize) -> String {
    mac::pdf_text(file, page)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    const PDF: &[u8] = include_bytes!("../../testkit/src/demo/samples/flight-plan.pdf");
    const HEIC: &[u8] = include_bytes!("../../testkit/src/demo/samples/pad.heic");

    #[test]
    fn a_pdf_has_pages_and_text() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.pdf");
        std::fs::write(&file, PDF).unwrap();
        let pages = pdf_pages(&file).unwrap();
        assert_eq!(pages.len(), 3);
        assert!(pages.iter().all(|(w, h)| *w > 100. && *h > 100.));
        let png = pdf_page(&file, 1, 600.).unwrap();
        let size = imagesize::blob_size(&png).unwrap();
        assert!((500..=1300).contains(&size.width), "{size:?}");
        assert!(pdf_text(&file, 0).contains("Flight plan"));
        assert!(pdf_page(&file, 9, 600.).is_err());
    }

    #[test]
    fn what_is_cut_off_is_refused_and_harms_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.pdf");
        for part in 0..12 {
            std::fs::write(&file, &PDF[..PDF.len() * part / 12]).unwrap();
            if let Ok(pages) = pdf_pages(&file) {
                (0..pages.len()).for_each(|page| drop((pdf_page(&file, page, 200.), pdf_text(&file, page))));
            }
            system_picture(&HEIC[..HEIC.len() * part / 12]);
        }
        assert!(system_picture(b"nothing").is_none());
    }

    #[test]
    fn heic_becomes_png() {
        let png = system_picture(HEIC).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
    }
}
