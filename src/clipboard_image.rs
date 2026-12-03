//! Bounded image attachments owned by clipboard history. No network or user file reads.
use image::{DynamicImage, ImageDecoder, ImageFormat, RgbaImage};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

pub const MAX_PIXELS: u64 = 12_000_000;
pub const MAX_ENCODED_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_NATIVE_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    pub file: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub fingerprint: u64,
}
impl Image {
    pub fn valid(&self) -> bool {
        valid_file(&self.file)
            && dimensions(self.width, self.height).is_ok()
            && self.bytes > 0
            && self.bytes <= MAX_ENCODED_BYTES
    }
    pub fn summary(&self) -> String {
        let size = if self.bytes < 1024 * 1024 {
            format!("{} KB", (self.bytes + 1023) / 1024)
        } else {
            format!("{:.1} MB", self.bytes as f64 / (1024.0 * 1024.0))
        };
        format!("{} × {} · {}", self.width, self.height, size)
    }
}

pub struct Prepared {
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
    pub fingerprint: u64,
    pub thumbnail: Arc<RgbaImage>,
}

fn dimensions(width: u32, height: u32) -> Result<(), String> {
    if width == 0
        || height == 0
        || width > 16_384
        || height > 16_384
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        Err("剪贴板图片最多支持 1200 万像素，请先缩小图片".into())
    } else {
        Ok(())
    }
}

pub fn prepare(pixels: RgbaImage) -> Result<Prepared, String> {
    let (width, height) = pixels.dimensions();
    dimensions(width, height)?;
    let thumbnail = Arc::new(image::imageops::thumbnail(&pixels, 112, 64));
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(pixels)
        .write_to(&mut output, ImageFormat::Png)
        .map_err(|_| "无法保存剪贴板图片".to_owned())?;
    let png = output.into_inner();
    if png.len() as u64 > MAX_ENCODED_BYTES {
        return Err("剪贴板图片超过 16 MiB，未加入历史".into());
    }
    let mut hash = DefaultHasher::new();
    width.hash(&mut hash);
    height.hash(&mut hash);
    png.hash(&mut hash);
    Ok(Prepared {
        width,
        height,
        png,
        fingerprint: hash.finish(),
        thumbnail,
    })
}

pub fn decode_png(bytes: &[u8]) -> Result<RgbaImage, String> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_ENCODED_BYTES {
        return Err("剪贴板 PNG 为空或过大".into());
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(64 * 1024 * 1024);
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    reader.limits(limits.clone());
    let mut decoder = reader
        .into_decoder()
        .map_err(|_| "剪贴板 PNG 无法解码".to_owned())?;
    let (width, height) = decoder.dimensions();
    dimensions(width, height)?;
    // into_decoder does not reserve the output buffer like ImageReader::decode does.
    limits
        .reserve(decoder.total_bytes())
        .map_err(|_| "剪贴板 PNG 解码超出内存限制".to_owned())?;
    decoder
        .set_limits(limits)
        .map_err(|_| "剪贴板 PNG 解码超出内存限制".to_owned())?;
    DynamicImage::from_decoder(decoder)
        .map(DynamicImage::into_rgba8)
        .map_err(|_| "剪贴板 PNG 无法解码".into())
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, String> {
    let data = bytes.get(at..at + 4).ok_or("剪贴板位图数据不完整")?;
    Ok(u32::from_le_bytes(data.try_into().unwrap()))
}
fn u16_at(bytes: &[u8], at: usize) -> Result<u16, String> {
    let data = bytes.get(at..at + 2).ok_or("剪贴板位图数据不完整")?;
    Ok(u16::from_le_bytes(data.try_into().unwrap()))
}

/// Accept common true-colour packed DIB/DIBV5, with explicit alpha only when a mask declares it.
pub fn decode_dib(bytes: &[u8]) -> Result<RgbaImage, String> {
    if bytes.len() > MAX_NATIVE_BYTES {
        return Err("剪贴板位图过大".into());
    }
    let header = u32_at(bytes, 0)? as usize;
    if ![40, 52, 56, 108, 124].contains(&header) || bytes.len() < header {
        return Err("剪贴板位图头不受支持".into());
    }
    let width = u32_at(bytes, 4)? as i32;
    let signed_height = u32_at(bytes, 8)? as i32;
    if width <= 0 || signed_height == 0 || signed_height == i32::MIN || u16_at(bytes, 12)? != 1 {
        return Err("剪贴板位图尺寸无效".into());
    }
    let height = signed_height.unsigned_abs();
    let width = width as u32;
    dimensions(width, height)?;
    let bits = u16_at(bytes, 14)?;
    let compression = u32_at(bytes, 16)?;
    if !matches!(bits, 24 | 32) || !matches!(compression, 0 | 3) || bits == 24 && compression != 0 {
        return Err("仅记录 24/32 位 RGB 剪贴板图片".into());
    }
    let mut offset = header;
    let mut alpha = false;
    if compression == 3 {
        let mask_at = if header == 40 {
            offset += 12;
            40
        } else {
            40
        };
        if u32_at(bytes, mask_at)? != 0x00ff0000
            || u32_at(bytes, mask_at + 4)? != 0x0000ff00
            || u32_at(bytes, mask_at + 8)? != 0x000000ff
        {
            return Err("剪贴板位图通道不受支持".into());
        }
        if header >= 56 {
            let mask = u32_at(bytes, 52)?;
            if !matches!(mask, 0 | 0xff000000) {
                return Err("剪贴板透明通道不受支持".into());
            }
            alpha = mask != 0;
        }
    }
    let colors = u32_at(bytes, 32)? as usize;
    if colors > 256 {
        return Err("剪贴板位图调色板无效".into());
    }
    offset = offset.checked_add(colors * 4).ok_or("剪贴板位图范围无效")?;
    let stride = ((width as usize * bits as usize / 8) + 3) & !3;
    let size = stride
        .checked_mul(height as usize)
        .ok_or("剪贴板位图范围无效")?;
    if offset.checked_add(size).is_none_or(|end| end > bytes.len()) {
        return Err("剪贴板位图像素不完整".into());
    }
    let mut pixels = RgbaImage::new(width, height);
    for y in 0..height as usize {
        let row = if signed_height < 0 {
            y
        } else {
            height as usize - 1 - y
        };
        for x in 0..width as usize {
            let at = offset + row * stride + x * usize::from(bits / 8);
            pixels.put_pixel(
                x as u32,
                y as u32,
                image::Rgba([
                    bytes[at + 2],
                    bytes[at + 1],
                    bytes[at],
                    if alpha { bytes[at + 3] } else { 255 },
                ]),
            );
        }
    }
    Ok(pixels)
}

pub fn valid_file(file: &str) -> bool {
    let Some(body) = file
        .strip_prefix("clip-img-")
        .and_then(|v| v.strip_suffix(".png"))
    else {
        return false;
    };
    body.len() >= 16 && body.len() <= 64 && body.bytes().all(|v| v.is_ascii_hexdigit() || v == b'-')
}

pub fn directory(history_path: &Path) -> PathBuf {
    history_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("clipboard-images")
}

pub fn owned_path(root: &Path, file: &str) -> Result<PathBuf, String> {
    if !valid_file(file) {
        return Err("剪贴板图片附件名称无效".into());
    }
    if let Ok(meta) = std::fs::symlink_metadata(root) {
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err("剪贴板附件目录不可用".into());
        }
    }
    Ok(root.join(file))
}

pub fn read_owned(root: &Path, image: &Image) -> Result<Vec<u8>, String> {
    if !image.valid() {
        return Err("剪贴板图片记录无效".into());
    }
    let path = owned_path(root, &image.file)?;
    let file = std::fs::File::open(&path).map_err(|_| "剪贴板图片附件已丢失".to_owned())?;
    let meta = std::fs::symlink_metadata(&path).map_err(|_| "无法读取剪贴板图片附件".to_owned())?;
    if !meta.is_file()
        || meta.file_type().is_symlink()
        || meta.len() != image.bytes
        || meta.len() > MAX_ENCODED_BYTES
    {
        return Err("剪贴板图片附件不完整".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_ENCODED_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "无法读取剪贴板图片附件".to_owned())?;
    if bytes.len() as u64 != image.bytes {
        return Err("剪贴板图片附件不完整".into());
    }
    Ok(bytes)
}

pub fn save(root: &Path, prepared: &Prepared) -> Result<Image, String> {
    use std::io::Write;
    std::fs::create_dir_all(root).map_err(|_| "无法创建剪贴板图片目录".to_owned())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "系统时钟不可用".to_owned())?
        .as_nanos();
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("clip-img-{stamp:032x}-{seq:016x}.png");
    let path = owned_path(root, &name)?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|_| "无法创建剪贴板图片附件".to_owned())?;
    if file
        .write_all(&prepared.png)
        .and_then(|_| file.sync_all())
        .is_err()
    {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err("无法保存剪贴板图片附件".into());
    }
    Ok(Image {
        file: name,
        width: prepared.width,
        height: prepared.height,
        bytes: prepared.png.len() as u64,
        fingerprint: prepared.fingerprint,
    })
}

pub fn delete_owned(root: &Path, image: &Image) {
    if let Ok(path) = owned_path(root, &image.file) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_png_decode_budget_counts_sixteen_bit_output_before_conversion() {
        use std::io::Write;

        fn png(width: u32, height: u32) -> Vec<u8> {
            fn chunk(bytes: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
                bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
                bytes.extend_from_slice(kind);
                bytes.extend_from_slice(data);
                let mut crc = flate2::Crc::new();
                crc.update(kind);
                crc.update(data);
                bytes.extend_from_slice(&crc.sum().to_be_bytes());
            }

            let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
            let mut header = Vec::new();
            header.extend_from_slice(&width.to_be_bytes());
            header.extend_from_slice(&height.to_be_bytes());
            header.extend_from_slice(&[16, 6, 0, 0, 0]); // RGBA16, standard compression/filtering.
            chunk(&mut bytes, b"IHDR", &header);
            let mut compressed = flate2::write::ZlibEncoder::new(
                Vec::new(),
                flate2::Compression::fast(),
            );
            // Stream zero scanlines so building the fixture needs only one row of pixels.
            let row = vec![0; width as usize * 8 + 1];
            for _ in 0..height {
                compressed.write_all(&row).unwrap();
            }
            chunk(&mut bytes, b"IDAT", &compressed.finish().unwrap());
            chunk(&mut bytes, b"IEND", &[]);
            bytes
        }

        assert_eq!(decode_png(&png(8, 4)).unwrap().dimensions(), (8, 4));
        let bytes = png(4096, 2049);
        assert!(bytes.len() < MAX_ENCODED_BYTES as usize);
        assert!(4096_u64 * 2049 < MAX_PIXELS);
        assert!(4096_u64 * 2049 * 8 > 64 * 1024 * 1024);
        assert!(
            decode_png(&bytes).is_err(),
            "an RGBA16 decoder buffer above 64 MiB must be rejected before conversion to RGBA8"
        );
    }

    #[test]
    fn clipboard_images_decode_dib_padding_direction_and_explicit_alpha() {
        let mut dib = vec![0; 48];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1u32.to_le_bytes());
        dib[8..12].copy_from_slice(&2i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&24u16.to_le_bytes());
        dib[40..48].copy_from_slice(&[255, 0, 0, 0, 0, 0, 255, 0]);
        let image = decode_dib(&dib).unwrap();
        assert_eq!(image.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(0, 1).0, [0, 0, 255, 255]);
        dib[8..12].copy_from_slice(&(-2i32).to_le_bytes());
        assert_eq!(
            decode_dib(&dib).unwrap().get_pixel(0, 0).0,
            [0, 0, 255, 255]
        );
        let mut v5 = vec![0; 128];
        v5[0..4].copy_from_slice(&124u32.to_le_bytes());
        v5[4..8].copy_from_slice(&1u32.to_le_bytes());
        v5[8..12].copy_from_slice(&1u32.to_le_bytes());
        v5[12..14].copy_from_slice(&1u16.to_le_bytes());
        v5[14..16].copy_from_slice(&32u16.to_le_bytes());
        v5[16..20].copy_from_slice(&3u32.to_le_bytes());
        for (offset, value) in [
            (40, 0x00ff0000u32),
            (44, 0x0000ff00),
            (48, 0xff),
            (52, 0xff000000),
        ] {
            v5[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        v5[124..128].copy_from_slice(&[1, 2, 3, 64]);
        assert_eq!(decode_dib(&v5).unwrap().get_pixel(0, 0).0, [3, 2, 1, 64]);
        assert!(decode_dib(&v5[..127]).is_err());
        v5[4..8].copy_from_slice(&20_000u32.to_le_bytes());
        assert!(decode_dib(&v5).is_err());
    }
    #[test]
    fn clipboard_image_names_cannot_escape_owned_directory() {
        for invalid in [
            "../a.png",
            "/tmp/a.png",
            "clip-img-../x.png",
            "clip-img-1234567890abcdef.PNG",
            "user.png",
        ] {
            assert!(!valid_file(invalid));
        }
        assert!(valid_file("clip-img-0123456789abcdef.png"));
    }
}
