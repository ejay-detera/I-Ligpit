use crate::error::{AppError, AppResult};
use lopdf::Document;
use std::fs;
use std::path::Path;

pub const MAX_EXTRACT_BYTES: u64 = 25 * 1024 * 1024;
pub const MAX_PDF_PAGES: usize = 3;
pub const MAX_EXTRACTED_BYTES: usize = 32 * 1024;

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "bmp", "tif", "tiff", "webp"];

pub fn is_pdf(path: &Path) -> bool {
    path.extension()
        .map(|e| e.to_string_lossy().eq_ignore_ascii_case("pdf"))
        .unwrap_or(false)
}

pub fn is_ocr_image(path: &Path) -> bool {
    path.extension()
        .map(|e| {
            let ext = e.to_string_lossy().to_lowercase();
            IMAGE_EXTENSIONS.contains(&ext.as_str())
        })
        .unwrap_or(false)
}

pub fn truncate_utf8(mut text: String, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text
}

pub fn extract_pdf_text_from_bytes(bytes: &[u8]) -> AppResult<String> {
    if bytes.len() as u64 > MAX_EXTRACT_BYTES {
        return Err(AppError::Io(format!(
            "PDF exceeds {MAX_EXTRACT_BYTES}-byte extraction limit"
        )));
    }
    let doc = Document::load_mem(bytes)
        .map_err(|e| AppError::Io(format!("Unable to parse PDF text: {e}")))?;
    let pages: Vec<u32> = doc.get_pages().keys().copied().take(MAX_PDF_PAGES).collect();
    if pages.is_empty() {
        return Ok(String::new());
    }
    let text = doc
        .extract_text(&pages)
        .map_err(|e| AppError::Io(format!("Unable to extract PDF text: {e}")))?;
    Ok(truncate_utf8(text, MAX_EXTRACTED_BYTES))
}

pub fn extract_pdf_text(path: &Path) -> AppResult<String> {
    let meta = fs::metadata(path).map_err(|e| AppError::io("inspect PDF size", e))?;
    if meta.len() > MAX_EXTRACT_BYTES {
        return Err(AppError::Io(format!(
            "PDF exceeds {MAX_EXTRACT_BYTES}-byte extraction limit"
        )));
    }
    let bytes = fs::read(path).map_err(|e| AppError::io("read PDF bytes", e))?;
    extract_pdf_text_from_bytes(&bytes)
}

#[cfg(windows)]
pub fn ocr_image_file(path: &Path) -> AppResult<String> {
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::{FileAccessMode, StorageFile};
    use windows::core::HSTRING;

    let meta = fs::metadata(path).map_err(|e| AppError::io("inspect image size", e))?;
    if meta.len() > MAX_EXTRACT_BYTES {
        return Err(AppError::Io(format!(
            "Image exceeds {MAX_EXTRACT_BYTES}-byte OCR limit"
        )));
    }

    let engine = match OcrEngine::TryCreateFromUserProfileLanguages() {
        Ok(e) => e,
        Err(_) => {
            let langs = OcrEngine::AvailableRecognizerLanguages()
                .map_err(|e| AppError::Io(format!("Windows OCR unavailable: {e}")))?;
            if langs.Size().unwrap_or(0) == 0 {
                return Err(AppError::Io(
                    "No Windows OCR language pack installed".to_string(),
                ));
            }
            let first = langs
                .GetAt(0)
                .map_err(|e| AppError::Io(format!("Read OCR language pack: {e}")))?;
            OcrEngine::TryCreateFromLanguage(&first)
                .map_err(|e| AppError::Io(format!("Create Windows OCR engine: {e}")))?
        }
    };

    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(4096);
    let normalized = crate::mover::clean_path(
        fs::canonicalize(path).map_err(|e| AppError::io("canonicalize image path", e))?,
    );
    let hpath = HSTRING::from(normalized.as_os_str());
    let file = StorageFile::GetFileFromPathAsync(&hpath)
        .and_then(|op| op.join())
        .map_err(|e| AppError::Io(format!("Open image for OCR: {e}")))?;
    let stream = file
        .OpenAsync(FileAccessMode::Read)
        .and_then(|op| op.join())
        .map_err(|e| AppError::Io(format!("Open image stream for OCR: {e}")))?;
    let decoder = BitmapDecoder::CreateAsync(&stream)
        .and_then(|op| op.join())
        .map_err(|e| AppError::Io(format!("Decode image for OCR: {e}")))?;
    let width = decoder.PixelWidth().unwrap_or(0);
    let height = decoder.PixelHeight().unwrap_or(0);
    if width == 0 || height == 0 || width > max_dim || height > max_dim {
        return Err(AppError::Io(format!(
            "Image dimensions ({width}x{height}) outside OCR limits"
        )));
    }
    let bitmap = decoder
        .GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied)
        .and_then(|op| op.join())
        .map_err(|e| AppError::Io(format!("Convert bitmap for OCR: {e}")))?;
    let result = engine
        .RecognizeAsync(&bitmap)
        .and_then(|op| op.join())
        .map_err(|e| AppError::Io(format!("Run Windows OCR: {e}")))?;
    let text = result
        .Text()
        .map_err(|e| AppError::Io(format!("Read OCR text: {e}")))?
        .to_string();
    Ok(truncate_utf8(text, MAX_EXTRACTED_BYTES))
}

#[cfg(not(windows))]
pub fn ocr_image_file(_path: &Path) -> AppResult<String> {
    Err(AppError::Io(
        "Native OCR is supported on Windows 10/11 only".to_string(),
    ))
}

pub fn extract_text_for_file(path: &Path) -> Option<String> {
    let raw = if is_pdf(path) {
        extract_pdf_text(path).ok()?
    } else if is_ocr_image(path) {
        ocr_image_file(path).ok()?
    } else {
        return None;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{Object, Stream, dictionary};
    use tempfile::tempdir;

    fn build_sample_pdf(text: &str) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let resources_id = doc.add_object(dictionary! {
            "Font" => dictionary! {
                "F1" => font_id,
            },
        });
        let content = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET");
        let content_id = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Resources" => resources_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Contents" => content_id,
        });
        let pages = dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page_id.into()],
            "Count" => 1,
        };
        doc.objects.insert(pages_id, Object::Dictionary(pages));
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        let mut buf = Vec::new();
        doc.save_to(&mut buf).unwrap();
        buf
    }

    #[test]
    fn extracts_text_from_valid_pdf_and_matches_school_rule() {
        let pdf_bytes = build_sample_pdf("IT-301 Midterm Lecture Notes");
        let text = extract_pdf_text_from_bytes(&pdf_bytes).unwrap();
        assert!(text.to_lowercase().contains("midterm"));

        let outcome = crate::classifier::classify_file(
            Path::new("document(3).pdf"),
            &crate::config::starter_presets(),
            Some(&text),
        );
        assert!(matches!(
            outcome,
            crate::classifier::ClassifyOutcome::Matched { folder, .. } if folder == "School"
        ));
    }

    #[test]
    fn returns_error_on_corrupt_pdf_and_none_from_wrapper() {
        let tmp = tempdir().unwrap();
        let bad_pdf = tmp.path().join("broken.pdf");
        fs::write(&bad_pdf, b"not a real pdf file").unwrap();
        assert!(extract_pdf_text(&bad_pdf).is_err());
        assert!(extract_text_for_file(&bad_pdf).is_none());
    }

    #[test]
    fn truncate_utf8_respects_multibyte_boundaries() {
        let s = "abcédef".to_string();
        let t = truncate_utf8(s, 4);
        assert_eq!(t, "abc");
    }

    #[cfg(windows)]
    #[test]
    fn ocr_returns_error_on_corrupt_image_and_none_from_wrapper() {
        let tmp = tempdir().unwrap();
        let bad_img = tmp.path().join("corrupt.png");
        fs::write(&bad_img, b"definitely not a png").unwrap();
        assert!(ocr_image_file(&bad_img).is_err());
        assert!(extract_text_for_file(&bad_img).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn ocr_recognizes_rendered_text_when_language_pack_available() {
        use windows::Media::Ocr::OcrEngine;
        let has_pack = OcrEngine::TryCreateFromUserProfileLanguages().is_ok()
            || OcrEngine::AvailableRecognizerLanguages()
                .map(|l| l.Size().unwrap_or(0) > 0)
                .unwrap_or(false);
        if !has_pack {
            return;
        }
        let tmp = tempdir().unwrap();
        let img = tmp.path().join("ocr_sample.png");
        let ps = format!(
            "Add-Type -AssemblyName System.Drawing; \
             $bmp = New-Object System.Drawing.Bitmap(900, 180); \
             $g = [System.Drawing.Graphics]::FromImage($bmp); \
             $g.Clear([System.Drawing.Color]::White); \
             $f = New-Object System.Drawing.Font('Arial', 42, [System.Drawing.FontStyle]::Bold); \
             $g.DrawString('MIDTERM LECTURE', $f, [System.Drawing.Brushes]::Black, 30, 50); \
             $bmp.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); \
             $g.Dispose(); $bmp.Dispose()",
            img.display().to_string().replace('\'', "''")
        );
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps])
            .status()
            .unwrap();
        assert!(status.success());

        let text = ocr_image_file(&img).unwrap();
        assert!(
            text.to_lowercase().contains("midterm") || text.to_lowercase().contains("lecture"),
            "unexpected OCR output: {text:?}"
        );
    }
}
