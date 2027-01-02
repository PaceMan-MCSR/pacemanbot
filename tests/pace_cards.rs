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
    for stage in [Nether, Fortress, Portal, Stronghold, End, Finish] {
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
fn stronghold_keeps_its_own_line_and_menu_shadow() {
    let face = image::load_from_memory(include_bytes!("../assets/splits/sh.png"))
        .unwrap()
        .into_rgb8();
    let short = Card {
        head: Some(&face),
        time: "7:02",
        player: "Feinberg",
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
fn stage_textures_and_accents_match_the_preview() {
    for (stage, bytes, brightness, accent) in [
        (
            Nether,
            include_bytes!("../assets/backgrounds/netherrack.png").as_slice(),
            90u16,
            0xFF6178,
        ),
        (
            Fortress,
            include_bytes!("../assets/backgrounds/nether_bricks.png").as_slice(),
            100u16,
            0xFF784A,
        ),
        (
            Portal,
            include_bytes!("../assets/backgrounds/nether_portal.png").as_slice(),
            80u16,
            0x8350B7,
        ),
        (
            Stronghold,
            include_bytes!("../assets/backgrounds/mossy_stone_bricks.png").as_slice(),
            88u16,
            0x52DF97,
        ),
        (
            End,
            include_bytes!("../assets/backgrounds/end_stone.png").as_slice(),
            50u16,
            0xE381FF,
        ),
    ] {
        let img = pixels(&card(stage));
        assert_eq!(img[(0, 0)], rgb(accent));
        let block = image::load_from_memory(bytes).unwrap().into_rgb8();
        for x in 14..88 {
            let mut expected = block[((x + 40) / 8, 1)];
            for c in &mut expected.0 {
                *c = ((u16::from(*c) * brightness + 50) / 100) as u8;
            }
            for y in 0..8 {
                assert_eq!(img[(x, y)], expected, "{stage:?} at {x}/{y}");
            }
        }
    }
}
#[test]
fn stronghold_alternates_mossy_and_plain_bricks() {
    let img = pixels(&card(Stronghold));
    assert!((14..88).any(|x| img[(x, 0)] != img[(x + 128, 0)]));
    assert!((14..88).all(|x| img[(x, 0)] == img[(x + 256, 0)]));
}
