use image::{Rgb, RgbImage};
use pacemanbot::render::{
    Card,
    Stage::{self, *},
    SIZE,
};

fn card(stage: Stage) -> Card<'static> {
    Card {
        stage,
        time: "12:34",
        player: "Long_Name_123456",
        items: None,
        bastionless: false,
        head: None,
    }
}
fn pixels(c: &Card) -> RgbImage {
    image::load_from_memory(&c.png().unwrap())
        .unwrap()
        .into_rgb8()
}
fn rgb(n: u32) -> Rgb<u8> {
    Rgb([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}
#[test]
fn every_stage_has_a_fixed_canvas_and_accent() {
    for stage in [Bastion, Fortress, Portal, Stronghold, End, Finish] {
        assert_eq!(Stage::from_label(stage.label()), Some(stage));
        let img = pixels(&card(stage));
        assert_eq!(img.dimensions(), SIZE);
        assert!((0..14).all(|x| img[(x, 0)] == rgb(stage.accent())));
        assert!((14..1200).any(|x| img[(x, 0)] != img[(14, 0)]));
        assert_eq!(img[(977, 27)], rgb(0x74747d));
        assert_eq!(img[(982, 32)], rgb(0x14151b));
        let blank = (990..1150).all(|x| (40..200).all(|y| img[(x, y)] == rgb(0x14151b)));
        assert!(!blank, "missing icon for {stage:?}");
    }
    assert_eq!(Stage::from_label("unexpected"), None);
}
#[test]
fn item_digits_stay_in_their_slots() {
    let mut c = card(Stronghold);
    c.bastionless = true;
    c.items = Some(("1+", "4"));
    let a = pixels(&c);
    c.items = Some(("12", "16"));
    let b = pixels(&c);
    assert_ne!(a, b);
    for (x, y, p) in a.enumerate_pixels() {
        if x < 860 || y > 166 {
            assert_eq!(*p, b[(x, y)]);
        }
    }
}
#[test]
fn finish_never_shows_fake_zero_counts() {
    let mut c = card(Finish);
    let plain = c.png().unwrap();
    c.items = Some(("0", "0"));
    assert_eq!(plain, c.png().unwrap());
}
#[test]
fn supplied_square_is_preserved() {
    // Use an existing square asset as a local fixture. Never fetch a player's skin in tests.
    let fixture = image::load_from_memory(include_bytes!("../assets/splits/sh.png"))
        .unwrap()
        .into_rgb8();
    let c = Card {
        head: Some(&fixture),
        ..card(Stronghold)
    };
    let img = pixels(&c);
    assert_eq!(img[(48, 36)], fixture[(0, 0)]);
    assert_eq!(
        img[(215, 203)],
        fixture[(fixture.width() - 1, fixture.height() - 1)]
    );
}

#[test]
fn inventory_sprites_are_centered_and_counts_have_menu_shadows() {
    let mut c = card(Stronghold);
    c.items = Some(("", ""));
    let plain = pixels(&c);
    c.items = Some(("7", "11"));
    let numbered = pixels(&c);
    for x in [860, 1022] {
        let mut min = [144, 144];
        let mut max = [0, 0];
        let mut shadow = false;
        let mut white = false;
        for dx in 5..139 {
            for dy in 5..139 {
                let pos = (x + dx, 22 + dy);
                let before = plain[pos];
                let after = numbered[pos];
                if before != rgb(0x14151b) {
                    min = [min[0].min(dx), min[1].min(dy)];
                    max = [max[0].max(dx), max[1].max(dy)];
                }
                shadow |= after == rgb(0x3f3f3f) && before != after;
                white |= after == rgb(0xffffff) && before != after;
            }
        }
        assert!(shadow && white);
        assert_eq!([min[0] + max[0], min[1] + max[1]], [143, 143]);
    }
}

#[test]
fn inventory_uses_whole_pixel_blocks_and_dim_label_shadow() {
    let mut c = card(Stronghold);
    c.items = Some(("", ""));
    let img = pixels(&c);
    for (x, y, side) in [(876, 38, 112), (1042, 42, 104)] {
        for dx in 0..side {
            for dy in 0..side {
                assert_eq!(img[(x + dx, y + dy)], img[(x + dx / 8 * 8, y + dy / 8 * 8)]);
            }
        }
    }
    let label = image::imageops::crop_imm(&img, 860, 170, 306, 70).to_image();
    assert!(label.pixels().any(|p| *p == rgb(0x313234)));
    assert!(label.pixels().any(|p| *p == rgb(0xc7c8d0)));
}

#[test]
fn stronghold_keeps_its_own_line_and_menu_shadow() {
    let face = image::load_from_memory(include_bytes!("../assets/splits/sh.png"))
        .unwrap()
        .into_rgb8();
    let short = Card {
        head: Some(&face),
        time: "7:02",
        player: "Feinberg",
        items: Some(("7", "11")),
        ..card(Stronghold)
    };
    let a = pixels(&short);
    let b = pixels(&Card {
        time: "12:34",
        player: "Long_Name_123456",
        ..short
    });
    let mut white = 0;
    let mut gray = 0;
    for y in 128..210 {
        for x in 250..850 {
            let p = a[(x, y)];
            assert_eq!(p, b[(x, y)]);
            if p == rgb(0xffffff) {
                white += 1;
            }
            if p == rgb(0x3f3f3f) {
                gray += 1;
                assert_eq!(a[(x - 6, y - 6)], rgb(0xffffff));
            }
        }
    }
    assert!(white > 0 && gray > 0);
}

#[test]
fn shaded_blocks_preserve_square_pixels_and_stage_brightness() {
    for (stage, texture, brightness) in [
        (
            Portal,
            include_bytes!("../assets/backgrounds/nether_portal.png").as_slice(),
            80u16,
        ),
        (
            Stronghold,
            include_bytes!("../assets/backgrounds/mossy_stone_bricks.png").as_slice(),
            88,
        ),
        (
            End,
            include_bytes!("../assets/backgrounds/end_stone.png").as_slice(),
            50,
        ),
    ] {
        let source = image::load_from_memory(texture).unwrap().into_rgb8();
        let img = pixels(&card(stage));
        // First visible row is cropped by one texel. The top strip has no text.
        for x in 14..88 {
            let mut expected = *source.get_pixel((x + 40) / 8, 1);
            for channel in &mut expected.0 {
                *channel = ((u16::from(*channel) * brightness + 50) / 100) as u8;
            }
            for y in 0..8 {
                assert_eq!(img[(x, y)], expected, "{stage:?} at {x}/{y}");
            }
        }
    }
}

#[test]
fn fortress_alternates_regular_and_cracked_bricks_in_both_rows() {
    let img = pixels(&card(Fortress));
    let regular =
        image::load_from_memory(include_bytes!("../assets/backgrounds/nether_bricks.png"))
            .unwrap()
            .into_rgb8();
    let cracked = image::load_from_memory(include_bytes!(
        "../assets/backgrounds/cracked_nether_bricks.png"
    ))
    .unwrap()
    .into_rgb8();
    for x in 88..344 {
        let (top, bottom) = if x < 216 {
            (&cracked, &regular)
        } else {
            (&regular, &cracked)
        };
        let u = (x - 88) % 128 / 8;
        assert_eq!(img[(x, 0)], top[(u, 1)]);
        assert_eq!(img[(x, 239)], bottom[(u, 14)]);
    }
}
