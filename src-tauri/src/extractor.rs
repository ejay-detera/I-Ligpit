use crate::error::{AppError, AppResult};
use lopdf::Document;
use std::fs;
use std::path::Path;
#[cfg(windows)]
use std::time::{Duration, Instant};

pub const MAX_EXTRACT_BYTES: u64 = 25 * 1024 * 1024;
pub const MAX_PDF_PAGES: usize = 3;
pub const MAX_EXTRACTED_BYTES: usize = 32 * 1024;

#[cfg(any(windows, test))]
const MIN_EMBEDDED_IMAGE_DIM: i64 = 64;
#[cfg(windows)]
const MAX_PDF_OCR_IMAGES: usize = 4;
#[cfg(windows)]
const MAX_PDF_IMAGE_BYTES: usize = 32 * 1024 * 1024;
#[cfg(windows)]
const OCR_IMAGE_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(windows)]
const PDF_OCR_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtractionNote {
    EncryptedPdf,
    NoOcrLanguagePack,
    OcrTimedOut,
    FileTooLarge,
    Unreadable,
}

impl ExtractionNote {
    pub fn reason_suffix(self) -> &'static str {
        match self {
            Self::EncryptedPdf => "encrypted PDF; text unreadable",
            Self::NoOcrLanguagePack => "no Windows OCR language pack installed",
            Self::OcrTimedOut => "text extraction timed out",
            Self::FileTooLarge => "file exceeds 25 MB content inspection limit",
            Self::Unreadable => "content could not be extracted",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractionResult {
    pub text: Option<String>,
    pub note: Option<ExtractionNote>,
}

impl From<Option<String>> for ExtractionResult {
    fn from(text: Option<String>) -> Self {
        Self { text, note: None }
    }
}

#[derive(Debug, Clone)]
enum ExtractFailure {
    EncryptedPdf,
    NoOcrLanguagePack,
    TimedOut(String),
    TooLarge(u64),
    Other(String),
}

impl ExtractFailure {
    fn note(&self) -> ExtractionNote {
        match self {
            Self::EncryptedPdf => ExtractionNote::EncryptedPdf,
            Self::NoOcrLanguagePack => ExtractionNote::NoOcrLanguagePack,
            Self::TimedOut(_) => ExtractionNote::OcrTimedOut,
            Self::TooLarge(_) => ExtractionNote::FileTooLarge,
            Self::Other(_) => ExtractionNote::Unreadable,
        }
    }
}

impl From<ExtractFailure> for AppError {
    fn from(err: ExtractFailure) -> Self {
        match err {
            ExtractFailure::EncryptedPdf => {
                Self::Io("PDF is encrypted (text unreadable)".to_string())
            }
            ExtractFailure::NoOcrLanguagePack => {
                Self::Io("No Windows OCR language pack installed".to_string())
            }
            ExtractFailure::TimedOut(msg) | ExtractFailure::Other(msg) => Self::Io(msg),
            ExtractFailure::TooLarge(limit) => {
                Self::Io(format!("File exceeds {limit}-byte extraction limit"))
            }
        }
    }
}

#[cfg(windows)]
macro_rules! winrt_await {
    ($op_res:expr, $timeout:expr, $context:expr) => {{
        let op = $op_res.map_err(|e| ExtractFailure::Other(format!("{}: {e}", $context)))?;
        let deadline = Instant::now() + $timeout;
        loop {
            match op.Status() {
                // AsyncStatus(0) == Started.
                Ok(status) if status.0 == 0 => {
                    if Instant::now() >= deadline {
                        let _ = op.Cancel();
                        break Err(ExtractFailure::TimedOut(format!(
                            "{} timed out after {}s",
                            $context,
                            $timeout.as_secs()
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Ok(_) => {
                    break op
                        .GetResults()
                        .map_err(|e| ExtractFailure::Other(format!("{}: {e}", $context)));
                }
                Err(e) => break Err(ExtractFailure::Other(format!("{}: {e}", $context))),
            }
        }
    }};
}

#[cfg(any(windows, test))]
fn select_top_pdf_image_indices(dims: &[(i64, i64)], max_images: usize) -> Vec<usize> {
    let mut ranked: Vec<(usize, u128)> = dims
        .iter()
        .enumerate()
        .filter_map(|(idx, &(w, h))| {
            if w >= MIN_EMBEDDED_IMAGE_DIM && h >= MIN_EMBEDDED_IMAGE_DIM {
                Some((idx, (w as u128).saturating_mul(h as u128)))
            } else {
                None
            }
        })
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(max_images);
    ranked.into_iter().map(|(idx, _)| idx).collect()
}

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

fn extract_pdf_text_from_doc(doc: &mut Document) -> Result<String, ExtractFailure> {
    if doc.is_encrypted() && doc.decrypt("").is_err() {
        return Err(ExtractFailure::EncryptedPdf);
    }
    let pages: Vec<u32> = doc.get_pages().keys().copied().take(MAX_PDF_PAGES).collect();
    if pages.is_empty() {
        return Ok(String::new());
    }
    let text = doc.extract_text(&pages).map_err(|e| match e {
        lopdf::Error::Decryption(_) => ExtractFailure::EncryptedPdf,
        other => ExtractFailure::Other(format!("Unable to extract PDF text: {other}")),
    })?;
    Ok(truncate_utf8(
        normalize_extracted_text(&text),
        MAX_EXTRACTED_BYTES,
    ))
}

fn load_pdf_doc_from_bytes(bytes: &[u8]) -> Result<Document, ExtractFailure> {
    if bytes.len() as u64 > MAX_EXTRACT_BYTES {
        return Err(ExtractFailure::TooLarge(MAX_EXTRACT_BYTES));
    }
    Document::load_mem(bytes).map_err(|e| match e {
        lopdf::Error::Decryption(_) => ExtractFailure::EncryptedPdf,
        other => ExtractFailure::Other(format!("Unable to parse PDF text: {other}")),
    })
}

pub fn extract_pdf_text_from_bytes(bytes: &[u8]) -> AppResult<String> {
    let mut doc = load_pdf_doc_from_bytes(bytes)?;
    Ok(extract_pdf_text_from_doc(&mut doc)?)
}

fn extract_pdf_text_inner(path: &Path) -> Result<String, ExtractFailure> {
    let meta = fs::metadata(path)
        .map_err(|e| ExtractFailure::Other(format!("inspect PDF size: {e}")))?;
    if meta.len() > MAX_EXTRACT_BYTES {
        return Err(ExtractFailure::TooLarge(MAX_EXTRACT_BYTES));
    }
    let bytes =
        fs::read(path).map_err(|e| ExtractFailure::Other(format!("read PDF bytes: {e}")))?;
    let mut doc = load_pdf_doc_from_bytes(&bytes)?;
    let lopdf_res = extract_pdf_text_from_doc(&mut doc);
    if matches!(lopdf_res, Err(ExtractFailure::EncryptedPdf)) {
        return lopdf_res;
    }
    if let Ok(ref text) = lopdf_res
        && count_alnum(text) >= MIN_PDF_TEXT_ALNUM
    {
        return lopdf_res;
    }

    #[cfg(windows)]
    {
        match ocr_pdf_embedded_images(&doc) {
            Ok(ocr_text) => {
                let best_lopdf = lopdf_res.as_ref().map(|t| count_alnum(t)).unwrap_or(0);
                if count_alnum(&ocr_text) > best_lopdf {
                    return Ok(ocr_text);
                }
            }
            Err(err @ (ExtractFailure::NoOcrLanguagePack | ExtractFailure::TimedOut(_))) => {
                if lopdf_res
                    .as_ref()
                    .map(|t| t.trim().is_empty())
                    .unwrap_or(true)
                {
                    return Err(err);
                }
            }
            Err(_) => {}
        }
    }

    lopdf_res
}

pub fn extract_pdf_text(path: &Path) -> AppResult<String> {
    Ok(extract_pdf_text_inner(path)?)
}

#[cfg(windows)]
fn create_ocr_engine() -> Result<windows::Media::Ocr::OcrEngine, ExtractFailure> {
    use windows::Media::Ocr::OcrEngine;

    match OcrEngine::TryCreateFromUserProfileLanguages() {
        Ok(e) => Ok(e),
        Err(_) => {
            let langs = OcrEngine::AvailableRecognizerLanguages()
                .map_err(|e| ExtractFailure::Other(format!("Windows OCR unavailable: {e}")))?;
            if langs.Size().unwrap_or(0) == 0 {
                return Err(ExtractFailure::NoOcrLanguagePack);
            }
            let first = langs
                .GetAt(0)
                .map_err(|e| ExtractFailure::Other(format!("Read OCR language pack: {e}")))?;
            OcrEngine::TryCreateFromLanguage(&first)
                .map_err(|e| ExtractFailure::Other(format!("Create Windows OCR engine: {e}")))
        }
    }
}

#[cfg(windows)]
fn recognize_bgra_pixels(
    engine: &windows::Media::Ocr::OcrEngine,
    width: u32,
    height: u32,
    pixels: &[u8],
    timeout: Duration,
) -> Result<String, ExtractFailure> {
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Storage::Streams::DataWriter;

    let writer = DataWriter::new()
        .map_err(|e| ExtractFailure::Other(format!("Create OCR pixel buffer writer: {e}")))?;
    writer
        .WriteBytes(pixels)
        .map_err(|e| ExtractFailure::Other(format!("Write OCR pixel bytes: {e}")))?;
    let buffer = writer
        .DetachBuffer()
        .map_err(|e| ExtractFailure::Other(format!("Detach OCR pixel buffer: {e}")))?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        width as i32,
        height as i32,
    )
    .map_err(|e| ExtractFailure::Other(format!("Create bitmap for OCR: {e}")))?;
    let result = winrt_await!(engine.RecognizeAsync(&bitmap), timeout, "Run Windows OCR");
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
        .map_err(|e| ExtractFailure::Other(format!("Read OCR text: {e}")))
}

#[cfg(windows)]
fn ocr_image_stream(
    stream: &windows::Storage::Streams::IRandomAccessStream,
    engine: &windows::Media::Ocr::OcrEngine,
    max_dim: u32,
    timeout: Duration,
) -> Result<String, ExtractFailure> {
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    };

    let deadline = Instant::now() + timeout;
    let remaining_or_timeout = || {
        deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| {
                ExtractFailure::TimedOut(format!(
                    "Image OCR timed out after {}s",
                    timeout.as_secs()
                ))
            })
    };

    let decoder = winrt_await!(
        BitmapDecoder::CreateAsync(stream),
        remaining_or_timeout()?,
        "Decode image for OCR"
    )?;
    let raw_w = decoder
        .OrientedPixelWidth()
        .or_else(|_| decoder.PixelWidth())
        .unwrap_or(0);
    let raw_h = decoder
        .OrientedPixelHeight()
        .or_else(|_| decoder.PixelHeight())
        .unwrap_or(0);
    let Some((target_w, target_h)) = compute_ocr_dimensions(raw_w, raw_h, max_dim) else {
        return Err(ExtractFailure::Other(format!(
            "Image dimensions ({raw_w}x{raw_h}) outside OCR limits"
        )));
    };

    let transform = BitmapTransform::new()
        .map_err(|e| ExtractFailure::Other(format!("Create bitmap transform for OCR: {e}")))?;
    if target_w != raw_w || target_h != raw_h {
        transform
            .SetScaledWidth(target_w)
            .map_err(|e| ExtractFailure::Other(format!("Scale OCR width: {e}")))?;
        transform
            .SetScaledHeight(target_h)
            .map_err(|e| ExtractFailure::Other(format!("Scale OCR height: {e}")))?;
    }

    let provider = winrt_await!(
        decoder.GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        ),
        remaining_or_timeout()?,
        "Extract bitmap pixels for OCR"
    )?;
    let raw_pixels = provider
        .DetachPixelData()
        .map_err(|e| ExtractFailure::Other(format!("Read bitmap pixels for OCR: {e}")))?;
    let expected_len = (target_w as usize)
        .saturating_mul(target_h as usize)
        .saturating_mul(4);
    let mut pixels: Vec<u8> = raw_pixels[..].to_vec();
    if pixels.len() < expected_len {
        return Err(ExtractFailure::Other(
            "Decoded image pixel buffer shorter than expected".to_string(),
        ));
    }

    let avg_luma = prepare_bgra_pixels(&mut pixels);
    if avg_luma < DARK_IMAGE_LUMA_THRESHOLD {
        invert_bgra_rgb(&mut pixels);
    }

    let first = recognize_bgra_pixels(
        engine,
        target_w,
        target_h,
        &pixels,
        remaining_or_timeout()?,
    )?;
    let best = if count_alnum(&first) < MIN_OCR_RETRY_ALNUM
        && let Ok(rem) = remaining_or_timeout()
    {
        invert_bgra_rgb(&mut pixels);
        if let Ok(alt) = recognize_bgra_pixels(engine, target_w, target_h, &pixels, rem)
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
fn ocr_encoded_image_bytes(
    bytes: &[u8],
    engine: &windows::Media::Ocr::OcrEngine,
    max_dim: u32,
    timeout: Duration,
) -> Result<String, ExtractFailure> {
    use windows::Storage::Streams::{DataWriter, IRandomAccessStream, InMemoryRandomAccessStream};
    use windows::core::Interface;

    let deadline = Instant::now() + timeout;
    let remaining_or_timeout = || {
        deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| {
                ExtractFailure::TimedOut(format!(
                    "Embedded image OCR timed out after {}s",
                    timeout.as_secs()
                ))
            })
    };

    let stream = InMemoryRandomAccessStream::new()
        .map_err(|e| ExtractFailure::Other(format!("Create in-memory image stream: {e}")))?;
    let writer = DataWriter::CreateDataWriter(&stream)
        .map_err(|e| ExtractFailure::Other(format!("Create image stream writer: {e}")))?;
    writer
        .WriteBytes(bytes)
        .map_err(|e| ExtractFailure::Other(format!("Write embedded image bytes: {e}")))?;
    winrt_await!(writer.StoreAsync(), remaining_or_timeout()?, "Write OCR stream")?;
    winrt_await!(writer.FlushAsync(), remaining_or_timeout()?, "Flush OCR stream")?;
    let _ = writer.DetachStream();
    let _ = writer.Close();
    let _ = stream.Seek(0);

    let text = stream
        .cast::<IRandomAccessStream>()
        .map_err(|e| ExtractFailure::Other(format!("Cast image stream: {e}")))
        .and_then(|ras| ocr_image_stream(&ras, engine, max_dim, remaining_or_timeout()?));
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
fn ocr_pdf_embedded_images(doc: &Document) -> Result<String, ExtractFailure> {
    use windows::Media::Ocr::OcrEngine;

    let engine = create_ocr_engine()?;
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(4096);
    let page_ids: Vec<lopdf::ObjectId> =
        doc.get_pages().values().copied().take(MAX_PDF_PAGES).collect();
    let mut all_images = Vec::new();
    for page_id in page_ids {
        if let Ok(images) = doc.get_page_images(page_id) {
            all_images.extend(images);
        }
    }
    let dims: Vec<(i64, i64)> = all_images.iter().map(|img| (img.width, img.height)).collect();
    let selected_indices = select_top_pdf_image_indices(&dims, MAX_PDF_OCR_IMAGES);

    let pdf_deadline = Instant::now() + PDF_OCR_TIMEOUT;
    let mut combined = String::new();
    let mut saw_timeout = false;

    for idx in selected_indices {
        let Some(remaining) = pdf_deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
        else {
            saw_timeout = true;
            break;
        };
        let img = &all_images[idx];
        let img_budget = remaining.min(OCR_IMAGE_TIMEOUT);
        let filters = img.filters.as_deref().unwrap_or(&[]);
        let page_text = if filters.iter().any(|f| f == "DCTDecode" || f == "JPXDecode") {
            match ocr_encoded_image_bytes(img.content, &engine, max_dim, img_budget) {
                Ok(text) => Some(text),
                Err(ExtractFailure::TimedOut(_)) => {
                    saw_timeout = true;
                    None
                }
                Err(_) => None,
            }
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
            if let Some(raw) = decompressed
                && let Some(mut bgra) = raw_pdf_pixels_to_bgra(
                    &raw,
                    img.width as usize,
                    img.height as usize,
                    img.color_space.as_deref(),
                )
            {
                let avg_luma = prepare_bgra_pixels(&mut bgra);
                if avg_luma < DARK_IMAGE_LUMA_THRESHOLD {
                    invert_bgra_rgb(&mut bgra);
                }
                match recognize_bgra_pixels(
                    &engine,
                    img.width as u32,
                    img.height as u32,
                    &bgra,
                    img_budget,
                ) {
                    Ok(first) => {
                        let best = if count_alnum(&first) < MIN_OCR_RETRY_ALNUM
                            && let Some(retry_rem) =
                                pdf_deadline.checked_duration_since(Instant::now())
                            && !retry_rem.is_zero()
                        {
                            invert_bgra_rgb(&mut bgra);
                            match recognize_bgra_pixels(
                                &engine,
                                img.width as u32,
                                img.height as u32,
                                &bgra,
                                retry_rem.min(OCR_IMAGE_TIMEOUT),
                            ) {
                                Ok(alt) if count_alnum(&alt) > count_alnum(&first) => alt,
                                _ => first,
                            }
                        } else {
                            first
                        };
                        Some(normalize_extracted_text(&best))
                    }
                    Err(ExtractFailure::TimedOut(_)) => {
                        saw_timeout = true;
                        None
                    }
                    Err(_) => None,
                }
            } else {
                None
            }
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

    if combined.trim().is_empty() && saw_timeout {
        return Err(ExtractFailure::TimedOut(format!(
            "PDF OCR timed out after {}s",
            PDF_OCR_TIMEOUT.as_secs()
        )));
    }

    Ok(truncate_utf8(combined, MAX_EXTRACTED_BYTES))
}

#[cfg(windows)]
fn ocr_image_file_inner(path: &Path) -> Result<String, ExtractFailure> {
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::{FileAccessMode, StorageFile};
    use windows::Storage::Streams::IRandomAccessStream;
    use windows::core::{HSTRING, Interface};

    let meta = fs::metadata(path)
        .map_err(|e| ExtractFailure::Other(format!("inspect image size: {e}")))?;
    if meta.len() > MAX_EXTRACT_BYTES {
        return Err(ExtractFailure::TooLarge(MAX_EXTRACT_BYTES));
    }

    let deadline = Instant::now() + OCR_IMAGE_TIMEOUT;
    let remaining_or_timeout = || {
        deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| {
                ExtractFailure::TimedOut(format!(
                    "Image OCR timed out after {}s",
                    OCR_IMAGE_TIMEOUT.as_secs()
                ))
            })
    };

    let engine = create_ocr_engine()?;
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(4096);
    let normalized = crate::mover::clean_path(
        fs::canonicalize(path)
            .map_err(|e| ExtractFailure::Other(format!("canonicalize image path: {e}")))?,
    );
    let hpath = HSTRING::from(normalized.as_os_str());
    let file = winrt_await!(
        StorageFile::GetFileFromPathAsync(&hpath),
        remaining_or_timeout()?,
        "Open image for OCR"
    )?;
    let stream = winrt_await!(
        file.OpenAsync(FileAccessMode::Read),
        remaining_or_timeout()?,
        "Open image stream for OCR"
    )?;
    let ras: IRandomAccessStream = stream
        .cast()
        .map_err(|e| ExtractFailure::Other(format!("Prepare image stream for OCR: {e}")))?;
    let text = ocr_image_stream(&ras, &engine, max_dim, remaining_or_timeout()?);
    let _ = stream.Close();
    text
}

#[cfg(windows)]
pub fn ocr_image_file(path: &Path) -> AppResult<String> {
    Ok(ocr_image_file_inner(path)?)
}

#[cfg(not(windows))]
fn ocr_image_file_inner(_path: &Path) -> Result<String, ExtractFailure> {
    Err(ExtractFailure::Other(
        "Native OCR is supported on Windows 10/11 only".to_string(),
    ))
}

#[cfg(not(windows))]
pub fn ocr_image_file(_path: &Path) -> AppResult<String> {
    Err(AppError::Io(
        "Native OCR is supported on Windows 10/11 only".to_string(),
    ))
}

pub fn extract_text_with_note(path: &Path) -> ExtractionResult {
    let res = if is_pdf(path) {
        extract_pdf_text_inner(path)
    } else if is_ocr_image(path) {
        ocr_image_file_inner(path)
    } else {
        return ExtractionResult::default();
    };
    match res {
        Ok(raw) if !raw.trim().is_empty() => ExtractionResult {
            text: Some(raw),
            note: None,
        },
        Ok(_) => ExtractionResult::default(),
        Err(err) => ExtractionResult {
            text: None,
            note: Some(err.note()),
        },
    }
}

pub fn extract_text_for_file(path: &Path) -> Option<String> {
    extract_text_with_note(path).text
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

    #[test]
    fn select_top_pdf_image_indices_prefers_largest_and_filters_small_icons() {
        let dims = vec![
            (32, 32),     // ignored (< 64)
            (100, 100),   // 10k
            (1200, 900),  // 1.08M (rank 2)
            (64, 63),     // ignored (< 64)
            (2000, 1000), // 2.0M (rank 1)
            (300, 300),   // 90k
            (800, 600),   // 480k (rank 3)
            (500, 500),   // 250k (rank 4)
        ];
        assert_eq!(select_top_pdf_image_indices(&dims, 4), vec![4, 2, 6, 7]);
    }

    #[test]
    fn encrypted_pdf_reports_encrypted_note_without_panicking() {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let encrypt_id = doc.add_object(dictionary! {
            "Filter" => "Standard",
            "V" => 2,
            "R" => 3,
            "Length" => 128,
            "P" => -4,
            "O" => lopdf::Object::string_literal("ownersecret"),
            "U" => lopdf::Object::string_literal("usersecret"),
        });
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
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
        doc.trailer.set("Encrypt", encrypt_id);

        let tmp = tempdir().unwrap();
        let pdf_path = tmp.path().join("locked.pdf");
        let mut pdf_bytes = Vec::new();
        doc.save_to(&mut pdf_bytes).unwrap();
        fs::write(&pdf_path, pdf_bytes).unwrap();

        let res = extract_text_with_note(&pdf_path);
        assert_eq!(res.text, None);
        assert_eq!(res.note, Some(ExtractionNote::EncryptedPdf));
        assert!(extract_pdf_text(&pdf_path).is_err());
    }
}
