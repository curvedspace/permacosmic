// SPDX-License-Identifier: MPL-2.0

//! Preparing photos for storage in the database.

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::io::Cursor;
use std::path::Path;

/// Longest edge, in pixels, of a stored photo.
const MAX_EDGE: u32 = 1600;

/// Longest edge, in pixels, of a thumbnail.
const THUMBNAIL_EDGE: u32 = 320;

/// JPEG quality of stored photos.
const JPEG_QUALITY: u8 = 85;

/// Reads an image file and converts it to a JPEG suitable for storing.
pub fn load(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|why| why.to_string())?;
    prepare(&bytes)
}

/// Decodes an image, applies its EXIF orientation, shrinks it so its longest edge is
/// at most [`MAX_EDGE`] pixels and re-encodes it as JPEG.
pub fn prepare(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|why| why.to_string())?
        .into_decoder()
        .map_err(|why| why.to_string())?;
    let orientation = decoder.orientation().map_err(|why| why.to_string())?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|why| why.to_string())?;
    image.apply_orientation(orientation);

    if image.width() > MAX_EDGE || image.height() > MAX_EDGE {
        image = image.resize(MAX_EDGE, MAX_EDGE, FilterType::Lanczos3);
    }
    encode(&image)
}

/// Makes a small JPEG preview of a photo prepared with [`prepare`].
pub fn thumbnail(jpeg: &[u8]) -> Result<Vec<u8>, String> {
    let image = image::load_from_memory(jpeg).map_err(|why| why.to_string())?;
    encode(&image.thumbnail(THUMBNAIL_EDGE, THUMBNAIL_EDGE))
}

fn encode(image: &DynamicImage) -> Result<Vec<u8>, String> {
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
        .encode_image(&image.to_rgb8())
        .map_err(|why| why.to_string())?;
    Ok(jpeg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, RgbaImage};

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        RgbaImage::new(width, height)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn large_images_are_shrunk_to_jpeg() {
        let jpeg = prepare(&png(3200, 800)).unwrap();
        let image = image::load_from_memory_with_format(&jpeg, ImageFormat::Jpeg).unwrap();
        assert_eq!((image.width(), image.height()), (1600, 400));
    }

    #[test]
    fn small_images_keep_their_size() {
        let jpeg = prepare(&png(300, 200)).unwrap();
        let image = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((image.width(), image.height()), (300, 200));
    }

    #[test]
    fn thumbnails_are_small() {
        let jpeg = prepare(&png(1600, 1200)).unwrap();
        let thumb = image::load_from_memory(&thumbnail(&jpeg).unwrap()).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (320, 240));
    }

    #[test]
    fn non_images_are_rejected() {
        assert!(prepare(b"not an image").is_err());
    }
}
