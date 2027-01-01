//! Cache a clean canvas per split. Each notification gets its own copy.
use super::{Stage, SIZE};
use image::{ImageError, ImageResult, RgbImage};
use std::{io::Error, sync::LazyLock};

type Background = LazyLock<ImageResult<RgbImage>>;
static TOWER: Background =
    LazyLock::new(|| tiled(include_bytes!("../../assets/backgrounds/oak_leaves.png"), 0));
static END: Background =
    LazyLock::new(|| tiled(include_bytes!("../../assets/backgrounds/end_stone.png"), 50));
static FINISH: Background = LazyLock::new(|| {
    let frame = image::load_from_memory(include_bytes!("../../assets/backgrounds/end_portal.png"))?
        .into_rgb8();
    if frame.dimensions() != SIZE {
        return Err(ImageError::IoError(Error::other(
            "Invalid End Portal frame size",
        )));
    }
    Ok(frame)
});

fn block(bytes: &[u8]) -> ImageResult<RgbImage> {
    let image = image::load_from_memory(bytes)?.into_rgb8();

    if image.width() != 16 || image.height() != 16 {
        return Err(ImageError::IoError(Error::other(
            "Invalid block texture size",
        )));
    }
    Ok(image)
}

fn tiled(bytes: &[u8], shade: u16) -> ImageResult<RgbImage> {
    let first = block(bytes)?;

    // Center ten columns and two rows, keeping each texture pixel 8px square.
    let dx = (10 * 128 - SIZE.0) / 2;
    let dy = (2 * 128 - SIZE.1) / 2;
    Ok(RgbImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        let (u, v) = ((x + dx) / 8, (y + dy) / 8);

        let mut pixel = *first.get_pixel(u % 16, v % 16);
        for c in &mut pixel.0 {
            *c = ((u16::from(*c) * (100 - shade) + 50) / 100) as u8;
        }
        pixel
    }))
}

pub(super) fn canvas(stage: Stage) -> ImageResult<RgbImage> {
    let background = match stage {
        Stage::Tower => &TOWER,
        Stage::End => &END,
        Stage::Finish => &FINISH,
    };
    background
        .as_ref()
        .cloned()
        .map_err(|e| ImageError::IoError(Error::other(e.to_string())))
}
