use super::{consts::*, Stage};
use image::{
    imageops::{self, FilterType::Nearest},
    ImageError, ImageResult, RgbImage, RgbaImage,
};
use std::{io::Error, sync::LazyLock};

fn icon(bytes: &[u8], size: u32) -> ImageResult<RgbaImage> {
    Ok(image::load_from_memory(bytes)?
        .resize_exact(size, size, Nearest)
        .into_rgba8())
}
// These native 16x16 textures have different transparent margins. Strip
// those margins before centering, and preserve every texel as an 8x8 block.
fn inventory_icon(bytes: &[u8]) -> ImageResult<RgbaImage> {
    let source = image::load_from_memory(bytes)?.into_rgba8();
    let (mut left, mut top) = source.dimensions();
    let (mut right, mut bottom) = (0, 0);
    for (x, y, pixel) in source.enumerate_pixels() {
        if pixel[3] != 0 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    if right <= left || bottom <= top || source.dimensions() != (SPRITE_SIZE, SPRITE_SIZE) {
        return Err(ImageError::IoError(Error::other(
            "Expected a nonempty 16x16 inventory texture",
        )));
    }
    let (w, h) = (right - left, bottom - top);
    let cropped = imageops::crop_imm(&source, left, top, w, h);
    Ok(imageops::resize(
        &*cropped,
        w * SPRITE_SCALE,
        h * SPRITE_SCALE,
        Nearest,
    ))
}

static ITEMS: LazyLock<ImageResult<[RgbaImage; 2]>> = LazyLock::new(|| {
    Ok([
        inventory_icon(include_bytes!("../../assets/items/blaze_rod.png"))?,
        inventory_icon(include_bytes!("../../assets/items/ender_pearl.png"))?,
    ])
});

pub(super) fn items() -> ImageResult<&'static [RgbaImage; 2]> {
    ITEMS
        .as_ref()
        .map_err(|e| ImageError::IoError(Error::other(e.to_string())))
}

pub(super) fn badge(im: &mut RgbImage, stage: Stage) -> ImageResult<()> {
    let bytes: &[u8] = match stage {
        Stage::Bastion => include_bytes!("../../assets/splits/bastion.png"),
        Stage::Fortress => include_bytes!("../../assets/splits/fortress.png"),
        Stage::Portal => include_bytes!("../../assets/splits/portal.png"),
        Stage::Stronghold => include_bytes!("../../assets/splits/sh.png"),
        Stage::End => include_bytes!("../../assets/splits/end.png"),
        Stage::Finish => include_bytes!("../../assets/splits/credits.png"),
    };
    overlay(
        im,
        &icon(bytes, BADGE_SIZE)?,
        BADGE_X,
        (SIZE.1 - BADGE_SIZE) / 2,
    );
    Ok(())
}
pub(super) fn overlay(im: &mut RgbImage, sprite: &RgbaImage, x: u32, y: u32) {
    for (dx, dy, p) in sprite.enumerate_pixels() {
        let a = p[3] as u32;
        let dst = im.get_pixel_mut(x + dx, y + dy);
        for (d, s) in dst.0.iter_mut().zip(p.0) {
            *d = ((*d as u32 * (255 - a) + s as u32 * a) / 255) as u8;
        }
    }
}
