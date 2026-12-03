//! Native clipboard support for completed image tasks.
//!
//! `copy_image` performs file I/O and decoding and must run on a worker thread.
//! Copying never modifies the output file or the original input image.

use std::path::Path;

/// Copy PNG/JPEG/WebP pixels and their output file to the Windows clipboard.
///
/// Accepts at most 128 MiB of encoded data and `image_tasks::MAX_PIXELS` pixels
/// (24 MP). CF_DIBV5 retains alpha; the legacy CF_DIB representation composites
/// transparency over white. Applications choose which format they can paste.
#[cfg(windows)]
pub fn copy_image(path: &Path) -> Result<(), String> {
    let rgba = read_image(path)?;
    let (dib_v5, dib) = dib_bytes(rgba.width(), rgba.height(), rgba.as_raw())?;
    drop(rgba);
    let file_drop = file_drop_bytes(path)?;
    win::write_clipboard(&dib_v5, &dib, Some(&file_drop), None)
}

/// Copy an already validated history attachment in one marked transaction.
/// The bitmap and PNG have no file-drop reference, so removing a history item
/// later cannot leave another application's paste pointing at a deleted file.
#[cfg(windows)]
pub(crate) fn copy_history_image(pixels: &image::RgbaImage, png: &[u8]) -> Result<(), String> {
    let (v5, dib) = dib_bytes(pixels.width(), pixels.height(), pixels.as_raw())?;
    win::write_clipboard(&v5, &dib, None, Some(png))
}

#[cfg(not(windows))]
pub(crate) fn copy_history_image(_pixels: &image::RgbaImage, _png: &[u8]) -> Result<(), String> {
    Err("图片剪贴板复制仅支持 Windows".into())
}

#[cfg(not(windows))]
pub fn copy_image(_path: &Path) -> Result<(), String> {
    Err(crate::tr!(
        "复制图片目前仅支持 Windows",
        "Copying images is currently supported on Windows only"
    )
    .into())
}

#[cfg(windows)]
fn read_image(path: &Path) -> Result<image::RgbaImage, String> {
    use image::ImageDecoder;
    use std::io::Read;

    const MAX_BYTES: u64 = 128 * 1024 * 1024;
    let file = std::fs::File::open(path).map_err(
        |error| crate::tr!("无法读取处理结果：{}", "Could not read the result: {}"; error),
    )?;
    let metadata = file.metadata().map_err(
        |error| crate::tr!("无法读取处理结果信息：{}", "Could not inspect the result: {}"; error),
    )?;
    if !metadata.is_file() {
        return Err(crate::tr!("处理结果不是图片文件", "The result is not an image file").into());
    }
    let too_large = || {
        crate::tr!(
            "复制图片最多支持 128 MiB，请先缩小图片",
            "Copying supports images up to 128 MiB; resize the image first"
        )
        .to_string()
    };
    if metadata.len() > MAX_BYTES {
        return Err(too_large());
    }
    // Bound the read as well as metadata: another process can grow the file.
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(
        |error| crate::tr!("无法读取处理结果：{}", "Could not read the result: {}"; error),
    )?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(too_large());
    }
    let format = image::guess_format(&bytes).map_err(
        |error| crate::tr!("无法识别图片：{}", "Could not recognize the image: {}"; error),
    )?;
    if !matches!(
        format,
        image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
    ) {
        return Err(crate::tr!(
            "复制仅支持 PNG、JPEG 和 WebP 图片",
            "Copying supports PNG, JPEG and WebP images only"
        )
        .into());
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(crate::image_tasks::MAX_PIXELS as u32);
    limits.max_image_height = Some(crate::image_tasks::MAX_PIXELS as u32);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let decoder = reader
        .into_decoder()
        .map_err(|error| crate::tr!("无法解码图片：{}", "Could not decode the image: {}"; error))?;
    let (width, height) = decoder.dimensions();
    dib_layout(width, height)?;
    image::DynamicImage::from_decoder(decoder)
        .map(image::DynamicImage::into_rgba8)
        .map_err(|error| crate::tr!("无法解码图片：{}", "Could not decode the image: {}"; error))
}

#[cfg(any(windows, test))]
struct DibLayout {
    rgba_stride: usize,
    rgba_bytes: usize,
    rgb_stride: usize,
    rgb_bytes: usize,
}

#[cfg(any(windows, test))]
fn dib_layout(width: u32, height: u32) -> Result<DibLayout, String> {
    let invalid = || {
        crate::tr!(
            "复制图片需要有效尺寸且不超过 2400 万像素，请先缩小图片",
            "Copying needs valid dimensions and at most 24 million pixels; resize the image first"
        )
        .to_string()
    };
    if width == 0
        || height == 0
        || width > i32::MAX as u32
        || height > i32::MAX as u32
        || u64::from(width) * u64::from(height) > crate::image_tasks::MAX_PIXELS
    {
        return Err(invalid());
    }
    let width = usize::try_from(width).map_err(|_| invalid())?;
    let height = usize::try_from(height).map_err(|_| invalid())?;
    let rgba_stride = width.checked_mul(4).ok_or_else(invalid)?;
    let rgba_bytes = rgba_stride.checked_mul(height).ok_or_else(invalid)?;
    let rgb_stride = width
        .checked_mul(3)
        .and_then(|size| size.checked_add(3))
        .map(|size| size & !3)
        .ok_or_else(invalid)?;
    let rgb_bytes = rgb_stride.checked_mul(height).ok_or_else(invalid)?;
    // Both DIB headers store biSizeImage in a DWORD.
    u32::try_from(rgba_bytes).map_err(|_| invalid())?;
    u32::try_from(rgb_bytes).map_err(|_| invalid())?;
    Ok(DibLayout {
        rgba_stride,
        rgba_bytes,
        rgb_stride,
        rgb_bytes,
    })
}

#[cfg(any(windows, test))]
fn buffer(size: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    out.try_reserve_exact(size).map_err(|_| {
        crate::tr!(
            "内存不足，无法复制图片，请先缩小图片",
            "Not enough memory to copy the image; resize it first"
        )
        .to_string()
    })?;
    out.resize(size, 0);
    Ok(out)
}

#[cfg(any(windows, test))]
fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

/// Packed DIB data has no BITMAPFILEHEADER. Positive heights use bottom-up rows.
/// V5 uses straight BGRA with explicit masks; 24-bit BI_RGB has padded BGR rows.
#[cfg(any(windows, test))]
fn dib_bytes(width: u32, height: u32, rgba: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    let layout = dib_layout(width, height)?;
    if rgba.len() != layout.rgba_bytes {
        return Err(crate::tr!("图片像素数据不完整", "The image pixel data is incomplete").into());
    }
    let mut v5 = buffer(124 + layout.rgba_bytes)?;
    let mut legacy = buffer(40 + layout.rgb_bytes)?;
    for (bytes, header, bits, size) in [
        (&mut v5, 124, 32u16, layout.rgba_bytes),
        (&mut legacy, 40, 24u16, layout.rgb_bytes),
    ] {
        put_u32(bytes, 0, header);
        put_u32(bytes, 4, width);
        put_u32(bytes, 8, height);
        bytes[12..14].copy_from_slice(&1u16.to_le_bytes());
        bytes[14..16].copy_from_slice(&bits.to_le_bytes());
        put_u32(bytes, 20, size as u32);
    }
    put_u32(&mut v5, 16, 3); // BI_BITFIELDS
    put_u32(&mut v5, 40, 0x00ff_0000); // red
    put_u32(&mut v5, 44, 0x0000_ff00); // green
    put_u32(&mut v5, 48, 0x0000_00ff); // blue
    put_u32(&mut v5, 52, 0xff00_0000); // alpha
    put_u32(&mut v5, 56, 0x7352_4742); // LCS_sRGB
    put_u32(&mut v5, 108, 4); // LCS_GM_IMAGES

    for (row, source) in rgba.chunks_exact(layout.rgba_stride).rev().enumerate() {
        let v5_row = 124 + row * layout.rgba_stride;
        let legacy_row = 40 + row * layout.rgb_stride;
        for (column, pixel) in source.chunks_exact(4).enumerate() {
            let [r, g, b, a] = [pixel[0], pixel[1], pixel[2], pixel[3]];
            let offset = v5_row + column * 4;
            v5[offset..offset + 4].copy_from_slice(&[b, g, r, a]);
            let on_white = |channel: u8| {
                ((u32::from(channel) * u32::from(a) + 255 * (255 - u32::from(a)) + 127) / 255) as u8
            };
            let offset = legacy_row + column * 3;
            legacy[offset..offset + 3].copy_from_slice(&[on_white(b), on_white(g), on_white(r)]);
        }
    }
    Ok((v5, legacy))
}

#[cfg(windows)]
fn file_drop_bytes(path: &Path) -> Result<Vec<u8>, String> {
    use std::os::windows::ffi::OsStrExt;

    let path = path.canonicalize().map_err(
        |error| crate::tr!("无法定位处理结果：{}", "Could not locate the result: {}"; error),
    )?;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let size = wide
        .len()
        .checked_mul(2)
        .and_then(|size| size.checked_add(20))
        .ok_or_else(|| crate::tr!("文件路径过长", "The file path is too long").to_string())?;
    let mut bytes = buffer(size)?;
    put_u32(&mut bytes, 0, 20); // DROPFILES.pFiles
    put_u32(&mut bytes, 16, 1); // DROPFILES.fWide
    for (value, chunk) in wide.iter().zip(bytes[20..].chunks_exact_mut(2)) {
        chunk.copy_from_slice(&value.to_le_bytes());
    }
    Ok(bytes)
}

#[cfg(windows)]
mod win {
    use clipboard_win::{formats, raw, Clipboard};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    struct ClipboardOwner {
        window: HWND,
    }

    impl Drop for ClipboardOwner {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.window);
            }
        }
    }

    pub(super) fn write_clipboard(
        v5: &[u8],
        legacy: &[u8],
        file: Option<&[u8]>,
        history_png: Option<&[u8]>,
    ) -> Result<(), String> {
        // OpenClipboard(NULL) + EmptyClipboard has no owner. Use an invisible
        // native window on this worker; no delayed rendering/message loop is used.
        let owner = ClipboardOwner {
            window: unsafe {
                CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                windows::core::w!("STATIC"),
                windows::core::w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
            .map_err(|error| {
                crate::tr!("无法创建图片剪贴板窗口：{}", "Could not create the image clipboard window: {}"; error)
            })?
            },
        };
        // Declared after owner so the clipboard always closes before HWND is freed.
        let _clipboard = Clipboard::new_for(owner.window.0).map_err(|error| {
            crate::tr!("剪贴板正被占用，请稍后重试：{}", "The clipboard is busy; try again shortly: {}"; error)
        })?;
        raw::empty().map_err(
            |error| crate::tr!("无法清空剪贴板：{}", "Could not clear the clipboard: {}"; error),
        )?;
        if history_png.is_some() {
            let marker = clipboard_win::register_format(crate::clipboard::HISTORY_COPY_FORMAT)
                .ok_or("无法注册历史复制标记")?;
            // Write the marker before any pixels. Even a partially failed copy
            // must not promote or duplicate a history row when the listener wakes.
            raw::set_without_clear(marker.get(), &[1])
                .map_err(|_| "无法标记历史图片复制".to_owned())?;
        }
        // clipboard-win allocates movable HGLOBAL memory, unlocks before setting,
        // transfers ownership only on success, and frees its allocation on failure.
        raw::set_without_clear(formats::CF_DIBV5, v5).map_err(
            |error| crate::tr!("无法复制图片：{}", "Could not copy the image: {}"; error),
        )?;
        raw::set_without_clear(formats::CF_DIB, legacy).map_err(|error| {
            crate::tr!("图片已复制，但旧版软件兼容格式写入失败：{}", "The image was copied, but the legacy image format could not be written: {}"; error)
        })?;
        if let Some(png) = history_png {
            let format = clipboard_win::register_format("PNG").ok_or("无法注册 PNG 剪贴板格式")?;
            raw::set_without_clear(format.get(), png)
                .map_err(|_| "图片已复制，但 PNG 格式写入失败".to_owned())?;
        }
        if let Some(file) = file {
            raw::set_without_clear(formats::CF_HDROP, file).map_err(|error| {
                crate::tr!("图片已复制，但文件粘贴格式写入失败：{}", "The image was copied, but the file paste format could not be written: {}"; error)
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u32_at(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    #[test]
    fn two_by_two_dib_is_bottom_up_bgra_and_preserves_alpha() {
        let rgba = [
            255, 0, 0, 255, 0, 255, 0, 128, // top: red, half-alpha green
            0, 0, 255, 0, 12, 34, 56, 255, // bottom: transparent blue, opaque color
        ];
        let (v5, legacy) = dib_bytes(2, 2, &rgba).unwrap();
        assert_eq!(u32_at(&v5, 0), 124);
        assert_eq!(u32_at(&v5, 4), 2);
        assert_eq!(u32_at(&v5, 8), 2);
        assert_eq!(u32_at(&v5, 16), 3);
        assert_eq!(u32_at(&v5, 20), 16);
        assert_eq!(u32_at(&v5, 40), 0x00ff_0000);
        assert_eq!(u32_at(&v5, 52), 0xff00_0000);
        assert_eq!(u32_at(&v5, 56), 0x7352_4742);
        assert_eq!(
            &v5[124..],
            &[255, 0, 0, 0, 56, 34, 12, 255, 0, 0, 255, 255, 0, 255, 0, 128]
        );
        assert_eq!(u32_at(&legacy, 0), 40);
        assert_eq!(&legacy[14..16], &24u16.to_le_bytes());
        assert_eq!(u32_at(&legacy, 16), 0);
        assert_eq!(u32_at(&legacy, 20), 16);
        assert_eq!(
            &legacy[40..],
            &[255, 255, 255, 56, 34, 12, 0, 0, 0, 0, 255, 127, 255, 127, 0, 0]
        );
    }

    #[test]
    fn invalid_dimensions_and_pixel_count_fail_before_allocating() {
        assert!(dib_bytes(0, 1, &[]).is_err());
        assert!(dib_bytes(1, 0, &[]).is_err());
        assert!(dib_bytes(u32::MAX, u32::MAX, &[]).is_err());
        assert!(dib_bytes(i32::MAX as u32 + 1, 1, &[]).is_err());
        assert!(dib_bytes(6001, 4000, &[]).is_err());
        assert!(dib_bytes(2, 2, &[0; 15]).is_err());
        let max = dib_layout(6000, 4000).unwrap();
        assert_eq!(max.rgba_bytes, 96_000_000);
        assert_eq!(max.rgb_bytes, 72_000_000);
    }

    #[test]
    fn legacy_dib_padding_is_zero() {
        let (_, legacy) = dib_bytes(1, 2, &[1, 2, 3, 255, 4, 5, 6, 255]).unwrap();
        assert_eq!(&legacy[40..], &[6, 5, 4, 0, 3, 2, 1, 0]);
    }
}
