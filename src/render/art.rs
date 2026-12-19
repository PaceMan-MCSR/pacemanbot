use super::{imageops, LazyLock, RgbImage, Stage};
use image::RgbaImage;

fn icon(bytes: &[u8], size: u32) -> image::ImageResult<RgbaImage> {
    Ok(image::load_from_memory(bytes)?
        .resize_exact(size, size, imageops::FilterType::Nearest)
        .into_rgba8())
}
// These native 16x16 textures have different transparent margins. Strip
// those margins before centering, and preserve every texel as an 8x8 block.
fn inventory_icon(bytes: &[u8]) -> image::ImageResult<RgbaImage> {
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
    if right <= left || bottom <= top || source.dimensions() != (16, 16) {
        return Err(image::ImageError::IoError(std::io::Error::other(
            "Expected a nonempty 16x16 inventory texture",
        )));
    }
    let (w, h) = (right - left, bottom - top);
    let cropped = imageops::crop_imm(&source, left, top, w, h);
    Ok(imageops::resize(
        &*cropped,
        w * 8,
        h * 8,
        imageops::FilterType::Nearest,
    ))
}

static ITEMS: LazyLock<image::ImageResult<[RgbaImage; 2]>> = LazyLock::new(|| {
    Ok([
        inventory_icon(include_bytes!("../../assets/items/blaze_rod.png"))?,
        inventory_icon(include_bytes!("../../assets/items/ender_pearl.png"))?,
    ])
});

pub(super) fn items() -> image::ImageResult<&'static [RgbaImage; 2]> {
    ITEMS
        .as_ref()
        .map_err(|e| image::ImageError::IoError(std::io::Error::other(e.to_string())))
}

pub(super) fn badge(im: &mut RgbImage, stage: Stage) -> image::ImageResult<()> {
    let bytes: &[u8] = match stage {
        Stage::Nether => include_bytes!("../../assets/splits/nether.png"),
        Stage::Bastion => include_bytes!("../../assets/splits/bastion.png"),
        Stage::Fortress => include_bytes!("../../assets/splits/fortress.png"),
        Stage::Portal => include_bytes!("../../assets/splits/portal.png"),
        Stage::Stronghold => include_bytes!("../../assets/splits/sh.png"),
        Stage::End => include_bytes!("../../assets/splits/end.png"),
        Stage::Finish => include_bytes!("../../assets/splits/credits.png"),
        // The 1.7 bot uses its portal emoji for Tower Start.
        Stage::Tower => include_bytes!("../../assets/splits/tower.png"),
    };
    overlay(im, &icon(bytes, 160)?, 990, 40);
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
