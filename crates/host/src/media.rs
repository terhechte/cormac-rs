//! Read-only, on-demand access to the folder or picture of a specific pane.
//! Listings and pixel buffers never enter the persistent workspace or state broadcast.
use cormac_core::{DirectoryListing, FileEntry, ImagePreview, is_image_path};
use std::{
    fs,
    io::Read,
    path::Path,
    sync::{Arc, OnceLock},
    time::UNIX_EPOCH,
};

const MAX_FILES: usize = 20_000;
const MAX_INPUT: u64 = 128 * 1024 * 1024;
const MAX_EDGE: u32 = 4096;

pub fn list(path: &str) -> Result<DirectoryListing, String> {
    let dir = Path::new(path);
    let mut listing = DirectoryListing {
        path: path.into(),
        parent: dir.parent().map(|p| p.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let stream = fs::read_dir(dir).map_err(|e| format!("Cannot open folder: {e}"))?;
    for entry in stream {
        if listing.entries.len() == MAX_FILES {
            listing.truncated = true;
            break;
        }
        let entry = entry.map_err(|e| e.to_string())?;
        let file = entry.path();
        // Lossy conversion can make two different paths point at the same item.
        let Some(path) = file.to_str() else {
            listing.truncated = true;
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_symlink = entry.file_type().is_ok_and(|t| t.is_symlink());
        let meta = fs::metadata(&file).ok();
        let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
        let is_image = meta.as_ref().is_some_and(|m| m.is_file()) && is_image_path(&name);
        let bytes = meta.as_ref().map_or(0, fs::Metadata::len);
        let modified = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |t| t.as_secs());
        listing.entries.push(FileEntry {
            name,
            path: path.into(),
            is_dir,
            is_symlink,
            is_image,
            bytes,
            modified,
        });
    }
    Ok(listing)
}

fn neighbors(path: &Path, image: &mut ImagePreview) {
    image.position = 1;
    image.total = 1;
    let Some(dir) = path.parent() else { return };
    let Ok(stream) = fs::read_dir(dir) else {
        return;
    };
    let mut paths = Vec::new();
    for entry in stream.flatten().take(MAX_FILES) {
        let candidate = entry.path();
        let Some(name) = candidate.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_image_path(name)
            && (!name.starts_with('.') || candidate == path)
            && candidate.is_file()
            && let Some(s) = candidate.to_str()
        {
            paths.push((name.to_lowercase(), s.to_owned()));
        }
    }
    paths.sort_unstable();
    if let Some(i) = paths.iter().position(|(_, p)| Path::new(p) == path) {
        image.position = i + 1;
        image.total = paths.len();
        image.previous = i.checked_sub(1).map(|j| paths[j].1.clone());
        image.next = paths.get(i + 1).map(|(_, p)| p.clone());
    }
}

pub fn preview(path: &str) -> Result<ImagePreview, String> {
    if !is_image_path(path) {
        return Err("Choose a supported image file".into());
    }
    let path = Path::new(path);
    let meta = fs::metadata(path).map_err(|e| format!("Cannot read image: {e}"))?;
    if !meta.is_file() {
        return Err("Choose a regular file".into());
    }
    let format = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_uppercase();
    let limit = if format == "SVG" {
        8 * 1024 * 1024
    } else {
        MAX_INPUT
    };
    let too_large = || {
        format!(
            "Image exceeds the {} MiB preview limit",
            limit / (1024 * 1024)
        )
    };
    if meta.len() > limit {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    fs::File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(too_large());
    }
    let mut image = if format == "SVG" {
        svg(&bytes)?
    } else {
        raster(&bytes)?
    };
    image.bytes = bytes.len() as u64;
    image.format = format;
    // CoreGraphics and tiny-skia return premultiplied color. Bevy samples straight RGBA.
    for pixel in image.rgba.as_chunks_mut::<4>().0 {
        let a = u16::from(pixel[3]);
        if a != 0 && a != 255 {
            for c in &mut pixel[..3] {
                *c = ((u16::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    neighbors(path, &mut image);
    Ok(image)
}

fn svg(bytes: &[u8]) -> Result<ImagePreview, String> {
    use resvg::{tiny_skia, usvg};
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let mut options = usvg::Options {
        fontdb: FONTS
            .get_or_init(|| {
                let mut db = usvg::fontdb::Database::new();
                db.load_system_fonts();
                Arc::new(db)
            })
            .clone(),
        ..Default::default()
    };
    // A picture must not read other files through an external image reference.
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let text = std::str::from_utf8(bytes).map_err(|_| "Expected UTF-8 SVG")?;
    let tree = usvg::Tree::from_str(text, &options).map_err(|e| e.to_string())?;
    let size = tree.size();
    let scale = (MAX_EDGE as f32 / size.width().max(size.height())).min(3.);
    let width = (size.width() * scale).round().clamp(1., MAX_EDGE as f32) as u32;
    let height = (size.height() * scale).round().clamp(1., MAX_EDGE as f32) as u32;
    let mut canvas = tiny_skia::Pixmap::new(width, height).ok_or("Invalid SVG dimensions")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut canvas.as_mut(),
    );
    Ok(ImagePreview {
        rgba: canvas.take(),
        width,
        height,
        original_width: size.width().round().max(1.) as u32,
        original_height: size.height().round().max(1.) as u32,
        ..Default::default()
    })
}

#[cfg(target_os = "macos")]
fn raster(bytes: &[u8]) -> Result<ImagePreview, String> {
    use objc2_core_foundation::{
        CFBoolean, CFData, CFDictionary, CFNumber, CFString, CFType, CGPoint, CGRect, CGSize,
    };
    use objc2_core_graphics::{
        CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
        CGImageByteOrderInfo, kCGColorSpaceSRGB,
    };
    use objc2_image_io::*;
    let data = CFData::from_bytes(bytes);
    // SAFETY: ImageIO takes immutable CFData and returns a retained source. All
    // constants here are the documented dictionary keys with CFBoolean/CFNumber values.
    let (bitmap, mut original_width, mut original_height) = unsafe {
        let source = CGImageSource::with_data(&data, None).ok_or("Unknown image format")?;
        if source.count() == 0 {
            return Err("No frames in image".into());
        }
        let properties = source
            .properties_at_index(0, None)
            .ok_or("Cannot read image dimensions")?;
        let number = |key: &CFString| {
            let p = properties.value(std::ptr::from_ref(key).cast());
            p.cast::<CFType>()
                .as_ref()?
                .downcast_ref::<CFNumber>()?
                .as_i32()
        };
        let mut w = number(kCGImagePropertyPixelWidth).unwrap_or_default();
        let mut h = number(kCGImagePropertyPixelHeight).unwrap_or_default();
        if matches!(number(kCGImagePropertyOrientation), Some(5..=8)) {
            std::mem::swap(&mut w, &mut h)
        }
        let yes = CFBoolean::new(true);
        let max = CFNumber::new_i32(MAX_EDGE as i32);
        let options = CFDictionary::<CFString, CFType>::from_slices(
            &[
                kCGImageSourceCreateThumbnailFromImageAlways,
                kCGImageSourceCreateThumbnailWithTransform,
                kCGImageSourceThumbnailMaxPixelSize,
            ],
            &[yes, yes, &max],
        );
        let bitmap = source
            .thumbnail_at_index(0, Some(options.as_opaque()))
            .ok_or("ImageIO could not decode this image")?;
        (bitmap, w, h)
    };
    let width = CGImage::width(Some(&bitmap));
    let height = CGImage::height(Some(&bitmap));
    if width == 0 || height == 0 || width.max(height) > MAX_EDGE as usize {
        return Err("Invalid preview dimensions".into());
    }
    if original_width <= 0 {
        original_width = width as i32
    }
    if original_height <= 0 {
        original_height = height as i32
    }
    let mut rgba = vec![0; 4 * width * height];
    // SAFETY: storage is bounded above, initialized, and exclusively borrowed until
    // the bitmap context is dropped. Big-endian premultiplied-last gives RGBA bytes.
    unsafe {
        let space =
            CGColorSpace::with_name(Some(kCGColorSpaceSRGB)).ok_or("Missing sRGB color space")?;
        let context = CGBitmapContextCreate(
            rgba.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0,
        )
        .ok_or("Cannot prepare preview")?;
        CGContext::draw_image(
            Some(&context),
            CGRect::new(
                CGPoint::new(0., 0.),
                CGSize::new(width as f64, height as f64),
            ),
            Some(&bitmap),
        );
    }
    Ok(ImagePreview {
        rgba,
        width: width as u32,
        height: height as u32,
        original_width: original_width as u32,
        original_height: original_height as u32,
        ..Default::default()
    })
}

#[cfg(not(target_os = "macos"))]
fn raster(_bytes: &[u8]) -> Result<ImagePreview, String> {
    Err("A Mac host is required for this format".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_bad_images_and_oversize_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty.png");
        let file = fs::File::create(&path).unwrap();
        let name = path.to_str().unwrap();
        assert!(preview(name).is_err());
        file.set_len(MAX_INPUT + 1).unwrap();
        assert!(preview(name).unwrap_err().contains("limit"));
        assert!(list(name).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn image_io_preserves_rows_and_alpha() {
        use resvg::tiny_skia::{Color, Pixmap};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.PNG");
        let mut pixels = Pixmap::new(3, 2).unwrap();
        pixels.fill(Color::from_rgba8(0, 0, 255, 255));
        pixels.pixels_mut()[0] = Color::from_rgba8(255, 0, 0, 128)
            .premultiply()
            .to_color_u8();
        pixels.save_png(&path).unwrap();
        let image = preview(path.to_str().unwrap()).unwrap();
        assert_eq!((image.width, image.height), (3, 2));
        assert_eq!((image.original_width, image.original_height), (3, 2));
        assert_eq!(image.rgba[..4], [255, 0, 0, 128]);
        assert_eq!(image.rgba[12..16], [0, 0, 255, 255]);
    }
}
