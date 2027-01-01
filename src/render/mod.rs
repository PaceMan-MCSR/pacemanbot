//! Deterministic rendering only. Eligibility, URLs and pings belong to the dispatcher.
mod art;
mod background;
mod consts;
use ab_glyph::{point, Font, FontRef, ScaleFont};
use consts::*;
pub use consts::{HEAD_SIZE, SIZE};
use image::{
    codecs::png::{CompressionType, FilterType, PngEncoder},
    imageops::{self, FilterType::Nearest},
    ColorType, ImageEncoder, ImageResult, Rgb, RgbImage,
};
use std::sync::LazyLock;

static BOLD: LazyLock<FontRef> = LazyLock::new(|| {
    FontRef::try_from_slice(include_bytes!("../../assets/fonts/MinecraftBold.otf")).unwrap()
});
static REGULAR: LazyLock<FontRef> = LazyLock::new(|| {
    FontRef::try_from_slice(include_bytes!("../../assets/fonts/MinecraftRegular.otf")).unwrap()
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Nether,
    Fortress,
    Portal,
    Stronghold,
    End,
    Finish,
}
impl Stage {
    pub fn from_label(label: &str) -> Option<Self> {
        [
            Self::Nether,
            Self::Fortress,
            Self::Portal,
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
            Self::Fortress => "Enter Fortress",
            Self::Portal => "First Portal",
            Self::Stronghold => "Enter Stronghold",
            Self::End => "Enter End",
            Self::Finish => "Finish",
        }
    }
    pub fn accent(self) -> u32 {
        match self {
            Self::Nether => NETHER,
            Self::Fortress => FORTRESS,
            Self::Portal => PORTAL,
            Self::Stronghold => STRONGHOLD,
            Self::End => END,
            Self::Finish => FINISH,
        }
    }
}

pub struct Card<'a> {
    pub stage: Stage,
    pub time: &'a str,
    pub player: &'a str,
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
    shadow_text(im, font, s, origin, size, max, TEXT_COLOR);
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
    let offset = (fitted / SHADOW_DIVISOR).round().max(1.) as u32;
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
    /// Spell out the duration so assistive technology reads elapsed time, not a clock.
    pub fn description(&self) -> String {
        let duration = self
            .time
            .split_once(':')
            .and_then(|(m, s)| {
                let minutes = m.parse::<u64>().ok()?;
                let seconds = s.parse::<u64>().ok()?;
                let minute_unit = if minutes == 1 { "minute" } else { "minutes" };
                let second_unit = if seconds == 1 { "second" } else { "seconds" };
                Some(format!("{minutes} {minute_unit} {seconds} {second_unit}"))
            })
            .unwrap_or_else(|| self.time.to_owned());
        let description = format!("{}. {} in {duration}.", self.player, self.stage.label());
        description
    }

    pub fn png(&self) -> ImageResult<Vec<u8>> {
        let accent = self.stage.accent();
        let mut im = background::canvas(self.stage)?;
        rect(&mut im, 0, 0, ACCENT_WIDTH, SIZE.1, accent);
        let start = if let Some(head) = self.head {
            let head = imageops::resize(head, HEAD_SIZE, HEAD_SIZE, Nearest);
            imageops::replace(
                &mut im,
                &head,
                LEFT_PADDING.into(),
                ((SIZE.1 - HEAD_SIZE) / 2).into(),
            );
            LEFT_PADDING + HEAD_SIZE + HEAD_GAP
        } else {
            LEFT_PADDING
        };
        let time_width = width(&BOLD, TIME_FONT, self.time)
            .ceil()
            .min(TIME_MAX_WIDTH as f32) as u32;
        menu_text(
            &mut im,
            &BOLD,
            self.time,
            (start, TITLE_BASELINE),
            TIME_FONT,
            TIME_MAX_WIDTH,
        );
        let name_x = start + time_width + TIME_GAP;
        menu_text(
            &mut im,
            &REGULAR,
            self.player,
            (name_x, TITLE_BASELINE),
            BODY_FONT,
            BADGE_TEXT_END - name_x,
        );
        menu_text(
            &mut im,
            &BOLD,
            self.stage.label(),
            (start, SPLIT_BASELINE),
            BODY_FONT,
            BADGE_TEXT_END - start,
        );
        let inset = BORDER + BADGE_PADDING;
        let side = BADGE_SIZE + 2 * inset;
        let x = BADGE_X - inset;
        let y = (SIZE.1 - side) / 2;
        rect(&mut im, x, y, side, side, EDGE);
        let inside = side - 2 * BORDER;
        rect(&mut im, x + BORDER, y + BORDER, inside, inside, FILL);
        art::badge(&mut im, self.stage)?;
        let mut png = Vec::new();
        PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Sub)
            .write_image(im.as_raw(), SIZE.0, SIZE.1, ColorType::Rgb8)?;
        Ok(png)
    }
}
