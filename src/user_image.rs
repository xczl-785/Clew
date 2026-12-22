//! Bounded, metadata-free preparation of explicit user-selected raster bytes.
//! This policy is independent of MCP output images and does not read paths/URLs.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{fmt, sync::Arc};

pub const MAX_SOURCE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: usize = 512 * 1024;
pub const MAX_IMAGES_PER_INPUT: usize = 4;
pub const MAX_INPUT_IMAGE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_IMAGE_DIMENSION: u32 = 2048;
const MAX_SOURCE_DIMENSION: u32 = 8192;
const MAX_SOURCE_PIXELS: u64 = 16_000_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageAttachmentRef {
    pub id: String,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub byte_len: usize,
}
impl ImageAttachmentRef {
    /// Structural check only. Blob ownership and hash equality belong to the store.
    pub fn is_valid(&self) -> bool {
        self.id.len() == 64
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && matches!(self.mime.as_str(), "image/png" | "image/jpeg")
            && (1..=MAX_IMAGE_DIMENSION).contains(&self.width)
            && (1..=MAX_IMAGE_DIMENSION).contains(&self.height)
            && (1..=MAX_IMAGE_BYTES).contains(&self.byte_len)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageError {
    InputTooLarge,
    UnsupportedFormat,
    InvalidImage,
    Animated,
    Dimensions,
    OutputTooLarge,
    EncodeFailed,
    NotNormalized,
}
impl ImageError {
    pub fn code(self) -> &'static str {
        match self {
            Self::InputTooLarge => "image_input_too_large",
            Self::UnsupportedFormat => "image_unsupported_format",
            Self::InvalidImage => "image_invalid",
            Self::Animated => "image_animated",
            Self::Dimensions => "image_dimensions",
            Self::OutputTooLarge => "image_output_too_large",
            Self::EncodeFailed => "image_encode_failed",
            Self::NotNormalized => "image_not_normalized",
        }
    }
}
impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}
impl std::error::Error for ImageError {}

#[derive(Clone, PartialEq, Eq)]
pub struct PreparedUserImage {
    reference: ImageAttachmentRef,
    bytes: Arc<[u8]>,
}
impl fmt::Debug for PreparedUserImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PreparedUserImage")
            .field("reference", &self.reference)
            .finish()
    }
}
impl PreparedUserImage {
    pub fn prepare(raw: &[u8]) -> Result<Self, ImageError> {
        if raw.len() > MAX_SOURCE_BYTES {
            return Err(ImageError::InputTooLarge);
        }
        let (envelope, pixels) = decode(raw, false)?;
        normalize(pixels, envelope.orientation)
    }
    /// Normalize tightly packed RGBA8 pixels decoded by the native clipboard.
    /// Check the source dimensions and exact buffer size before resizing or encoding.
    pub fn prepare_rgba(width: usize, height: usize, rgba: Vec<u8>) -> Result<Self, ImageError> {
        let width = u32::try_from(width).map_err(|_| ImageError::Dimensions)?;
        let height = u32::try_from(height).map_err(|_| ImageError::Dimensions)?;
        check_dimensions(width, height, false)?;
        if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
            return Err(ImageError::InvalidImage);
        }
        let pixels =
            image::RgbaImage::from_raw(width, height, rgba).ok_or(ImageError::InvalidImage)?;
        normalize(
            image::DynamicImage::ImageRgba8(pixels),
            image::metadata::Orientation::NoTransforms,
        )
    }
    pub fn from_prepared(raw: &[u8]) -> Result<Self, ImageError> {
        if raw.len() > MAX_IMAGE_BYTES {
            return Err(ImageError::OutputTooLarge);
        }
        let (envelope, _pixels) = decode(raw, true)?;
        Ok(Self::new(
            raw.to_vec(),
            envelope.mime,
            envelope.width,
            envelope.height,
        ))
    }
    fn new(bytes: Vec<u8>, mime: &str, width: u32, height: u32) -> Self {
        let hash = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let id = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        Self {
            reference: ImageAttachmentRef {
                id,
                mime: mime.into(),
                width,
                height,
                byte_len: bytes.len(),
            },
            bytes: bytes.into(),
        }
    }
    /// Bounded derivative for the history strip only. This is never attached to
    /// model input or written to a Thread. The full normalized image is unchanged.
    pub fn thumbnail(&self) -> Result<Self, ImageError> {
        let (_envelope, mut pixels) = decode(&self.bytes, true)?;
        let edge = pixels.width().max(pixels.height());
        if edge > 160 {
            pixels = resize(pixels, 160);
        }
        loop {
            let bytes = encode_png(&pixels)?;
            if bytes.len() <= 64 * 1024 {
                return Ok(Self::new(
                    bytes,
                    "image/png",
                    pixels.width(),
                    pixels.height(),
                ));
            }
            let edge = pixels.width().max(pixels.height());
            if edge <= 112 {
                return Err(ImageError::OutputTooLarge);
            }
            pixels = resize(pixels, 112);
        }
    }

    pub fn reference(&self) -> &ImageAttachmentRef {
        &self.reference
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    /// Construct only at a bounded preview or provider serialization boundary.
    /// Never persist this string or include it in diagnostics.
    pub fn data_url(&self) -> String {
        let mut result = format!("data:{};base64,", self.reference.mime);
        STANDARD.encode_string(&self.bytes, &mut result);
        result
    }
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
// Hard checks protect application pixel buffers. Codec-internal memory is still
// bounded by the accepted dimensions/format, not a promised process RSS limit.
const MAX_PIXEL_BYTES: u64 = MAX_SOURCE_PIXELS * 4;

fn check_dimensions(width: u32, height: u32, normalized: bool) -> Result<(), ImageError> {
    let side = if normalized {
        MAX_IMAGE_DIMENSION
    } else {
        MAX_SOURCE_DIMENSION
    };
    if width == 0
        || height == 0
        || width > side
        || height > side
        || u64::from(width) * u64::from(height) > MAX_SOURCE_PIXELS
    {
        return Err(ImageError::Dimensions);
    }
    Ok(())
}

struct Envelope {
    width: u32,
    height: u32,
    orientation: image::metadata::Orientation,
    mime: &'static str,
}

// Parse the entire bounded container before the pixel allocation. Only pixel
// chunks enter the PNG decoder: compressed text/ICC metadata is never inflated.
fn png_envelope(raw: &[u8], normalized: bool) -> Result<(Envelope, Vec<u8>), ImageError> {
    let mut tail = raw
        .strip_prefix(PNG_SIGNATURE)
        .ok_or(ImageError::InvalidImage)?;
    let mut info = None;
    let mut filtered = Vec::with_capacity(raw.len());
    filtered.extend_from_slice(PNG_SIGNATURE);
    let (mut idat, mut ended_idat, mut palette, mut transparency) = (false, false, false, false);
    let mut orientation = image::metadata::Orientation::NoTransforms;
    let mut exif = false;
    while tail.len() >= 12 {
        let len = u32::from_be_bytes(tail[..4].try_into().unwrap()) as usize;
        let kind: &[u8; 4] = tail[4..8].try_into().unwrap();
        if len > tail.len() - 12
            || !kind.iter().all(u8::is_ascii_alphabetic)
            || !kind[2].is_ascii_uppercase()
            || (info.is_none() && kind != b"IHDR")
        {
            return Err(ImageError::InvalidImage);
        }
        let data = &tail[8..8 + len];
        let chunk = &tail[..12 + len];
        tail = &tail[12 + len..];
        if idat && kind != b"IDAT" {
            ended_idat = true;
        }
        let keep = match kind {
            b"IHDR" if info.is_none() && data.len() == 13 => {
                let width = u32::from_be_bytes(data[..4].try_into().unwrap());
                let height = u32::from_be_bytes(data[4..8].try_into().unwrap());
                check_dimensions(width, height, normalized)?;
                if !matches!(
                    (data[9], data[8]),
                    (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) | (2 | 4 | 6, 8 | 16)
                ) || data[10] != 0
                    || data[11] != 0
                    || data[12] > 1
                {
                    return Err(ImageError::InvalidImage);
                }
                if normalized && (data[8] != 8 || !matches!(data[9], 2 | 6) || data[12] != 0) {
                    return Err(ImageError::NotNormalized);
                }
                info = Some((width, height));
                true
            }
            b"IDAT" if !ended_idat => {
                idat = true;
                true
            }
            b"PLTE" if !idat && !palette && !normalized => {
                palette = true;
                true
            }
            b"tRNS" if !idat && !transparency && !normalized => {
                transparency = true;
                true
            }
            b"IEND" if data.is_empty() && tail.is_empty() && idat => {
                filtered.extend_from_slice(chunk);
                let (width, height) = info.ok_or(ImageError::InvalidImage)?;
                return Ok((
                    Envelope {
                        width,
                        height,
                        orientation,
                        mime: "image/png",
                    },
                    filtered,
                ));
            }
            b"acTL" | b"fcTL" | b"fdAT" => return Err(ImageError::Animated),
            b"eXIf" if !exif && !normalized => {
                exif = true;
                orientation = image::metadata::Orientation::from_exif_chunk(data)
                    .unwrap_or(image::metadata::Orientation::NoTransforms);
                false
            }
            b"eXIf" if exif => return Err(ImageError::InvalidImage),
            _ if kind[0].is_ascii_lowercase() && !normalized => false,
            _ if kind[0].is_ascii_lowercase() && normalized => {
                return Err(ImageError::NotNormalized);
            }
            _ => return Err(ImageError::InvalidImage),
        };
        if keep {
            filtered.extend_from_slice(chunk);
        }
    }
    Err(ImageError::InvalidImage)
}

// Check dimensions before constructing the codec, and ensure a real terminating
// EOI (the JPEG decoder is intentionally tolerant of some truncated streams).
fn jpeg_envelope(raw: &[u8], normalized: bool) -> Result<Envelope, ImageError> {
    if !raw.starts_with(&[0xff, 0xd8]) {
        return Err(ImageError::InvalidImage);
    }
    let mut at = 2;
    let mut info = None;
    let mut entropy = false;
    let mut had_scan = false;
    let mut orientation = image::metadata::Orientation::NoTransforms;
    let mut exif = false;
    while at < raw.len() {
        if entropy {
            while at < raw.len() && raw[at] != 0xff {
                at += 1;
            }
        }
        if at == raw.len() || raw[at] != 0xff {
            return Err(ImageError::InvalidImage);
        }
        while at < raw.len() && raw[at] == 0xff {
            at += 1;
        }
        let marker = *raw.get(at).ok_or(ImageError::InvalidImage)?;
        at += 1;
        if entropy && (marker == 0 || (0xd0..=0xd7).contains(&marker)) {
            continue;
        }
        entropy = false;
        if marker == 0xd9 && at == raw.len() && had_scan {
            let (width, height) = info.ok_or(ImageError::InvalidImage)?;
            return Ok(Envelope {
                width,
                height,
                orientation,
                mime: "image/jpeg",
            });
        }
        if matches!(marker, 0 | 0x01 | 0xd0..=0xd9) || raw.len() - at < 2 {
            return Err(ImageError::InvalidImage);
        }
        let len = u16::from_be_bytes(raw[at..at + 2].try_into().unwrap()) as usize;
        if len < 2 || len > raw.len() - at {
            return Err(ImageError::InvalidImage);
        }
        let data = &raw[at + 2..at + len];
        at += len;
        match marker {
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                if !matches!(marker, 0xc0..=0xc2) {
                    return Err(ImageError::UnsupportedFormat);
                }
                if info.is_some() || data.len() < 6 || data[0] != 8 {
                    return Err(ImageError::InvalidImage);
                }
                let height = u16::from_be_bytes(data[1..3].try_into().unwrap()) as u32;
                let width = u16::from_be_bytes(data[3..5].try_into().unwrap()) as u32;
                check_dimensions(width, height, normalized)?;
                if !matches!(data[5], 1 | 3 | 4) || data.len() != 6 + usize::from(data[5]) * 3 {
                    return Err(ImageError::InvalidImage);
                }
                if normalized && marker != 0xc0 {
                    return Err(ImageError::NotNormalized);
                }
                info = Some((width, height));
            }
            0xda => {
                if info.is_none() {
                    return Err(ImageError::InvalidImage);
                }
                had_scan = true;
                entropy = true;
            }
            0xe1 if data.starts_with(b"Exif\0\0") && !normalized => {
                if exif {
                    return Err(ImageError::InvalidImage);
                }
                exif = true;
                orientation = image::metadata::Orientation::from_exif_chunk(&data[6..])
                    .unwrap_or(image::metadata::Orientation::NoTransforms);
            }
            0xe0 if normalized => {
                // The fresh encoder's minimal JFIF header has no thumbnail or private text.
                if data.len() != 14 || !data.starts_with(b"JFIF\0") || data[12..] != [0, 0] {
                    return Err(ImageError::NotNormalized);
                }
            }
            0xe1..=0xef | 0xfe if normalized => return Err(ImageError::NotNormalized),
            _ => {}
        }
    }
    Err(ImageError::InvalidImage)
}

fn decode(raw: &[u8], normalized: bool) -> Result<(Envelope, image::DynamicImage), ImageError> {
    use image::{DynamicImage, ImageBuffer, ImageDecoder};
    if raw.starts_with(PNG_SIGNATURE) {
        let (info, filtered) = png_envelope(raw, normalized)?;
        let mut options = png::DecodeOptions::default();
        options.set_ignore_adler32(false);
        options.set_skip_ancillary_crc_failures(false);
        options.set_ignore_text_chunk(true);
        options.set_ignore_iccp_chunk(true);
        let mut decoder = png::Decoder::new_with_options(filtered.as_slice(), options);
        decoder.set_limits(png::Limits {
            bytes: 16 * 1024 * 1024,
        });
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|_| ImageError::InvalidImage)?;
        let size = reader.output_buffer_size();
        if size == 0 || size as u64 > MAX_PIXEL_BYTES {
            return Err(ImageError::Dimensions);
        }
        let mut pixels = vec![0; size];
        let frame = reader
            .next_frame(&mut pixels)
            .map_err(|_| ImageError::InvalidImage)?;
        reader.finish().map_err(|_| ImageError::InvalidImage)?;
        if frame.width != info.width || frame.height != info.height || frame.buffer_size() != size {
            return Err(ImageError::InvalidImage);
        }
        let (w, h) = (info.width, info.height);
        let image = match frame.color_type {
            png::ColorType::Rgba => DynamicImage::ImageRgba8(
                ImageBuffer::from_raw(w, h, pixels).ok_or(ImageError::InvalidImage)?,
            ),
            png::ColorType::Rgb => DynamicImage::ImageRgb8(
                ImageBuffer::from_raw(w, h, pixels).ok_or(ImageError::InvalidImage)?,
            ),
            png::ColorType::Grayscale => DynamicImage::ImageLuma8(
                ImageBuffer::from_raw(w, h, pixels).ok_or(ImageError::InvalidImage)?,
            ),
            png::ColorType::GrayscaleAlpha => DynamicImage::ImageLumaA8(
                ImageBuffer::from_raw(w, h, pixels).ok_or(ImageError::InvalidImage)?,
            ),
            _ => return Err(ImageError::InvalidImage),
        };
        Ok((info, image))
    } else if raw.starts_with(&[0xff, 0xd8]) {
        let info = jpeg_envelope(raw, normalized)?;
        let mut decoder = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(raw))
            .map_err(|_| ImageError::InvalidImage)?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_SOURCE_DIMENSION);
        limits.max_image_height = Some(MAX_SOURCE_DIMENSION);
        limits.max_alloc = Some(MAX_PIXEL_BYTES);
        decoder
            .set_limits(limits)
            .map_err(|_| ImageError::Dimensions)?;
        if decoder.dimensions() != (info.width, info.height)
            || decoder.total_bytes() > MAX_PIXEL_BYTES
        {
            return Err(ImageError::Dimensions);
        }
        let image = DynamicImage::from_decoder(decoder).map_err(|_| ImageError::InvalidImage)?;
        Ok((info, image))
    } else if !normalized {
        use image::codecs::{bmp::BmpDecoder, gif::GifDecoder, webp::WebPDecoder};
        let cursor = std::io::Cursor::new(raw);
        if raw.starts_with(b"GIF87a") || raw.starts_with(b"GIF89a") {
            // GifDecoder's ImageDecoder reads just the first displayed frame.
            decode_source(
                GifDecoder::new(cursor).map_err(|_| ImageError::InvalidImage)?,
                "image/gif",
            )
        } else if raw.starts_with(b"BM") {
            decode_source(
                BmpDecoder::new(cursor).map_err(|_| ImageError::InvalidImage)?,
                "image/bmp",
            )
        } else if raw.starts_with(b"RIFF") && raw.get(8..12) == Some(b"WEBP") {
            let decoder = WebPDecoder::new(cursor).map_err(|_| ImageError::InvalidImage)?;
            if decoder.has_animation() {
                return Err(ImageError::Animated);
            }
            decode_source(decoder, "image/webp")
        } else {
            Err(ImageError::UnsupportedFormat)
        }
    } else {
        Err(ImageError::UnsupportedFormat)
    }
}

fn decode_source(
    mut decoder: impl image::ImageDecoder,
    mime: &'static str,
) -> Result<(Envelope, image::DynamicImage), ImageError> {
    let (width, height) = decoder.dimensions();
    check_dimensions(width, height, false)?;
    let size = decoder.total_bytes();
    if size == 0 || size > MAX_PIXEL_BYTES {
        return Err(ImageError::Dimensions);
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_DIMENSION);
    limits.max_image_height = Some(MAX_SOURCE_DIMENSION);
    // GIF may allocate a frame rectangle in addition to the logical screen.
    limits.max_alloc = Some(MAX_PIXEL_BYTES - size);
    decoder
        .set_limits(limits)
        .map_err(|_| ImageError::Dimensions)?;
    let orientation = decoder
        .orientation()
        .map_err(|_| ImageError::InvalidImage)?;
    let pixels = image::DynamicImage::from_decoder(decoder).map_err(|error| match error {
        image::ImageError::Limits(_) => ImageError::Dimensions,
        _ => ImageError::InvalidImage,
    })?;
    Ok((
        Envelope {
            width,
            height,
            orientation,
            mime,
        },
        pixels,
    ))
}

struct BoundedOutput {
    bytes: Vec<u8>,
    overflow: bool,
}
impl BoundedOutput {
    fn new() -> Self {
        Self {
            bytes: Vec::with_capacity(MAX_IMAGE_BYTES),
            overflow: false,
        }
    }
    fn finish(self, success: bool) -> Result<Vec<u8>, ImageError> {
        if self.overflow {
            Err(ImageError::OutputTooLarge)
        } else if !success {
            Err(ImageError::EncodeFailed)
        } else {
            Ok(self.bytes)
        }
    }
}
impl std::io::Write for BoundedOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.overflow || bytes.len() > MAX_IMAGE_BYTES - self.bytes.len() {
            self.overflow = true;
            return Err(std::io::Error::other("prepared image output limit"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn encode_png(image: &image::DynamicImage) -> Result<Vec<u8>, ImageError> {
    use std::io::Write;
    let mut output = BoundedOutput::new();
    let result = (|| -> Result<(), png::EncodingError> {
        let mut encoder = png::Encoder::new(&mut output, image.width(), image.height());
        encoder.set_color(if image.color().has_alpha() {
            png::ColorType::Rgba
        } else {
            png::ColorType::Rgb
        });
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_adaptive_filter(png::AdaptiveFilterType::Adaptive);
        let mut writer = encoder.write_header()?;
        let mut stream = writer.stream_writer_with_size(8 * 1024)?;
        stream.write_all(image.as_bytes())?;
        stream.finish()?;
        writer.finish()
    })();
    output.finish(result.is_ok())
}

fn encode_jpeg(image: &image::DynamicImage, quality: u8) -> Result<Vec<u8>, ImageError> {
    let mut output = BoundedOutput::new();
    let result = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, quality)
        .encode_image(image);
    output.finish(result.is_ok())
}

// image::resize expects premultiplied alpha. Work in-place before the bounded
// resample so invisible RGB cannot fringe a transparent screenshot's edges.
fn resize(mut pixels: image::DynamicImage, edge: u32) -> image::DynamicImage {
    if let Some(rgba) = pixels.as_mut_rgba8() {
        for pixel in rgba.pixels_mut() {
            let alpha = u16::from(pixel[3]);
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
            }
        }
    }
    let mut result = pixels.resize(edge, edge, image::imageops::FilterType::Triangle);
    if let Some(rgba) = result.as_mut_rgba8() {
        for pixel in rgba.pixels_mut() {
            let alpha = u16::from(pixel[3]);
            for channel in &mut pixel.0[..3] {
                *channel = if alpha == 0 {
                    0
                } else {
                    ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8
                };
            }
        }
    }
    result
}

fn normalize(
    mut pixels: image::DynamicImage,
    orientation: image::metadata::Orientation,
) -> Result<PreparedUserImage, ImageError> {
    use image::DynamicImage;
    let alpha;
    pixels = if pixels.color().has_alpha() {
        let rgba = pixels.into_rgba8();
        alpha = rgba.pixels().any(|p| p[3] != 255);
        let image = DynamicImage::ImageRgba8(rgba);
        if alpha {
            image
        } else {
            DynamicImage::ImageRgb8(image.into_rgb8())
        }
    } else {
        alpha = false;
        DynamicImage::ImageRgb8(pixels.into_rgb8())
    };
    if pixels.width().max(pixels.height()) > MAX_IMAGE_DIMENSION {
        pixels = resize(pixels, MAX_IMAGE_DIMENSION);
    }
    // Resize in source orientation first so rotations never duplicate a 16MP buffer.
    pixels.apply_orientation(orientation);
    let mut edge = pixels.width().max(pixels.height());
    loop {
        match encode_png(&pixels) {
            Ok(bytes) => {
                return Ok(PreparedUserImage::new(
                    bytes,
                    "image/png",
                    pixels.width(),
                    pixels.height(),
                ));
            }
            Err(ImageError::OutputTooLarge) => {}
            Err(error) => return Err(error),
        }
        if !alpha {
            for quality in [90, 80, 70] {
                match encode_jpeg(&pixels, quality) {
                    Ok(bytes) => {
                        return Ok(PreparedUserImage::new(
                            bytes,
                            "image/jpeg",
                            pixels.width(),
                            pixels.height(),
                        ));
                    }
                    Err(ImageError::OutputTooLarge) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        // Do not silently squeeze a detailed/transparent screenshot to a tiny icon.
        if edge <= 512 {
            return Err(ImageError::OutputTooLarge);
        }
        edge = (edge * 3 / 4).max(512);
        pixels = resize(pixels, edge);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn png(width: u32, height: u32, pixels: &[u8], metadata: bool) -> Vec<u8> {
        let mut raw = Vec::new();
        let mut encoder = png::Encoder::new(&mut raw, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        if metadata {
            encoder
                .add_text_chunk("Comment".into(), "private-image-canary".into())
                .unwrap();
        }
        encoder
            .write_header()
            .unwrap()
            .write_image_data(pixels)
            .unwrap();
        raw
    }
    #[test]
    fn clipboard_rgba_preserves_pixels_and_validates_source_before_encoding() {
        let rgba = vec![17, 44, 91, 255, 204, 120, 57, 128];
        let prepared = PreparedUserImage::prepare_rgba(2, 1, rgba.clone()).unwrap();
        assert_eq!(prepared.reference().mime, "image/png");
        assert_eq!(decode_prepared(&prepared).into_rgba8().into_raw(), rgba);
        assert_eq!(
            PreparedUserImage::from_prepared(prepared.bytes()).unwrap(),
            prepared
        );
        for (width, height) in [(0, 1), (8193, 1), (4096, 4096), (usize::MAX, 1)] {
            assert_eq!(
                PreparedUserImage::prepare_rgba(width, height, Vec::new()),
                Err(ImageError::Dimensions),
            );
        }
        for length in [7, 9] {
            assert_eq!(
                PreparedUserImage::prepare_rgba(2, 1, vec![0; length]),
                Err(ImageError::InvalidImage),
            );
        }
    }

    #[test]
    fn history_thumbnail_is_small_oriented_and_does_not_replace_the_blob() {
        let mut pixels = vec![0; 300 * 1200 * 4];
        for (i, pixel) in pixels.chunks_exact_mut(4).enumerate() {
            if i < 300 * 600 {
                pixel.copy_from_slice(&[10, 220, 0, 160]);
            } else {
                pixel.copy_from_slice(&[160, 10, 220, 255]);
            }
        }
        let full = PreparedUserImage::prepare(&png(300, 1200, &pixels, true)).unwrap();
        let thumb = full.thumbnail().unwrap();
        assert_eq!(
            (thumb.reference().width, thumb.reference().height),
            (40, 160)
        );
        assert!(thumb.reference().byte_len <= 64 * 1024);
        assert_ne!(thumb.reference().id, full.reference().id);
        assert_eq!(
            (full.reference().width, full.reference().height),
            (300, 1200)
        );
        assert_eq!(
            PreparedUserImage::from_prepared(thumb.bytes()).unwrap(),
            thumb
        );
        assert_eq!(full.thumbnail().unwrap(), thumb);
    }

    #[test]
    fn alpha_png_is_reencoded_without_metadata_and_reference_is_stable() {
        let source = png(2, 1, &[255, 0, 0, 0, 0, 180, 0, 180], true);
        let prepared = PreparedUserImage::prepare(&source).unwrap();
        assert_eq!(prepared.reference().mime, "image/png");
        assert!(prepared.reference().is_valid());
        assert!(
            !prepared
                .bytes()
                .windows(20)
                .any(|v| v == b"private-image-canary")
        );
        assert_eq!(
            prepared,
            PreparedUserImage::from_prepared(prepared.bytes()).unwrap()
        );
        assert!(!format!("{prepared:?}").contains("base64"));
        let mut reader = png::Decoder::new(prepared.bytes()).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(pixels, [255, 0, 0, 0, 0, 180, 0, 180]);
    }
    #[test]
    fn accepts_webp_bmp_and_the_first_gif_frame_as_normalized_images() {
        use image::{ExtendedColorType, Frame, ImageEncoder, Rgba, RgbaImage};
        let mut webp = Vec::new();
        let mut bmp = Vec::new();
        let mut gif = Vec::new();
        let rgba = [255, 0, 0, 255, 255, 0, 0, 255];
        image::codecs::webp::WebPEncoder::new_lossless(&mut webp)
            .write_image(&rgba, 2, 1, ExtendedColorType::Rgba8)
            .unwrap();
        image::codecs::bmp::BmpEncoder::new(&mut bmp)
            .write_image(&rgba, 2, 1, ExtendedColorType::Rgba8)
            .unwrap();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
            for color in [[255, 0, 0, 255], [0, 255, 0, 255]] {
                encoder
                    .encode_frame(Frame::new(RgbaImage::from_pixel(2, 1, Rgba(color))))
                    .unwrap();
            }
        }
        for source in [&webp, &bmp, &gif] {
            let prepared = PreparedUserImage::prepare(source).unwrap();
            assert_eq!(prepared.reference().mime, "image/png");
            assert!(prepared.reference().is_valid());
            let pixels = decode_prepared(&prepared).to_rgba8();
            assert_eq!(pixels.dimensions(), (2, 1));
            assert_eq!(pixels.get_pixel(0, 0).0, [255, 0, 0, 255]);
            assert!(PreparedUserImage::from_prepared(prepared.bytes()).is_ok());
            assert_eq!(
                PreparedUserImage::from_prepared(source),
                Err(ImageError::UnsupportedFormat)
            );
        }

        // Reject a tiny file declaring a huge logical GIF screen before allocation.
        gif[6..8].copy_from_slice(&8193u16.to_le_bytes());
        assert_eq!(
            PreparedUserImage::prepare(&gif),
            Err(ImageError::Dimensions)
        );
    }

    #[test]
    fn source_limits_and_unsupported_format_are_explicit() {
        assert_eq!(
            PreparedUserImage::prepare(&vec![0; MAX_SOURCE_BYTES + 1]),
            Err(ImageError::InputTooLarge)
        );
        assert_eq!(
            PreparedUserImage::prepare(b"<svg/>"),
            Err(ImageError::UnsupportedFormat)
        );
    }
    fn exif(orientation: u8) -> Vec<u8> {
        // Little-endian TIFF, one Orientation SHORT entry. Synthetic, no camera data.
        vec![
            b'I',
            b'I',
            42,
            0,
            8,
            0,
            0,
            0,
            1,
            0,
            0x12,
            1,
            3,
            0,
            1,
            0,
            0,
            0,
            orientation,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ]
    }
    fn jpeg(image: &image::DynamicImage, orientation: Option<u8>) -> Vec<u8> {
        let mut raw = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut raw, 95)
            .encode_image(image)
            .unwrap();
        if let Some(orientation) = orientation {
            let mut segment = vec![0xff, 0xe1];
            let data = [b"Exif\0\0".as_slice(), &exif(orientation)].concat();
            segment.extend_from_slice(&((data.len() + 2) as u16).to_be_bytes());
            segment.extend_from_slice(&data);
            raw.splice(2..2, segment);
        }
        raw
    }
    fn decode_prepared(prepared: &PreparedUserImage) -> image::DynamicImage {
        decode(prepared.bytes(), true).unwrap().1
    }
    #[test]
    fn four_k_ui_lines_keep_ratio_and_png_under_wire_budget() {
        let (w, h) = (3840, 2160);
        let mut pixels = vec![245; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let at = (y * w + x) * 4;
                let ink = (y % 32 < 4 && x % 140 < 112) || (x % 140 < 4 && y % 32 < 24);
                let value = if ink { 20 } else { 245 };
                pixels[at..at + 3].fill(value);
                pixels[at + 3] = 255;
            }
        }
        let raw = png(w as u32, h as u32, &pixels, true);
        let prepared = PreparedUserImage::prepare(&raw).unwrap();
        assert_eq!(
            (prepared.reference.width, prepared.reference.height),
            (2048, 1152)
        );
        assert_eq!(prepared.reference.mime, "image/png");
        assert!(prepared.bytes().len() <= MAX_IMAGE_BYTES);
        let image = decode_prepared(&prepared).into_rgb8();
        // Pixel contrast check, not an OCR or real-provider readability claim.
        assert!(image.pixels().any(|p| p[0] < 60));
        assert!(image.pixels().any(|p| p[0] > 220));
    }
    #[test]
    fn jpeg_orientation_is_applied_once_and_exif_removed() {
        let mut source = image::RgbImage::new(40, 20);
        for (x, _, p) in source.enumerate_pixels_mut() {
            *p = image::Rgb(if x < 20 { [255, 0, 0] } else { [0, 0, 255] });
        }
        let raw = jpeg(&image::DynamicImage::ImageRgb8(source), Some(6));
        let prepared = PreparedUserImage::prepare(&raw).unwrap();
        assert_eq!(
            (prepared.reference.width, prepared.reference.height),
            (20, 40)
        );
        assert!(!prepared.bytes().windows(4).any(|v| v == b"Exif"));
        let pixels = decode_prepared(&prepared).into_rgb8();
        assert!(pixels.get_pixel(10, 5)[0] > 230);
        assert!(pixels.get_pixel(10, 35)[2] > 230);
        let restored = PreparedUserImage::from_prepared(prepared.bytes()).unwrap();
        assert_eq!(prepared, restored);
    }
    #[test]
    fn png_orientation_is_applied_and_does_not_leave_metadata() {
        let pixels = vec![30; 32 * 16 * 4];
        let mut raw = Vec::new();
        let mut encoder = png::Encoder::new(&mut raw, 32, 16);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_chunk(png::chunk::eXIf, &exif(8)).unwrap();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        let prepared = PreparedUserImage::prepare(&raw).unwrap();
        assert_eq!(
            (prepared.reference.width, prepared.reference.height),
            (16, 32)
        );
        assert!(!prepared.bytes().windows(4).any(|v| v == b"eXIf"));
    }
    #[test]
    fn opaque_noise_can_use_jpeg_but_remains_bounded_and_revalidates_exactly() {
        let mut rng = 17_u32;
        let pixels = image::RgbImage::from_fn(1024, 768, |_, _| {
            let mut value = [0; 3];
            for byte in &mut value {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                *byte = rng as u8;
            }
            image::Rgb(value)
        });
        let raw = jpeg(&image::DynamicImage::ImageRgb8(pixels), None);
        let prepared = PreparedUserImage::prepare(&raw).unwrap();
        assert_eq!(prepared.reference.mime, "image/jpeg");
        assert!(prepared.reference.width <= 1024 && prepared.reference.height <= 768);
        assert!(prepared.bytes().len() <= MAX_IMAGE_BYTES);
        assert_eq!(
            prepared,
            PreparedUserImage::from_prepared(prepared.bytes()).unwrap()
        );
    }
    #[test]
    fn alpha_that_cannot_fit_is_not_flattened_or_squeezed_to_an_icon() {
        let mut rng = 73_u32;
        let mut pixels = vec![0; 512 * 512 * 4];
        for byte in &mut pixels {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            *byte = rng as u8;
        }
        let raw = png(512, 512, &pixels, false);
        assert_eq!(
            PreparedUserImage::prepare(&raw),
            Err(ImageError::OutputTooLarge)
        );
    }
    #[test]
    fn animated_png_and_incomplete_containers_are_rejected() {
        let raw = png(2, 1, &[255; 8], false);
        for cut in [8, 20, raw.len() - 1, raw.len() - 12] {
            assert_eq!(
                PreparedUserImage::prepare(&raw[..cut]),
                Err(ImageError::InvalidImage)
            );
        }
        let mut animated = raw.clone();
        // A bounded container marker is enough for the pre-decode animation rejection.
        animated.splice(
            33..33,
            [
                0, 0, 0, 8, b'a', b'c', b'T', b'L', 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
        );
        assert_eq!(
            PreparedUserImage::prepare(&animated),
            Err(ImageError::Animated)
        );
        let raw = jpeg(&image::DynamicImage::new_rgb8(8, 8), None);
        assert_eq!(
            PreparedUserImage::prepare(&raw[..raw.len() - 2]),
            Err(ImageError::InvalidImage)
        );
        let mut extra = raw;
        extra.extend_from_slice(b"extra");
        assert_eq!(
            PreparedUserImage::prepare(&extra),
            Err(ImageError::InvalidImage)
        );
    }
    #[test]
    fn dimensions_are_rejected_from_headers_before_pixel_allocation() {
        assert_eq!(check_dimensions(8000, 2000, false), Ok(()));
        assert_eq!(
            check_dimensions(8000, 2001, false),
            Err(ImageError::Dimensions)
        );
        let mut raw = png(1, 1, &[255; 4], false);
        raw[16..20].copy_from_slice(&8193_u32.to_be_bytes());
        assert_eq!(
            PreparedUserImage::prepare(&raw),
            Err(ImageError::Dimensions)
        );
        let mut raw = jpeg(&image::DynamicImage::new_rgb8(8, 8), None);
        let frame = raw.windows(2).position(|v| v == [0xff, 0xc0]).unwrap();
        raw[frame + 7..frame + 9].copy_from_slice(&8193_u16.to_be_bytes());
        assert_eq!(
            PreparedUserImage::prepare(&raw),
            Err(ImageError::Dimensions)
        );
    }
    #[test]
    fn prepared_boundary_rejects_metadata_and_bad_reference_shape() {
        let raw = png(1, 1, &[255; 4], true);
        assert_eq!(
            PreparedUserImage::from_prepared(&raw),
            Err(ImageError::NotNormalized)
        );
        let raw = jpeg(&image::DynamicImage::new_rgb8(8, 8), Some(1));
        assert_eq!(
            PreparedUserImage::from_prepared(&raw),
            Err(ImageError::NotNormalized)
        );
        let mut reference = PreparedUserImage::prepare(&raw)
            .unwrap()
            .reference()
            .clone();
        reference.id = "../private".into();
        assert!(!reference.is_valid());
        reference.id = "a".repeat(64);
        reference.mime = "image/svg+xml".into();
        assert!(!reference.is_valid());
        assert_eq!(
            MAX_INPUT_IMAGE_BYTES,
            MAX_IMAGES_PER_INPUT * MAX_IMAGE_BYTES
        );
    }
    #[test]
    fn downsampling_transparency_does_not_bleed_invisible_rgb() {
        let mut pixels = vec![0; 4096 * 2 * 4];
        for (i, pixel) in pixels.chunks_exact_mut(4).enumerate() {
            pixel.copy_from_slice(if i % 2 == 0 {
                &[255, 0, 0, 0]
            } else {
                &[0, 255, 0, 255]
            });
        }
        let prepared = PreparedUserImage::prepare(&png(4096, 2, &pixels, false)).unwrap();
        let result = decode_prepared(&prepared).into_rgba8();
        let pixel = result.get_pixel(1024, 0);
        assert!(pixel[0] < 2 && pixel[1] > 250, "{pixel:?}");
        assert!((120..=135).contains(&pixel[3]));
    }
}
