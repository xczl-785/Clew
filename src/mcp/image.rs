//! An MCP image is untrusted until the exact PNG is bounded, decoded, and
//! re-encoded from pixels. The verified type is not serializable or displayable.
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Decompress, FlushDecompress, Status};
use std::{
    fmt,
    io::{self, Write},
    sync::Arc,
};

pub(crate) const MAX_INPUT_PNG_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_OUTPUT_PNG_BYTES: usize = 4 * 1024 * 1024;
const MAX_BASE64_BYTES: usize = MAX_INPUT_PNG_BYTES.div_ceil(3) * 4;
const MAX_DIMENSION: u32 = 16_384;
const MODEL_DIMENSION: u32 = 2048;
const MAX_PIXELS: usize = 32 * 1024 * 1024;
const MAX_PIXEL_BYTES: usize = MAX_PIXELS * 8; // RGBA, 16-bit per channel
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImageError {
    UnsupportedMime,
    InputTooLarge,
    InvalidBase64,
    InvalidPng,
    Animated,
    Dimensions,
    OutputTooLarge,
    EncodeFailed,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct VerifiedMcpImage {
    width: u32,
    height: u32,
    png: Arc<[u8]>,
}

impl fmt::Debug for VerifiedMcpImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifiedMcpImage")
            .field("width", &self.width())
            .field("height", &self.height())
            .field("png_len", &self.png_len())
            .finish()
    }
}

impl VerifiedMcpImage {
    pub(crate) fn from_mcp(mime_type: &str, data: &str) -> Result<Self, ImageError> {
        if !matches!(
            mime_type,
            "image/png" | "image/jpeg" | "image/webp" | "image/gif"
        ) {
            return Err(ImageError::UnsupportedMime);
        }
        if data.len() > MAX_BASE64_BYTES {
            return Err(ImageError::InputTooLarge);
        }
        // STANDARD rejects noncanonical padding, trailing bits, and whitespace.
        let raw = STANDARD
            .decode(data)
            .map_err(|_| ImageError::InvalidBase64)?;
        if raw.len() > MAX_INPUT_PNG_BYTES {
            return Err(ImageError::InputTooLarge);
        }

        if mime_type != "image/png" {
            return Self::decode_other(mime_type, &raw);
        }
        let (geometry, idat) = read_envelope(&raw)?;
        // png's decoder deliberately ignores bytes after the end of zlib and
        // treats the IHDR inflate size as a hint. Bound and verify it first,
        // without allocating the uncompressed payload or trusting the CRC as
        // evidence of pixel validity.
        check_zlib(&idat, geometry.filtered_bytes())?;
        drop(idat);

        let mut options = png::DecodeOptions::default();
        options.set_ignore_adler32(false);
        options.set_skip_ancillary_crc_failures(false);
        options.set_ignore_text_chunk(true);
        options.set_ignore_iccp_chunk(true);
        let mut decoder = png::Decoder::new_with_options(raw.as_slice(), options);
        decoder.set_limits(png::Limits {
            bytes: MAX_PIXEL_BYTES,
        });
        // Undo palette and sub-byte packing / explicit tRNS while preserving
        // 16-bit samples and alpha where present. Do not apply color metadata.
        decoder.set_transformations(png::Transformations::EXPAND);
        let mut reader = decoder.read_info().map_err(|_| ImageError::InvalidPng)?;
        let size = reader.output_buffer_size();
        if size == 0 || size > MAX_PIXEL_BYTES {
            return Err(ImageError::Dimensions);
        }
        let mut pixels = vec![0; size];
        let frame = reader
            .next_frame(&mut pixels)
            .map_err(|_| ImageError::InvalidPng)?;
        reader.finish().map_err(|_| ImageError::InvalidPng)?;
        if (frame.width, frame.height) != (geometry.width, geometry.height)
            || frame.buffer_size() != size
        {
            return Err(ImageError::InvalidPng);
        }

        if frame.width > MODEL_DIMENSION || frame.height > MODEL_DIMENSION {
            return Self::normalized(png_rgba(&pixels, &frame)?);
        }
        let png = match encode(&pixels, &frame) {
            Ok(png) => png,
            Err(ImageError::OutputTooLarge) => return Self::normalized(png_rgba(&pixels, &frame)?),
            Err(error) => return Err(error),
        };
        Ok(Self {
            width: frame.width,
            height: frame.height,
            png: png.into(),
        })
    }

    fn decode_other(mime: &str, raw: &[u8]) -> Result<Self, ImageError> {
        use image::ImageDecoder;
        let format = match mime {
            "image/jpeg" => image::ImageFormat::Jpeg,
            "image/webp" => image::ImageFormat::WebP,
            "image/gif" => image::ImageFormat::Gif,
            _ => return Err(ImageError::UnsupportedMime),
        };
        let mut reader = image::ImageReader::with_format(std::io::Cursor::new(raw), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_DIMENSION);
        limits.max_image_height = Some(MAX_DIMENSION);
        limits.max_alloc = Some(MAX_PIXEL_BYTES as u64);
        reader.limits(limits);
        let decoder = reader.into_decoder().map_err(|_| ImageError::InvalidPng)?;
        let (width, height) = decoder.dimensions();
        if width == 0
            || height == 0
            || u64::from(width) * u64::from(height) > MAX_PIXELS as u64
            || decoder.total_bytes() > MAX_PIXEL_BYTES as u64
        {
            return Err(ImageError::Dimensions);
        }
        // Only the first frame is decoded for animated GIF/WebP; no frame loop.
        let image =
            image::DynamicImage::from_decoder(decoder).map_err(|_| ImageError::InvalidPng)?;
        Self::normalized(image.to_rgba8())
    }

    fn normalized(mut pixels: image::RgbaImage) -> Result<Self, ImageError> {
        let mut bound = MODEL_DIMENSION;
        loop {
            let (width, height) = pixels.dimensions();
            if width > bound || height > bound {
                let ratio = f64::from(bound) / f64::from(width.max(height));
                pixels = image::imageops::resize(
                    &pixels,
                    (f64::from(width) * ratio).round().max(1.0) as u32,
                    (f64::from(height) * ratio).round().max(1.0) as u32,
                    image::imageops::FilterType::Triangle,
                );
            }
            let (width, height) = pixels.dimensions();
            let frame = png::OutputInfo {
                width,
                height,
                color_type: png::ColorType::Rgba,
                bit_depth: png::BitDepth::Eight,
                line_size: width as usize * 4,
            };
            match encode(pixels.as_raw(), &frame) {
                Ok(png) => {
                    return Ok(Self {
                        width,
                        height,
                        png: png.into(),
                    });
                }
                Err(ImageError::OutputTooLarge) if bound > 256 => bound /= 2,
                Err(error) => return Err(error),
            }
        }
    }

    pub(crate) fn width(&self) -> u32 {
        self.width
    }

    pub(crate) fn height(&self) -> u32 {
        self.height
    }

    pub(crate) fn png_len(&self) -> usize {
        self.png.len()
    }

    /// For native image-bearing tool response codecs only, never history or logs.
    pub(crate) fn png_base64(&self) -> String {
        STANDARD.encode(&self.png)
    }

    /// Construct immediately at the native Responses wire serializer. This
    /// value is not suitable for history, a renderer, diagnostics, or logs.
    pub(crate) fn data_url(&self) -> String {
        let prefix = "data:image/png;base64,";
        let mut url = String::with_capacity(prefix.len() + self.png_len().div_ceil(3) * 4);
        url.push_str(prefix);
        STANDARD.encode_string(&self.png, &mut url);
        url
    }
}

fn png_rgba(pixels: &[u8], frame: &png::OutputInfo) -> Result<image::RgbaImage, ImageError> {
    let samples: Vec<u8>;
    let pixels = if frame.bit_depth == png::BitDepth::Sixteen {
        samples = pixels.chunks_exact(2).map(|p| p[0]).collect();
        samples.as_slice()
    } else {
        pixels
    };
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        _ => return Err(ImageError::InvalidPng),
    };
    let rgba: Vec<u8> = pixels
        .chunks_exact(channels)
        .flat_map(|p| match channels {
            1 => [p[0], p[0], p[0], 255],
            2 => [p[0], p[0], p[0], p[1]],
            3 => [p[0], p[1], p[2], 255],
            _ => [p[0], p[1], p[2], p[3]],
        })
        .collect();
    image::RgbaImage::from_raw(frame.width, frame.height, rgba).ok_or(ImageError::InvalidPng)
}

struct ImageGeometry {
    width: u32,
    height: u32,
    bits_per_pixel: usize,
    interlaced: bool,
}

impl ImageGeometry {
    fn read(header: &[u8]) -> Result<Self, ImageError> {
        let h: &[u8; 13] = header.try_into().map_err(|_| ImageError::InvalidPng)?;
        let width = u32::from_be_bytes(h[..4].try_into().expect("four bytes"));
        let height = u32::from_be_bytes(h[4..8].try_into().expect("four bytes"));
        if !(1..=MAX_DIMENSION).contains(&width)
            || !(1..=MAX_DIMENSION).contains(&height)
            || (width as usize) * (height as usize) > MAX_PIXELS
        {
            return Err(ImageError::Dimensions);
        }
        let depth = h[8];
        let channels = match (h[9], depth) {
            (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) => 1,
            (2, 8 | 16) => 3,
            (4, 8 | 16) => 2,
            (6, 8 | 16) => 4,
            _ => return Err(ImageError::InvalidPng),
        };
        if h[10] != 0 || h[11] != 0 || h[12] > 1 {
            return Err(ImageError::InvalidPng);
        }
        Ok(Self {
            width,
            height,
            bits_per_pixel: usize::from(depth) * channels,
            interlaced: h[12] == 1,
        })
    }

    fn filtered_bytes(&self) -> usize {
        let pass = |width: usize, height: usize| {
            if width == 0 {
                0
            } else {
                height * (1 + (width * self.bits_per_pixel).div_ceil(8))
            }
        };
        let (w, h) = (self.width as usize, self.height as usize);
        if !self.interlaced {
            return pass(w, h);
        }
        // Adam7 pass offsets and strides. Every nonempty row has one filter byte.
        [
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ]
        .into_iter()
        .map(|(x, y, dx, dy)| {
            pass(
                w.saturating_sub(x).div_ceil(dx),
                h.saturating_sub(y).div_ceil(dy),
            )
        })
        .sum()
    }
}

/// Check the whole PNG container including end-of-file. CRCs and filter bytes
/// are still checked separately by the pixel decoder.
fn read_envelope(raw: &[u8]) -> Result<(ImageGeometry, Vec<u8>), ImageError> {
    let mut tail = raw
        .strip_prefix(PNG_SIGNATURE)
        .ok_or(ImageError::InvalidPng)?;
    let mut geometry = None;
    let mut idat = Vec::with_capacity(raw.len());
    let (mut had_idat, mut ended_idat, mut had_palette) = (false, false, false);
    while tail.len() >= 12 {
        let len = u32::from_be_bytes(tail[..4].try_into().expect("four bytes")) as usize;
        let kind: &[u8; 4] = tail[4..8].try_into().expect("four bytes");
        // Compare before offset math, including on 32-bit targets.
        if len > tail.len() - 12
            || !kind.iter().all(u8::is_ascii_alphabetic)
            || !kind[2].is_ascii_uppercase()
            || (geometry.is_none() && kind != b"IHDR")
        {
            return Err(ImageError::InvalidPng);
        }
        let data = &tail[8..8 + len];
        tail = &tail[12 + len..];

        if had_idat && kind != b"IDAT" {
            ended_idat = true;
        }
        match kind {
            b"IHDR" if geometry.is_none() => geometry = Some(ImageGeometry::read(data)?),
            b"IDAT" if !ended_idat => {
                had_idat = true;
                idat.extend_from_slice(data);
            }
            b"PLTE" if !had_idat && !had_palette => had_palette = true,
            b"IEND" if data.is_empty() && tail.is_empty() && !idat.is_empty() => {
                return geometry
                    .map(|geometry| (geometry, idat))
                    .ok_or(ImageError::InvalidPng);
            }
            b"acTL" | b"fcTL" | b"fdAT" => return Err(ImageError::Animated),
            _ if kind[0].is_ascii_lowercase() => {}
            _ => return Err(ImageError::InvalidPng),
        }
    }
    Err(ImageError::InvalidPng)
}

/// Require a single complete RFC 1950 stream, correct Adler-32, without
/// either appended compressed data or more decoded bytes than the IHDR allows.
fn check_zlib(idat: &[u8], expected: usize) -> Result<(), ImageError> {
    let mut decoder = Decompress::new(true);
    let mut scratch = [0_u8; 8 * 1024];
    let expected = expected as u64;
    loop {
        let (before_in, before_out) = (decoder.total_in(), decoder.total_out());
        // Admit exactly one excess byte so a stream that lies about its size
        // fails promptly, rather than inflating the remainder into a Vec.
        let room = scratch.len().min((expected - before_out + 1) as usize);
        let status = decoder
            .decompress(
                &idat[before_in as usize..],
                &mut scratch[..room],
                FlushDecompress::None,
            )
            .map_err(|_| ImageError::InvalidPng)?;
        let (after_in, after_out) = (decoder.total_in(), decoder.total_out());
        if after_out > expected {
            return Err(ImageError::InvalidPng);
        }
        if status == Status::StreamEnd {
            return if after_in == idat.len() as u64 && after_out == expected {
                Ok(())
            } else {
                Err(ImageError::InvalidPng)
            };
        }
        if (after_in, after_out) == (before_in, before_out) {
            return Err(ImageError::InvalidPng);
        }
    }
}

struct BoundedPng {
    bytes: Vec<u8>,
    overflow: bool,
}

impl Write for BoundedPng {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.overflow || data.len() > MAX_OUTPUT_PNG_BYTES - self.bytes.len() {
            self.overflow = true;
            return Err(io::Error::other("MCP PNG output limit"));
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encode(pixels: &[u8], frame: &png::OutputInfo) -> Result<Vec<u8>, ImageError> {
    let mut output = BoundedPng {
        bytes: Vec::with_capacity(MAX_OUTPUT_PNG_BYTES),
        overflow: false,
    };
    let result = (|| -> Result<(), png::EncodingError> {
        let mut encoder = png::Encoder::new(&mut output, frame.width, frame.height);
        encoder.set_color(frame.color_type);
        encoder.set_depth(frame.bit_depth);
        encoder.set_adaptive_filter(png::AdaptiveFilterType::Adaptive);
        // No source metadata is copied to this newly constructed encoder.
        let mut png = encoder.write_header()?;
        let mut rows = png.stream_writer_with_size(8 * 1024)?;
        // The stream validates exact row bytes; 0.17 does not count the
        // lone borrowed streaming frame for its optional frame counter.
        rows.write_all(pixels)?;
        rows.finish()?;
        png.finish()
    })();
    if output.overflow {
        return Err(ImageError::OutputTooLarge);
    }
    result.map_err(|_| ImageError::EncodeFailed)?;
    Ok(output.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::ZlibEncoder};

    fn verify(raw: &[u8]) -> Result<VerifiedMcpImage, ImageError> {
        VerifiedMcpImage::from_mcp("image/png", &STANDARD.encode(raw))
    }

    fn rgba(width: u32, height: u32, pixels: &[u8], metadata: bool) -> Vec<u8> {
        let mut output = Vec::new();
        let mut encoder = png::Encoder::new(&mut output, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        if metadata {
            encoder
                .add_text_chunk("note".into(), "synthetic text canary".into())
                .unwrap();
            encoder
                .add_ztxt_chunk("detail".into(), "synthetic compressed canary".into())
                .unwrap();
        }
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(pixels).unwrap();
        writer.finish().unwrap();
        output
    }

    // Build bounded local fixtures; no external sample or process.
    fn chunk(kind: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
        let mut out = (bytes.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(bytes);
        let mut crc = !0_u32;
        for &byte in &out[4..] {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 * (crc & 1));
            }
        }
        out.extend_from_slice(&(!crc).to_be_bytes());
        out
    }

    fn deflate(input: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(input).unwrap();
        encoder.finish().unwrap()
    }

    fn custom_png(header: &[u8], idat: &[u8]) -> Vec<u8> {
        [
            PNG_SIGNATURE,
            &chunk(b"IHDR", header),
            &chunk(b"IDAT", idat),
            &chunk(b"IEND", &[]),
        ]
        .concat()
    }

    fn chunk_kinds(input: &[u8]) -> Vec<[u8; 4]> {
        let mut remaining = &input[8..];
        let mut kinds = Vec::new();
        while !remaining.is_empty() {
            let length = u32::from_be_bytes(remaining[..4].try_into().unwrap()) as usize;
            kinds.push(remaining[4..8].try_into().unwrap());
            remaining = &remaining[12 + length..];
        }
        kinds
    }

    fn actual_pixels(image: &VerifiedMcpImage) -> (png::OutputInfo, Vec<u8>) {
        let mut reader = png::Decoder::new(image.png.as_ref()).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut pixels).unwrap();
        reader.finish().unwrap();
        (info, pixels)
    }

    #[test]
    fn exact_mime_and_canonical_base64_only() {
        let valid = STANDARD.encode(rgba(1, 1, &[1, 2, 3, 4], false));
        for wrong in [
            "image/jpg",
            "IMAGE/PNG",
            "image/png ",
            "image/png;charset=a",
            "",
        ] {
            assert_eq!(
                VerifiedMcpImage::from_mcp(wrong, &valid),
                Err(ImageError::UnsupportedMime)
            );
        }
        for wrong in ["_w==", "AB==", "Zg", "Zg===", "Zg==\n"] {
            assert_eq!(
                VerifiedMcpImage::from_mcp("image/png", wrong),
                Err(ImageError::InvalidBase64)
            );
        }
        assert_eq!(verify(b"\xff\xd8\xff"), Err(ImageError::InvalidPng));
        assert_eq!(
            verify(&vec![0; MAX_INPUT_PNG_BYTES + 1]),
            Err(ImageError::InputTooLarge)
        );
    }

    #[test]
    fn decode_actual_pixels_strip_metadata_and_share_only_the_verified_bytes() {
        let pixels = [12, 56, 78, 255, 190, 28, 66, 47, 250, 0, 160, 207];
        let mut input = rgba(3, 1, &pixels, true);
        // Ignored ICC content is not inflated or retained during decoding.
        input.splice(
            33..33,
            chunk(b"iCCP", b"profile\x00\x00synthetic ignored ICC"),
        );
        let kinds = chunk_kinds(&input);
        for metadata in [*b"tEXt", *b"zTXt", *b"iCCP"] {
            assert!(kinds.contains(&metadata));
        }
        let image = verify(&input).unwrap();
        let without_metadata = verify(&rgba(3, 1, &pixels, false)).unwrap();
        assert_eq!(image, without_metadata);
        assert_eq!((image.width(), image.height()), (3, 1));
        let (out_frame, out_pixels) = actual_pixels(&image);
        assert_eq!(out_frame.color_type, png::ColorType::Rgba);
        assert_eq!(out_pixels, pixels);
        assert!(
            chunk_kinds(&image.png)
                .iter()
                .all(|kind| matches!(kind, b"IHDR" | b"IDAT" | b"IEND"))
        );
        assert!(Arc::ptr_eq(&image.png, &image.clone().png));
        let rendered = image.data_url();
        let payload = rendered.strip_prefix("data:image/png;base64,").unwrap();
        assert_eq!(STANDARD.decode(payload).unwrap(), image.png.as_ref());
        let debug = format!("{image:?}");
        assert!(!debug.contains(payload));
        assert!(!debug.contains("canary"));
        assert_eq!(verify(&image.png).unwrap(), image);
    }

    #[test]
    fn dimensions_check_precedes_inflate_and_supports_the_bound() {
        let valid = rgba(1, 1, &[1, 2, 3, 4], false);
        for width in [0_u32, MAX_DIMENSION + 1, u32::MAX] {
            let mut header = valid[16..29].to_vec();
            header[..4].copy_from_slice(&width.to_be_bytes());
            assert_eq!(
                verify(&custom_png(&header, &[1, 2, 3])),
                Err(ImageError::Dimensions)
            );
        }
        let reference = vec![0; 4096 * 2048 * 4];
        let input = rgba(4096, 2048, &reference, false);
        assert!(input.len() < MAX_INPUT_PNG_BYTES);
        let decoded = verify(&input).unwrap();
        assert!(decoded.png_len() <= MAX_OUTPUT_PNG_BYTES);
        assert_eq!((decoded.width(), decoded.height()), (2048, 1024));
        assert!(actual_pixels(&decoded).1.iter().all(|b| *b == 0));
    }

    #[test]
    fn refuses_animation_truncated_crc_and_outer_trailer() {
        let mut valid = rgba(1, 1, &[1, 2, 3, 4], false);
        let mut animated = valid.clone();
        animated.splice(33..33, chunk(b"acTL", &[0, 0, 0, 1, 0, 0, 0, 0]));
        assert_eq!(verify(&animated), Err(ImageError::Animated));
        let mut corrupt_ancillary = valid.clone();
        let mut metadata = chunk(b"tEXt", b"key\x00canary");
        *metadata.last_mut().unwrap() ^= 1;
        corrupt_ancillary.splice(33..33, metadata);
        assert_eq!(verify(&corrupt_ancillary), Err(ImageError::InvalidPng));
        assert_eq!(
            verify(&valid[..valid.len() - 1]),
            Err(ImageError::InvalidPng)
        );
        valid.push(0);
        assert_eq!(verify(&valid), Err(ImageError::InvalidPng));
    }

    #[test]
    fn one_exact_zlib_stream_no_inflate_overrun_or_inner_trailer() {
        let input = rgba(1, 1, &[1, 2, 3, 4], false);
        let header = &input[16..29];
        let compressed = deflate(&[0, 1, 2, 3, 4]);
        assert!(verify(&custom_png(header, &compressed)).is_ok());
        let mut extra = compressed.clone();
        extra.extend_from_slice(b"ignored trailer");
        let mut checksum = compressed.clone();
        *checksum.last_mut().unwrap() ^= 1;
        for invalid in [
            extra,
            checksum,
            compressed[..compressed.len() - 1].to_vec(),
            [compressed, deflate(&[0, 1, 2, 3, 4])].concat(),
            deflate(&vec![0; 1_048_576]),
            deflate(&[0, 1]),
        ] {
            assert_eq!(
                verify(&custom_png(header, &invalid)),
                Err(ImageError::InvalidPng)
            );
        }
    }

    #[test]
    fn accepts_adam7_and_keeps_16_bit_samples() {
        let ordinary = rgba(2, 2, &[0; 16], false);
        let mut header = ordinary[16..29].to_vec();
        header[9] = 0; // grayscale
        header[12] = 1; // Adam7
        let image = verify(&custom_png(&header, &deflate(&[0, 10, 0, 20, 0, 30, 40]))).unwrap();
        assert_eq!(actual_pixels(&image).1, [10, 20, 30, 40]);
        assert!(
            !png::Decoder::new(image.png.as_ref())
                .read_info()
                .unwrap()
                .info()
                .interlaced
        );

        let ordinary = rgba(1, 1, &[0; 4], false);
        let mut header = ordinary[16..29].to_vec();
        header[8] = 16;
        let pixels = [1, 2, 3, 4, 5, 6, 7, 8];
        let raw = [[0].as_slice(), pixels.as_slice()].concat();
        let image = verify(&custom_png(&header, &deflate(&raw))).unwrap();
        let (info, output) = actual_pixels(&image);
        assert_eq!(info.bit_depth, png::BitDepth::Sixteen);
        assert_eq!(output, pixels);
    }

    #[test]
    fn expansion_to_canonical_pixel_encoding_fits_the_relaxed_output_cap() {
        let mut rng = 0x19f0_97f3_u32;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            (rng >> 16) as u8
        };
        let mut input = Vec::new();
        let mut encoder = png::Encoder::new(&mut input, 280, 280);
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_palette((0..=767).map(|_| next()).collect::<Vec<_>>());
        encoder.set_trns((0..=255).map(|_| next()).collect::<Vec<_>>());
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&(0..280 * 280).map(|_| next()).collect::<Vec<_>>())
            .unwrap();
        writer.finish().unwrap();

        assert!(input.len() <= MAX_INPUT_PNG_BYTES);
        assert!(verify(&input).unwrap().png_len() <= MAX_OUTPUT_PNG_BYTES);
    }
}

#[cfg(test)]
mod block4_tests {
    use super::*;

    #[test]
    fn jpeg_webp_and_gif_decode_first_frame_to_metadata_free_png() {
        let image = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            16,
            8,
            image::Rgb([64, 128, 192]),
        ));
        for (mime, format) in [
            ("image/jpeg", image::ImageFormat::Jpeg),
            ("image/webp", image::ImageFormat::WebP),
            ("image/gif", image::ImageFormat::Gif),
        ] {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image.write_to(&mut bytes, format).unwrap();
            let verified =
                VerifiedMcpImage::from_mcp(mime, &STANDARD.encode(bytes.into_inner())).unwrap();
            assert_eq!((verified.width(), verified.height()), (16, 8));
            assert!(verified.png.starts_with(PNG_SIGNATURE));
        }
    }

    #[test]
    fn image_over_legacy_88k_limit_is_accepted_but_input_cap_stays_bounded() {
        let mut seed = 1u32;
        let pixels: Vec<u8> = (0..320 * 320 * 4)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed as u8
            })
            .collect();
        let frame = png::OutputInfo {
            width: 320,
            height: 320,
            color_type: png::ColorType::Rgba,
            bit_depth: png::BitDepth::Eight,
            line_size: 1280,
        };
        let raw = encode(&pixels, &frame).unwrap();
        assert!(raw.len() > 88 * 1024);
        assert!(VerifiedMcpImage::from_mcp("image/png", &STANDARD.encode(raw)).is_ok());
        assert_eq!(
            VerifiedMcpImage::from_mcp("image/png", &"A".repeat(MAX_BASE64_BYTES + 1)),
            Err(ImageError::InputTooLarge)
        );
    }
}
