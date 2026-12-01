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
        let direct = !info.interlaced
            && info.color_type == png::ColorType::Rgba
            && info.bit_depth == png::BitDepth::Eight;
        drop(probe);
        input.rewind().map_err(|error| failure(&error))?;
        if !direct {
            return decode_full(input)
                .map(Self::from)
                .map_err(|error| failure(&error));
        }
        // Preserve ImageReader::decode's full-output limit even though the
        // streaming path only needs a fraction of that memory.
        Limits::default()
            .reserve_buffer(width, height, image::ColorType::Rgba8)
            .map_err(|error| failure(&error))?;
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
            || info.color_type != png::ColorType::Rgba
            || info.bit_depth != png::BitDepth::Eight
        {
            drop(reader);
            input.rewind().map_err(|error| failure(&error))?;
            let texture = decode_full(input).map_err(|error| failure(&error))?;
            if (texture.width(), texture.height()) != (self.width, self.height) {
                return Err(format!("解码 {path} 失败: 贴图尺寸已改变"));
            }
            return upload(0, self.height, texture.rgba());
        }

        let row_bytes = reader
            .output_line_size(self.width)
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
    fn rgb_png_keeps_the_full_decoder_conversion() {
        let png = encoded(2, 1, ExtendedColorType::Rgb8, &[1, 2, 3, 12, 13, 14]);
        let texture = UploadTexture::png("rgb".into(), Cursor::new(png)).unwrap();
        let rgba = texture.into_decoded().unwrap();
        assert_eq!(rgba.rgba(), &[1, 2, 3, 255, 12, 13, 14, 255]);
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
