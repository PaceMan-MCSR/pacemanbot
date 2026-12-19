//! Deterministic rendering only. Eligibility, URLs and pings belong to the dispatcher.
mod art;
use ab_glyph::{point, Font, FontRef, ScaleFont};
use image::{
    codecs::png::{CompressionType, FilterType, PngEncoder},
    imageops, ColorType, ImageEncoder, Rgb, RgbImage,
};
use std::sync::LazyLock;

pub const SIZE: (u32, u32) = (1200, 240);
static BOLD: LazyLock<FontRef> = LazyLock::new(|| {
    FontRef::try_from_slice(include_bytes!("../../assets/fonts/MinecraftBold.otf")).unwrap()
});
static REGULAR: LazyLock<FontRef> = LazyLock::new(|| {
    FontRef::try_from_slice(include_bytes!("../../assets/fonts/MinecraftRegular.otf")).unwrap()
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Nether,
    Bastion,
    Fortress,
    Portal,
    Tower,
    Stronghold,
    End,
    Finish,
}
impl Stage {
    pub fn from_label(label: &str) -> Option<Self> {
        [
            Self::Nether,
            Self::Bastion,
            Self::Fortress,
            Self::Portal,
            Self::Tower,
            Self::Stronghold,
            Self::End,
            Self::Finish,
        ]
        .into_iter()
        .find(|stage| stage.label() == label)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Nether => "Enter Nether",
            Self::Bastion => "Enter Bastion",
            Self::Fortress => "Enter Fortress",
            Self::Portal => "First Portal",
            Self::Tower => "Tower Start",
            Self::Stronghold => "Enter Stronghold",
            Self::End => "Enter End",
            Self::Finish => "Finish",
        }
    }
    pub fn colors(self) -> (u32, u32) {
        match self {
            Self::Nether => (0x401D29, 0xFF6178),
            Self::Bastion => (0x392714, 0xF5A62D),
            Self::Fortress => (0x3D211D, 0xFF784A),
            Self::Portal => (0x14294B, 0x599FFF),
            Self::Tower => (0x10333D, 0x40D6EB),
            Self::Stronghold => (0x123528, 0x52DF97),
            Self::End => (0x2D1E49, 0xB788FF),
            Self::Finish => (0x393313, 0xFFE365),
        }
    }
}

pub struct Card<'a> {
    pub stage: Stage,
    pub time: &'a str,
    pub player: &'a str,
    pub items: Option<(&'a str, &'a str)>,
    pub bastionless: bool,
    pub head: Option<&'a RgbImage>,
}

fn rgb(n: u32) -> Rgb<u8> {
    Rgb([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}
fn rect(im: &mut RgbImage, x: u32, y: u32, w: u32, h: u32, color: u32) {
    let c = rgb(color);
    for row in y..y + h {
        for col in x..x + w {
            im.put_pixel(col, row, c)
        }
    }
}

fn width(font: &FontRef, size: f32, s: &str) -> f32 {
    let scaled = font.as_scaled(size);
    s.chars().map(|c| scaled.h_advance(font.glyph_id(c))).sum()
}

// Keep text within its column, including double-digit times and long names.
fn text(
    im: &mut RgbImage,
    font: &FontRef,
    s: &str,
    origin: (u32, u32),
    size: f32,
    max: u32,
    color: u32,
) {
    let size = size * (max as f32 / width(font, size, s)).min(1.0);
    let scaled = font.as_scaled(size);
    let mut x = origin.0 as f32;
    for ch in s.chars() {
        let id = font.glyph_id(ch);
        let glyph = id.with_scale_and_position(size, point(x, origin.1 as f32));
        x += scaled.h_advance(id);
        if let Some(outline) = font.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            outline.draw(|dx, dy, a| {
                let x = (bounds.min.x as i32 + dx as i32) as u32;
                let y = (bounds.min.y as i32 + dy as i32) as u32;
                if let Some(p) = im.get_pixel_mut_checked(x, y) {
                    for (dst, src) in p.0.iter_mut().zip(rgb(color).0) {
                        *dst = (*dst as f32 * (1. - a) + src as f32 * a).round() as u8;
                    }
                }
            });
        }
    }
}

// Minecraft menu text uses one hard-edged shadow pixel per seven cap pixels.
// Draw the entire shadow first so adjacent glyphs never darken one another.
fn menu_text(im: &mut RgbImage, font: &FontRef, s: &str, origin: (u32, u32), size: f32, max: u32) {
    shadow_text(im, font, s, origin, size, max, 0xffffff);
}

fn shadow_text(
    im: &mut RgbImage,
    font: &FontRef,
    s: &str,
    origin: (u32, u32),
    size: f32,
    max: u32,
    color: u32,
) {
    let fitted = size * (max as f32 / width(font, size, s)).min(1.0);
    let offset = (fitted / 10.).round().max(1.) as u32;
    text(
        im,
        font,
        s,
        (origin.0 + offset, origin.1 + offset),
        fitted,
        max,
        // One quarter of each foreground channel, like Minecraft menu text.
        (color >> 2) & 0x3f3f3f,
    );
    text(im, font, s, origin, fitted, max, color);
}

impl Card<'_> {
    pub fn png(&self) -> image::ImageResult<Vec<u8>> {
        let (bg, accent) = self.stage.colors();
        let mut im = RgbImage::from_pixel(SIZE.0, SIZE.1, rgb(bg));
        rect(&mut im, 0, 0, 14, 240, accent);
        let start = if let Some(head) = self.head {
            let head = imageops::resize(head, 168, 168, imageops::FilterType::Nearest);
            imageops::replace(&mut im, &head, 48, 36);
            250
        } else {
            48
        };
        let slots = self.items.filter(|_| self.stage != Stage::Finish);
        let end = if slots.is_some() { 830 } else { 930 };
        // Give the split its own line. The longest label fits even with a
        // face and both inventory slots, regardless of the number of digits.
        let baseline = if self.bastionless { 84 } else { 106 };
        let time_width = width(&BOLD, 80., self.time).ceil().min(222.) as u32;
        menu_text(&mut im, &BOLD, self.time, (start, baseline), 80., 222);
        let name_x = start + time_width + 32;
        menu_text(
            &mut im,
            &REGULAR,
            self.player,
            (name_x, baseline),
            60.,
            end - name_x,
        );
        let split_y = if self.bastionless { 149 } else { 183 };
        menu_text(
            &mut im,
            &REGULAR,
            self.stage.label(),
            (start, split_y),
            60.,
            end - start,
        );
        if self.bastionless {
            text(
                &mut im,
                &REGULAR,
                "Bastionless",
                (start, 206),
                40.,
                end - start,
                accent,
            );
        }
        if let Some((rods, pearls)) = slots {
            let [rod, pearl] = art::items()?;
            for (x, amount, sprite) in [(860, rods, rod), (1022, pearls, pearl)] {
                const SLOT: u32 = 144;
                rect(&mut im, x, 22, SLOT, SLOT, 0x74747d);
                rect(&mut im, x + 5, 27, SLOT - 10, SLOT - 10, 0x14151b);
                art::overlay(
                    &mut im,
                    sprite,
                    x + (SLOT - sprite.width()) / 2,
                    22 + (SLOT - sprite.height()) / 2,
                );
                let start = x + 130 - width(&REGULAR, 58., amount).ceil().min(121.) as u32;
                menu_text(&mut im, &REGULAR, amount, (start, 151), 58., 121);
            }
            let label_width = width(&REGULAR, 40., "Estimated").ceil().min(285.) as u32;
            shadow_text(
                &mut im,
                &REGULAR,
                "Estimated",
                (1013 - label_width / 2, 216),
                40.,
                285,
                0xc7c8d0,
            );
        } else {
            art::badge(&mut im, self.stage)?;
        }
        let mut png = Vec::new();
        PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Sub)
            .write_image(im.as_raw(), SIZE.0, SIZE.1, ColorType::Rgb8)?;
        Ok(png)
    }
}
