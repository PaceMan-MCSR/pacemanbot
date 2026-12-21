use super::{consts::*, Stage};
use image::{imageops::FilterType::Nearest, ImageResult, RgbImage, RgbaImage};

fn icon(bytes: &[u8], size: u32) -> ImageResult<RgbaImage> {
    Ok(image::load_from_memory(bytes)?
        .resize_exact(size, size, Nearest)
        .into_rgba8())
}
pub(super) fn badge(im: &mut RgbImage, stage: Stage) -> ImageResult<()> {
    let bytes: &[u8] = match stage {
        Stage::Nether => include_bytes!("../../assets/splits/nether.png"),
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
