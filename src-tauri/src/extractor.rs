use crate::error::{AppError, AppResult};
use lopdf::Document;
use std::fs;
use std::path::Path;

pub const MAX_EXTRACT_BYTES: u64 = 25 * 1024 * 1024;
pub const MAX_PDF_PAGES: usize = 3;
pub const MAX_EXTRACTED_BYTES: usize = 32 * 1024;

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "bmp", "tif", "tiff", "webp"];
const MIN_OCR_RETRY_ALNUM: usize = 15;
const MIN_PDF_TEXT_ALNUM: usize = 20;
#[cfg(windows)]
const DARK_IMAGE_LUMA_THRESHOLD: f32 = 110.0;
const OCR_TARGET_MIN_LONG_EDGE: u32 = 1200;
const OCR_MAX_LONG_EDGE: u32 = 2600;
const OCR_MAX_TALL_EDGE: u32 = 4096;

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

pub fn count_alnum(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

pub fn normalize_extracted_text(raw: &str) -> String {
    let cleaned = raw
        .replace('\u{00AD}', "")
        .replace('\u{FB00}', "ff")
        .replace('\u{FB01}', "fi")
        .replace('\u{FB02}', "fl")
        .replace('\u{FB03}', "ffi")
        .replace('\u{FB04}', "ffl");
    let chars: Vec<char> = cleaned.chars().collect();
    let mut out = String::with_capacity(cleaned.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '-'
            && i > 0
            && chars[i - 1].is_ascii_lowercase()
        {
            let mut j = i + 1;
            if j < chars.len() && chars[j] == '\r' {
                j += 1;
            }
            if j < chars.len()
                && chars[j] == '\n'
                && j + 1 < chars.len()
                && chars[j + 1].is_ascii_lowercase()
            {
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

pub fn compute_ocr_dimensions(width: u32, height: u32, max_engine_dim: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let max_side = width.max(height);
    let min_side = width.min(height);
    let soft_cap = if max_side > min_side.saturating_mul(3) {
        OCR_MAX_TALL_EDGE
    } else {
        OCR_MAX_LONG_EDGE
    };
    let cap = max_engine_dim.min(soft_cap).max(1);

    if max_side > cap {
        let scale = cap as f64 / max_side as f64;
        let tw = ((width as f64 * scale).round() as u32).clamp(1, cap);
        let th = ((height as f64 * scale).round() as u32).clamp(1, cap);
        Some((tw, th))
    } else if max_side < OCR_TARGET_MIN_LONG_EDGE {
        let scale = (OCR_TARGET_MIN_LONG_EDGE as f64 / max_side as f64)
            .min(2.0)
            .min(cap as f64 / max_side as f64);
        let tw = ((width as f64 * scale).round() as u32).clamp(1, cap);
        let th = ((height as f64 * scale).round() as u32).clamp(1, cap);
        Some((tw, th))
    } else {
        Some((width, height))
    }
}

#[cfg(any(windows, test))]
fn prepare_bgra_pixels(pixels: &mut [u8]) -> f32 {
    let mut sum = 0.0f64;
    let mut samples = 0u64;
    for (idx, chunk) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let a = chunk[3];
        if a < 255 {
            let inv = 255 - a;
            chunk[0] = chunk[0].saturating_add(inv);
            chunk[1] = chunk[1].saturating_add(inv);
            chunk[2] = chunk[2].saturating_add(inv);
            chunk[3] = 255;
        }
        if idx % 4 == 0 {
            let b = chunk[0] as f64;
            let g = chunk[1] as f64;
            let r = chunk[2] as f64;
            sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            samples += 1;
        }
    }
    if samples == 0 {
        255.0
    } else {
        (sum / samples as f64) as f32
    }
}

#[cfg(any(windows, test))]
fn invert_bgra_rgb(pixels: &mut [u8]) {
    for chunk in pixels.as_chunks_mut::<4>().0 {
        chunk[0] = 255 - chunk[0];
        chunk[1] = 255 - chunk[1];
        chunk[2] = 255 - chunk[2];
        chunk[3] = 255;
    }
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
    Ok(truncate_utf8(
        normalize_extracted_text(&text),
        MAX_EXTRACTED_BYTES,
    ))
}

pub fn extract_pdf_text(path: &Path) -> AppResult<String> {
    let meta = fs::metadata(path).map_err(|e| AppError::io("inspect PDF size", e))?;
    if meta.len() > MAX_EXTRACT_BYTES {
        return Err(AppError::Io(format!(
            "PDF exceeds {MAX_EXTRACT_BYTES}-byte extraction limit"
        )));
    }
    let bytes = fs::read(path).map_err(|e| AppError::io("read PDF bytes", e))?;
    let lopdf_res = extract_pdf_text_from_bytes(&bytes);
    if let Ok(ref text) = lopdf_res
        && count_alnum(text) >= MIN_PDF_TEXT_ALNUM
    {
        return lopdf_res;
    }

    #[cfg(windows)]
    {
        if let Ok(ref bytes_doc) = Document::load_mem(&bytes)
            && let Ok(ocr_text) = ocr_pdf_embedded_images(bytes_doc)
        {
            let best_lopdf = lopdf_res.as_ref().map(|t| count_alnum(t)).unwrap_or(0);
            if count_alnum(&ocr_text) > best_lopdf {
                return Ok(ocr_text);
            }
        }
    }

    lopdf_res
}

#[cfg(windows)]
fn create_ocr_engine() -> AppResult<windows::Media::Ocr::OcrEngine> {
    use windows::Media::Ocr::OcrEngine;

    match OcrEngine::TryCreateFromUserProfileLanguages() {
        Ok(e) => Ok(e),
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
                .map_err(|e| AppError::Io(format!("Create Windows OCR engine: {e}")))
        }
    }
}

#[cfg(windows)]
fn recognize_bgra_pixels(
    engine: &windows::Media::Ocr::OcrEngine,
    width: u32,
    height: u32,
    pixels: &[u8],
) -> AppResult<String> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Storage::Streams::DataWriter;

    let writer = DataWriter::new()
        .map_err(|e| AppError::Io(format!("Create OCR pixel buffer writer: {e}")))?;
    writer
        .WriteBytes(pixels)
        .map_err(|e| AppError::Io(format!("Write OCR pixel bytes: {e}")))?;
    let buffer = writer
        .DetachBuffer()
        .map_err(|e| AppError::Io(format!("Detach OCR pixel buffer: {e}")))?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        width as i32,
        height as i32,
    )
    .map_err(|e| AppError::Io(format!("Create bitmap for OCR: {e}")))?;
    let result = engine
        .RecognizeAsync(&bitmap)
        .and_then(|op| op.join())
        .map_err(|e| AppError::Io(format!("Run Windows OCR: {e}")));
    let _ = bitmap.Close();
    let _ = writer.Close();
    let result = result?;

    if let Ok(lines) = result.Lines() {
        let count = lines.Size().unwrap_or(0);
        if count > 0 {
            let mut joined = Vec::with_capacity(count as usize);
            for i in 0..count {
                if let Ok(line) = lines.GetAt(i)
                    && let Ok(text) = line.Text()
                {
                    joined.push(text.to_string());
                }
            }
            if !joined.is_empty() {
                return Ok(joined.join("\n"));
            }
        }
    }

    result
        .Text()
        .map(|t| t.to_string())
        .map_err(|e| AppError::Io(format!("Read OCR text: {e}")))
}

#[cfg(windows)]
fn ocr_image_stream(
    stream: &windows::Storage::Streams::IRandomAccessStream,
    engine: &windows::Media::Ocr::OcrEngine,
    max_dim: u32,
) -> AppResult<String> {
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    };

    let decoder = BitmapDecoder::CreateAsync(stream)
        .and_then(|op| op.join())
        .map_err(|e| AppError::Io(format!("Decode image for OCR: {e}")))?;
    let raw_w = decoder
        .OrientedPixelWidth()
        .or_else(|_| decoder.PixelWidth())
        .unwrap_or(0);
    let raw_h = decoder
        .OrientedPixelHeight()
        .or_else(|_| decoder.PixelHeight())
        .unwrap_or(0);
    let Some((target_w, target_h)) = compute_ocr_dimensions(raw_w, raw_h, max_dim) else {
        return Err(AppError::Io(format!(
            "Image dimensions ({raw_w}x{raw_h}) outside OCR limits"
        )));
    };

    let transform = BitmapTransform::new()
        .map_err(|e| AppError::Io(format!("Create bitmap transform for OCR: {e}")))?;
    if target_w != raw_w || target_h != raw_h {
        transform
            .SetScaledWidth(target_w)
            .map_err(|e| AppError::Io(format!("Scale OCR width: {e}")))?;
        transform
            .SetScaledHeight(target_h)
            .map_err(|e| AppError::Io(format!("Scale OCR height: {e}")))?;
    }

    let provider = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .and_then(|op| op.join())
        .map_err(|e| AppError::Io(format!("Extract bitmap pixels for OCR: {e}")))?;
    let raw_pixels = provider
        .DetachPixelData()
        .map_err(|e| AppError::Io(format!("Read bitmap pixels for OCR: {e}")))?;
    let expected_len = (target_w as usize)
        .saturating_mul(target_h as usize)
        .saturating_mul(4);
    let mut pixels: Vec<u8> = raw_pixels[..].to_vec();
    if pixels.len() < expected_len {
        return Err(AppError::Io(
            "Decoded image pixel buffer shorter than expected".to_string(),
        ));
    }

    let avg_luma = prepare_bgra_pixels(&mut pixels);
    if avg_luma < DARK_IMAGE_LUMA_THRESHOLD {
        invert_bgra_rgb(&mut pixels);
    }

    let first = recognize_bgra_pixels(engine, target_w, target_h, &pixels)?;
    let best = if count_alnum(&first) < MIN_OCR_RETRY_ALNUM {
        invert_bgra_rgb(&mut pixels);
        if let Ok(alt) = recognize_bgra_pixels(engine, target_w, target_h, &pixels)
            && count_alnum(&alt) > count_alnum(&first)
        {
            alt
        } else {
            first
        }
    } else {
        first
    };

    Ok(truncate_utf8(
        normalize_extracted_text(&best),
        MAX_EXTRACTED_BYTES,
    ))
}

#[cfg(windows)]
const MAX_PDF_IMAGE_BYTES: usize = 32 * 1024 * 1024;
#[cfg(windows)]
const MIN_EMBEDDED_IMAGE_DIM: i64 = 64;

#[cfg(windows)]
fn ocr_encoded_image_bytes(
    bytes: &[u8],
    engine: &windows::Media::Ocr::OcrEngine,
    max_dim: u32,
) -> AppResult<String> {
    use windows::Storage::Streams::{DataWriter, IRandomAccessStream, InMemoryRandomAccessStream};
    use windows::core::Interface;

    let stream = InMemoryRandomAccessStream::new()
        .map_err(|e| AppError::Io(format!("Create in-memory image stream: {e}")))?;
    let writer = DataWriter::CreateDataWriter(&stream)
        .map_err(|e| AppError::Io(format!("Create image stream writer: {e}")))?;
    writer
        .WriteBytes(bytes)
        .map_err(|e| AppError::Io(format!("Write embedded image bytes: {e}")))?;
    let _ = writer.StoreAsync().and_then(|op| op.join());
    let _ = writer.FlushAsync().and_then(|op| op.join());
    let _ = writer.DetachStream();
    let _ = writer.Close();
    let _ = stream.Seek(0);

    let text = stream
        .cast::<IRandomAccessStream>()
        .map_err(|e| AppError::Io(format!("Cast image stream: {e}")))
        .and_then(|ras| ocr_image_stream(&ras, engine, max_dim));
    let _ = stream.Close();
    text
}

#[cfg(windows)]
fn raw_pdf_pixels_to_bgra(
    raw: &[u8],
    width: usize,
    height: usize,
    color_space: Option<&str>,
) -> Option<Vec<u8>> {
    let pixel_count = width.checked_mul(height)?;
    match color_space {
        Some("DeviceRGB") if raw.len() >= pixel_count.checked_mul(3)? => {
            let mut bgra = Vec::with_capacity(pixel_count.checked_mul(4)?);
            for rgb in raw[..pixel_count * 3].as_chunks::<3>().0 {
                bgra.extend_from_slice(&[rgb[2], rgb[1], rgb[0], 255]);
            }
            Some(bgra)
        }
        Some("DeviceGray") if raw.len() >= pixel_count => {
            let mut bgra = Vec::with_capacity(pixel_count.checked_mul(4)?);
            for &g in &raw[..pixel_count] {
                bgra.extend_from_slice(&[g, g, g, 255]);
            }
            Some(bgra)
        }
        _ => None,
    }
}

#[cfg(windows)]
fn ocr_pdf_embedded_images(doc: &Document) -> AppResult<String> {
    use windows::Media::Ocr::OcrEngine;

    let engine = create_ocr_engine()?;
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(4096);
    let page_ids: Vec<lopdf::ObjectId> = doc.get_pages().values().copied().take(MAX_PDF_PAGES).collect();
    let mut combined = String::new();

    for page_id in page_ids {
        let Ok(images) = doc.get_page_images(page_id) else {
            continue;
        };
        for img in images {
            if img.width < MIN_EMBEDDED_IMAGE_DIM || img.height < MIN_EMBEDDED_IMAGE_DIM {
                continue;
            }
            let filters = img.filters.as_deref().unwrap_or(&[]);
            let page_text = if filters
                .iter()
                .any(|f| f == "DCTDecode" || f == "JPXDecode")
            {
                ocr_encoded_image_bytes(img.content, &engine, max_dim).ok()
            } else if (filters.is_empty() || filters.iter().all(|f| f == "FlateDecode"))
                && img.bits_per_component.unwrap_or(8) == 8
                && (img.width as u32) <= max_dim
                && (img.height as u32) <= max_dim
            {
                let decompressed = if filters.is_empty() {
                    Some(img.content.to_vec())
                } else {
                    doc.get_object(img.id)
                        .ok()
                        .and_then(|o| o.as_stream().ok())
                        .and_then(|s| s.decompressed_content_with_limit(MAX_PDF_IMAGE_BYTES).ok())
                };
                decompressed
                    .and_then(|raw| {
                        raw_pdf_pixels_to_bgra(
                            &raw,
                            img.width as usize,
                            img.height as usize,
                            img.color_space.as_deref(),
                        )
                    })
                    .and_then(|mut bgra| {
                        let avg_luma = prepare_bgra_pixels(&mut bgra);
                        if avg_luma < DARK_IMAGE_LUMA_THRESHOLD {
                            invert_bgra_rgb(&mut bgra);
                        }
                        let first = recognize_bgra_pixels(
                            &engine,
                            img.width as u32,
                            img.height as u32,
                            &bgra,
                        )
                        .ok()?;
                        let best = if count_alnum(&first) < MIN_OCR_RETRY_ALNUM {
                            invert_bgra_rgb(&mut bgra);
                            match recognize_bgra_pixels(
                                &engine,
                                img.width as u32,
                                img.height as u32,
                                &bgra,
                            ) {
                                Ok(alt) if count_alnum(&alt) > count_alnum(&first) => alt,
                                _ => first,
                            }
                        } else {
                            first
                        };
                        Some(normalize_extracted_text(&best))
                    })
            } else {
                None
            };

            if let Some(text) = page_text
                && !text.trim().is_empty()
            {
                if !combined.is_empty() {
                    combined.push('\n');
                }
                combined.push_str(&text);
                if combined.len() >= MAX_EXTRACTED_BYTES {
                    return Ok(truncate_utf8(combined, MAX_EXTRACTED_BYTES));
                }
            }
        }
    }

    Ok(truncate_utf8(combined, MAX_EXTRACTED_BYTES))
}

#[cfg(windows)]
pub fn ocr_image_file(path: &Path) -> AppResult<String> {
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::{FileAccessMode, StorageFile};
    use windows::Storage::Streams::IRandomAccessStream;
    use windows::core::{HSTRING, Interface};

    let meta = fs::metadata(path).map_err(|e| AppError::io("inspect image size", e))?;
    if meta.len() > MAX_EXTRACT_BYTES {
        return Err(AppError::Io(format!(
            "Image exceeds {MAX_EXTRACT_BYTES}-byte OCR limit"
        )));
    }

    let engine = create_ocr_engine()?;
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
    let ras: IRandomAccessStream = stream
        .cast()
        .map_err(|e| AppError::Io(format!("Prepare image stream for OCR: {e}")))?;
    let text = ocr_image_stream(&ras, &engine, max_dim);
    let _ = stream.Close();
    text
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
    fn normalizes_ligatures_soft_hyphens_and_wrapped_words() {
        let raw = "ﬁnal\u{00AD} ﬂow normaliza-\ntion IT-\n301";
        assert_eq!(normalize_extracted_text(raw), "final flow normalization IT-\n301");
    }

    #[test]
    fn compute_ocr_dimensions_scales_small_and_oversized_images() {
        assert_eq!(compute_ocr_dimensions(0, 100, 4096), None);
        assert_eq!(compute_ocr_dimensions(500, 200, 4096), Some((1000, 400)));
        assert_eq!(compute_ocr_dimensions(4000, 2000, 4096), Some((2600, 1300)));
        assert_eq!(compute_ocr_dimensions(900, 10400, 4096), Some((354, 4096)));
    }

    #[test]
    fn prepare_and_invert_bgra_pixels_composite_alpha_and_detect_dark_frames() {
        let mut dark = vec![20, 20, 20, 255, 20, 20, 20, 255];
        assert!(prepare_bgra_pixels(&mut dark) < 40.0);
        invert_bgra_rgb(&mut dark);
        assert_eq!(dark, vec![235, 235, 235, 255, 235, 235, 235, 255]);

        let mut transparent = vec![0, 0, 0, 0];
        assert!(prepare_bgra_pixels(&mut transparent) > 250.0);
        assert_eq!(transparent, vec![255, 255, 255, 255]);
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

    #[cfg(windows)]
    #[test]
    fn ocr_handles_dark_mode_and_oversized_images_when_language_pack_available() {
        use windows::Media::Ocr::OcrEngine;
        let has_pack = OcrEngine::TryCreateFromUserProfileLanguages().is_ok()
            || OcrEngine::AvailableRecognizerLanguages()
                .map(|l| l.Size().unwrap_or(0) > 0)
                .unwrap_or(false);
        if !has_pack {
            return;
        }
        let tmp = tempdir().unwrap();

        let dark_img = tmp.path().join("dark_mode.png");
        let ps_dark = format!(
            "Add-Type -AssemblyName System.Drawing; \
             $bmp = New-Object System.Drawing.Bitmap(900, 180); \
             $g = [System.Drawing.Graphics]::FromImage($bmp); \
             $g.Clear([System.Drawing.Color]::FromArgb(18, 22, 32)); \
             $f = New-Object System.Drawing.Font('Arial', 42, [System.Drawing.FontStyle]::Bold); \
             $b = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(225, 232, 245)); \
             $g.DrawString('DATABASE QUIZ', $f, $b, 30, 50); \
             $bmp.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); \
             $b.Dispose(); $g.Dispose(); $bmp.Dispose()",
            dark_img.display().to_string().replace('\'', "''")
        );
        assert!(
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps_dark])
                .status()
                .unwrap()
                .success()
        );
        let dark_text = ocr_image_file(&dark_img).unwrap();
        assert!(
            dark_text.to_lowercase().contains("database") || dark_text.to_lowercase().contains("quiz"),
            "dark-mode OCR missed text: {dark_text:?}"
        );

        let max_dim = OcrEngine::MaxImageDimension().unwrap_or(4096);
        let tall_h = max_dim + 400;
        let tall_img = tmp.path().join("tall_scroll.png");
        let ps_tall = format!(
            "Add-Type -AssemblyName System.Drawing; \
             $bmp = New-Object System.Drawing.Bitmap(900, {tall_h}); \
             $g = [System.Drawing.Graphics]::FromImage($bmp); \
             $g.Clear([System.Drawing.Color]::White); \
             $f = New-Object System.Drawing.Font('Arial', 44, [System.Drawing.FontStyle]::Bold); \
             $g.DrawString('SYLLABUS NOTES', $f, [System.Drawing.Brushes]::Black, 30, 60); \
             $bmp.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); \
             $g.Dispose(); $bmp.Dispose()",
            tall_img.display().to_string().replace('\'', "''")
        );
        assert!(
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps_tall])
                .status()
                .unwrap()
                .success()
        );
        let tall_text = ocr_image_file(&tall_img).unwrap();
        assert!(
            tall_text.to_lowercase().contains("syllabus") || tall_text.to_lowercase().contains("notes"),
            "tall OCR missed text: {tall_text:?}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn scanned_pdf_with_embedded_jpeg_falls_back_to_cpu_ocr_cleanly() {
        use windows::Media::Ocr::OcrEngine;
        let has_pack = OcrEngine::TryCreateFromUserProfileLanguages().is_ok()
            || OcrEngine::AvailableRecognizerLanguages()
                .map(|l| l.Size().unwrap_or(0) > 0)
                .unwrap_or(false);
        if !has_pack {
            return;
        }
        let tmp = tempdir().unwrap();
        let jpg_path = tmp.path().join("scan_page.jpg");
        let ps = format!(
            "Add-Type -AssemblyName System.Drawing; \
             $bmp = New-Object System.Drawing.Bitmap(900, 180); \
             $g = [System.Drawing.Graphics]::FromImage($bmp); \
             $g.Clear([System.Drawing.Color]::White); \
             $f = New-Object System.Drawing.Font('Arial', 42, [System.Drawing.FontStyle]::Bold); \
             $g.DrawString('DATABASE NORMALIZATION', $f, [System.Drawing.Brushes]::Black, 20, 50); \
             $bmp.Save('{}', [System.Drawing.Imaging.ImageFormat]::Jpeg); \
             $g.Dispose(); $bmp.Dispose()",
            jpg_path.display().to_string().replace('\'', "''")
        );
        assert!(
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps])
                .status()
                .unwrap()
                .success()
        );
        let jpg_bytes = fs::read(&jpg_path).unwrap();

        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let img_id = doc.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => 900,
                "Height" => 180,
                "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8,
                "Filter" => "DCTDecode",
            },
            jpg_bytes,
        ));
        let resources_id = doc.add_object(dictionary! {
            "XObject" => dictionary! { "Im1" => img_id },
        });
        let content_id = doc.add_object(Stream::new(
            dictionary! {},
            b"q 900 0 0 180 0 0 cm /Im1 Do Q".to_vec(),
        ));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Resources" => resources_id,
            "MediaBox" => vec![0.into(), 0.into(), 900.into(), 180.into()],
            "Contents" => content_id,
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page_id.into()],
                "Count" => 1,
            }),
        );
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        let pdf_path = tmp.path().join("scanned_only.pdf");
        let mut pdf_bytes = Vec::new();
        doc.save_to(&mut pdf_bytes).unwrap();
        fs::write(&pdf_path, pdf_bytes).unwrap();

        let pdf_ocr = extract_pdf_text(&pdf_path).unwrap();
        assert!(
            pdf_ocr.to_lowercase().contains("database")
                || pdf_ocr.to_lowercase().contains("normalization"),
            "scanned PDF OCR fallback missed text: {pdf_ocr:?}"
        );
    }
}
