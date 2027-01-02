//! Cache a clean canvas per split. Each notification gets its own copy.
use super::{Stage, SIZE};
use image::{ImageError, ImageResult, RgbImage};
use std::{io::Error, sync::LazyLock};

type Background = LazyLock<ImageResult<RgbImage>>;
static NETHER: Background = LazyLock::new(|| {
    tiled(
        include_bytes!("../../assets/backgrounds/netherrack.png"),
        None,
        10,
    )
});
static FORTRESS: Background = LazyLock::new(|| {
    tiled(
        include_bytes!("../../assets/backgrounds/nether_bricks.png"),
        None,
        0,
    )
});
static PORTAL: Background = LazyLock::new(|| {
    tiled(
        include_bytes!("../../assets/backgrounds/nether_portal.png"),
        None,
        20,
    )
});
static STRONGHOLD: Background = LazyLock::new(|| {
    tiled(
        include_bytes!("../../assets/backgrounds/mossy_stone_bricks.png"),
        Some(include_bytes!("../../assets/backgrounds/stone_bricks.png")),
        12,
    )
});
static END: Background = LazyLock::new(|| {
    tiled(
        include_bytes!("../../assets/backgrounds/end_stone.png"),
        None,
        50,
    )
});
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
    // Nether Portal stores animation frames vertically. Use the first frame.
    if image.width() != 16 || image.height() < 16 {
        return Err(ImageError::IoError(Error::other(
            "Invalid block texture size",
        )));
    }
    Ok(image)
}

fn tiled(bytes: &[u8], alternate: Option<&[u8]>, shade: u16) -> ImageResult<RgbImage> {
    let first = block(bytes)?;
    let second = alternate.map(block).transpose()?;
    // Center ten columns and two rows, keeping each texture pixel 8px square.
    let dx = (10 * 128 - SIZE.0) / 2;
    let dy = (2 * 128 - SIZE.1) / 2;
    Ok(RgbImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        let (u, v) = ((x + dx) / 8, (y + dy) / 8);
        let tile = if (u / 16 + v / 16).is_multiple_of(2) {
            &first
        } else {
            second.as_ref().unwrap_or(&first)
        };
        let mut pixel = *tile.get_pixel(u % 16, v % 16);
        for c in &mut pixel.0 {
            *c = ((u16::from(*c) * (100 - shade) + 50) / 100) as u8;
        }
        pixel
    }))
}

pub(super) fn canvas(stage: Stage) -> ImageResult<RgbImage> {
    let background = match stage {
        Stage::Nether => &NETHER,
        Stage::Fortress => &FORTRESS,
        Stage::Portal => &PORTAL,
        Stage::Stronghold => &STRONGHOLD,
        Stage::End => &END,
        Stage::Finish => &FINISH,
    };
    background
        .as_ref()
        .cloned()
        .map_err(|e| ImageError::IoError(Error::other(e.to_string())))
}
