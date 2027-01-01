//! Build each stage once. Each card draws on its own copy of the cached pixels.
use super::{Stage, SIZE};
use image::{ImageError, ImageResult, RgbImage};
use std::{io::Error, sync::LazyLock};

type Background = LazyLock<ImageResult<RgbImage>>;

static BASTION: Background = LazyLock::new(|| {
    tiled(
        include_bytes!("../../assets/backgrounds/gilded_blackstone.png"),
        Some(include_bytes!("../../assets/backgrounds/blackstone.png")),
        120,
        0,
    )
});
static FORTRESS: Background = LazyLock::new(|| {
    tiled(
        include_bytes!("../../assets/backgrounds/nether_bricks.png"),
        Some(include_bytes!(
            "../../assets/backgrounds/cracked_nether_bricks.png"
        )),
        128,
        0,
    )
});
static PORTAL: Background = LazyLock::new(|| {
    tiled(
        include_bytes!("../../assets/backgrounds/nether_portal.png"),
        None,
        128,
        20,
    )
});
static STRONGHOLD: Background = LazyLock::new(|| {
    tiled(
        include_bytes!("../../assets/backgrounds/mossy_stone_bricks.png"),
        Some(include_bytes!("../../assets/backgrounds/stone_bricks.png")),
        128,
        12,
    )
});
static END: Background = LazyLock::new(|| {
    tiled(
        include_bytes!("../../assets/backgrounds/end_stone.png"),
        None,
        128,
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
    let img = image::load_from_memory(bytes)?.into_rgb8();
    // Animated textures store their 16x16 frames vertically. Sample the first.
    if img.width() != 16 || img.height() < 16 {
        return Err(ImageError::IoError(Error::other(
            "Invalid block texture size",
        )));
    }
    Ok(img)
}

fn tiled(
    primary: &[u8],
    alternate: Option<&[u8]>,
    side: u32,
    shade_percent: u16,
) -> ImageResult<RgbImage> {
    let first = block(primary)?;
    let second = alternate.map(block).transpose()?;
    // Center ten columns and two rows. Crop the edges of 128px tiles
    // to keep their texels exactly 8px square. Bastion fills the canvas.
    let dx = (10 * side - SIZE.0) / 2;
    let dy = (2 * side - SIZE.1) / 2;
    let sample = |pos: u32| (pos % side * 16 + 8) / side;
    Ok(RgbImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        let (x, y) = (x + dx, y + dy);
        let tile = if (x / side + y / side).is_multiple_of(2) {
            &first
        } else {
            second.as_ref().unwrap_or(&first)
        };
        let mut pixel = *tile.get_pixel(sample(x), sample(y));
        for channel in &mut pixel.0 {
            *channel = ((u16::from(*channel) * (100 - shade_percent) + 50) / 100) as u8;
        }
        pixel
    }))
}

pub(super) fn canvas(stage: Stage) -> ImageResult<RgbImage> {
    let background = match stage {
        Stage::Bastion => &BASTION,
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
