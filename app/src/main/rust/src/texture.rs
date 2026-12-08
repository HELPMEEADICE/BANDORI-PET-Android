//! Decode common Live2D atlases directly into reusable upload strips.
use std::io::{BufRead, Seek};

use image::{ImageFormat, ImageReader, Limits};
use neocari::assets::DecodedTexture;

trait PngInput: BufRead + Seek {}
impl<T: BufRead + Seek> PngInput for T {}

enum Pixels {
    Png {
        input: Box<dyn PngInput>,
        path: String,
    },
    Decoded(DecodedTexture),
}

pub struct UploadTexture {
    width: u32,
    height: u32,
    pixels: Pixels,
}

impl From<DecodedTexture> for UploadTexture {
    fn from(texture: DecodedTexture) -> Self {
        Self {
            width: texture.width(),
            height: texture.height(),
            pixels: Pixels::Decoded(texture),
        }
    }
}

fn decoder<R: BufRead + Seek>(input: R) -> png::Decoder<R> {
    let budget = Limits::default().max_alloc.unwrap_or(u64::MAX);
    let mut decoder = png::Decoder::new_with_limits(
        input,
        png::Limits {
            bytes: usize::try_from(budget).unwrap_or(usize::MAX),
        },
    );
    // Match the image crate's PNG settings.
    decoder.set_ignore_text_chunk(false);
    decoder.set_transformations(png::Transformations::EXPAND);
    decoder
}

fn decode_full(input: impl BufRead + Seek) -> Result<DecodedTexture, image::ImageError> {
    let image = ImageReader::with_format(input, ImageFormat::Png)
        .decode()?
        .into_rgba8();
    Ok(DecodedTexture::new(
        image.width(),
        image.height(),
        image.into_raw(),
    ))
}

impl UploadTexture {
    pub fn png(path: String, mut input: impl BufRead + Seek + 'static) -> Result<Self, String> {
        let failure = |error: &dyn std::fmt::Display| format!("解码 {path} 失败: {error}");
        // Probe only the IHDR. Ancillary chunks and compressed pixels are read
        // by the chosen decoder once in the normal, non-animated case.
        let mut probe = decoder(&mut input);
        let info = probe.read_header_info().map_err(|error| failure(&error))?;
        let (width, height) = (info.width, info.height);
        let streamable = !info.interlaced && info.bit_depth != png::BitDepth::Sixteen;
        drop(probe);
        input.rewind().map_err(|error| failure(&error))?;
        if !streamable {
            return decode_full(input)
                .map(Self::from)
                .map_err(|error| failure(&error));
        }
        Ok(Self {
            width,
            height,
            pixels: Pixels::Png {
                input: Box::new(input),
                path,
            },
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn write_strips(
        self,
        mut upload: impl FnMut(u32, u32, &[u8]) -> Result<(), String>,
    ) -> Result<(), String> {
        let (mut input, path) = match self.pixels {
            Pixels::Decoded(texture) => {
                let expected = u64::from(self.width) * u64::from(self.height);
                if expected.checked_mul(4) != Some(texture.rgba().len() as u64) {
                    return Err("贴图像素数与尺寸不一致".into());
                }
                return upload(0, self.height, texture.rgba());
            }
            Pixels::Png { input, path } => (input, path),
        };
        let failure = |error: &dyn std::fmt::Display| format!("解码 {path} 失败: {error}");
        let mut reader = decoder(&mut input)
            .read_info()
            .map_err(|error| failure(&error))?;
        let info = reader.info();
        if (info.width, info.height) != (self.width, self.height) {
            return Err(format!("解码 {path} 失败: 贴图尺寸已改变"));
        }
        if info.animation_control.is_some()
            || info.interlaced
            || info.bit_depth == png::BitDepth::Sixteen
        {
            drop(reader);
            input.rewind().map_err(|error| failure(&error))?;
            let texture = decode_full(input).map_err(|error| failure(&error))?;
            if (texture.width(), texture.height()) != (self.width, self.height) {
                return Err(format!("解码 {path} 失败: 贴图尺寸已改变"));
            }
            return upload(0, self.height, texture.rgba());
        }

        let color = match reader.output_color_type() {
            (png::ColorType::Grayscale, png::BitDepth::Eight) => image::ColorType::L8,
            (png::ColorType::GrayscaleAlpha, png::BitDepth::Eight) => image::ColorType::La8,
            (png::ColorType::Rgb, png::BitDepth::Eight) => image::ColorType::Rgb8,
            (png::ColorType::Rgba, png::BitDepth::Eight) => image::ColorType::Rgba8,
            _ => return Err(format!("解码 {path} 失败: 不支持的 PNG 颜色格式")),
        };
        // Match the full decoder's limit before the channel conversion.
        Limits::default()
            .reserve_buffer(self.width, self.height, color)
            .map_err(|error| failure(&error))?;
        let row_bytes = (self.width as usize)
            .checked_mul(4)
            .ok_or_else(|| format!("解码 {path} 失败: 无效的行宽"))?;
        // Bound both transient memory and the number of driver calls. A single
        // very wide row is always transferred intact.
        let rows = ((512 * 1024 / row_bytes).clamp(1, 128) as u32).min(self.height);
        let mut strip = vec![0; row_bytes * rows as usize];
        let mut y = 0;
        while y < self.height {
            let count = rows.min(self.height - y);
            let data = &mut strip[..row_bytes * count as usize];
            for row in data.chunks_exact_mut(row_bytes) {
                if reader
                    .read_row(row)
                    .map_err(|error| failure(&error))?
                    .is_none()
                {
                    return Err(format!("解码 {path} 失败: 贴图数据提前结束"));
                }
                expand_row_to_rgba(row, color);
            }
            upload(y, count, data)?;
            y += count;
        }
        // Like next_frame(), flush the current IDAT stream and validate it.
        // Later ancillary chunks are outside the rendered frame.
        if reader
            .read_row(&mut strip[..row_bytes])
            .map_err(|error| failure(&error))?
            .is_some()
        {
            return Err(format!("解码 {path} 失败: 贴图行数超出声明的高度"));
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn into_decoded(self) -> Result<DecodedTexture, String> {
        let (width, height) = (self.width, self.height);
        let mut rgba = Vec::new();
        self.write_strips(|_, _, data| {
            rgba.extend_from_slice(data);
            Ok(())
        })?;
        Ok(DecodedTexture::new(width, height, rgba))
    }
}

fn expand_row_to_rgba(row: &mut [u8], color: image::ColorType) {
    let width = row.len() / 4;
    // The decoder starts at the left of each row. Expand from right to left so
    // the upload keeps its packed RGBA layout without a second buffer.
    match color {
        image::ColorType::L8 => {
            for x in (0..width).rev() {
                let gray = row[x];
                row[4 * x..][..4].copy_from_slice(&[gray, gray, gray, 255]);
            }
        }
        image::ColorType::La8 => {
            for x in (0..width).rev() {
                let [gray, alpha] = [row[2 * x], row[2 * x + 1]];
                row[4 * x..][..4].copy_from_slice(&[gray, gray, gray, alpha]);
            }
        }
        image::ColorType::Rgb8 => {
            for x in (0..width).rev() {
                let [r, g, b] = [row[3 * x], row[3 * x + 1], row[3 * x + 2]];
                row[4 * x..][..4].copy_from_slice(&[r, g, b, 255]);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    use std::io::Cursor;

    fn encoded(width: u32, height: u32, color: ExtendedColorType, data: &[u8]) -> Vec<u8> {
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(data, width, height, color)
            .unwrap();
        png
    }

    #[test]
    fn strips_match_full_decode_across_row_boundaries() {
        let (width, height) = (17, 259);
        let pixels: Vec<_> = (0..width * height * 4)
            .map(|index| (index * 17) as u8)
            .collect();
        let png = encoded(width, height, ExtendedColorType::Rgba8, &pixels);
        let reference = decode_full(Cursor::new(&png)).unwrap();
        let texture = UploadTexture::png("atlas".into(), Cursor::new(png)).unwrap();
        let mut spans = Vec::new();
        texture
            .write_strips(|y, count, data| {
                let first = (y * width * 4) as usize;
                let end = ((y + count) * width * 4) as usize;
                assert_eq!(data, &reference.rgba()[first..end]);
                spans.push((y, count));
                Ok(())
            })
            .unwrap();
        assert_eq!(spans, [(0, 128), (128, 128), (256, 3)]);
    }

    #[test]
    fn non_rgba_pngs_stream_the_same_pixels_as_the_full_decoder() {
        let (width, height) = (17, 259);
        let mut indexed = Vec::new();
        let mut encoder = png::Encoder::new(&mut indexed, width, height);
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_depth(png::BitDepth::Four);
        encoder.set_palette(vec![19, 4, 53, 11, 55, 23, 121, 70, 14]);
        encoder.set_trns(vec![0, 111]);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&vec![0x12; width.div_ceil(2) as usize * height as usize])
            .unwrap();
        let others = [
            (ExtendedColorType::Rgb8, 3),
            (ExtendedColorType::L8, 1),
            (ExtendedColorType::La8, 2),
        ]
        .map(|(color, channels)| {
            let bytes: Vec<_> = (0..width * height * channels)
                .map(|index| (index * 17) as u8)
                .collect();
            encoded(width, height, color, &bytes)
        });
        for png in others.into_iter().chain([indexed]) {
            let reference = decode_full(Cursor::new(&png)).unwrap();
            let texture = UploadTexture::png("atlas".into(), Cursor::new(png)).unwrap();
            let mut spans = Vec::new();
            texture
                .write_strips(|y, count, data| {
                    let first = (y * width * 4) as usize;
                    let end = ((y + count) * width * 4) as usize;
                    assert_eq!(data, &reference.rgba()[first..end]);
                    spans.push((y, count));
                    Ok(())
                })
                .unwrap();
            assert_eq!(spans, [(0, 128), (128, 128), (256, 3)]);
        }
    }

    #[test]
    fn incomplete_idat_fails_the_upload() {
        let mut png = encoded(1, 1, ExtendedColorType::Rgba8, &[10, 20, 30, 40]);
        let idat = png.windows(4).position(|word| word == b"IDAT").unwrap();
        png.truncate(idat + 5);
        let texture = UploadTexture::png("truncated.png".into(), Cursor::new(png)).unwrap();
        assert!(
            texture
                .write_strips(|_, _, _| Ok(()))
                .unwrap_err()
                .contains("truncated.png")
        );
    }
}
