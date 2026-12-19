//! Offline preview. No bot token, network, or guild configuration required.
use image::{imageops, Rgb, RgbImage};
use pacemanbot::render::{Card, Stage::*, SIZE};
use std::{fs, time::Instant};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::path::Path::new("target/pace-cards");
    fs::create_dir_all(dir)?;
    let face = std::env::args()
        .nth(1)
        .map(|path| image::open(path).map(|img| img.into_rgb8()))
        .transpose()?;
    let samples = [
        (Nether, "3:08", "Feinberg", None, false),
        (Bastion, "2:43", "Feinberg", Some(("1+", "4")), false),
        (Fortress, "4:32", "silverr", Some(("2", "12")), false),
        (Portal, "5:51", "Cube1337x", Some(("6", "16")), false),
        (Tower, "8:54", "Feinberg", None, false),
        (Stronghold, "7:02", "Feinberg", Some(("7", "11")), false),
        (End, "8:14", "couriway", Some(("6", "2")), false),
        (Finish, "9:11", "Feinberg", None, false),
        (
            Stronghold,
            "12:34",
            "Long_Name_123456",
            Some(("12", "16")),
            true,
        ),
        (End, "15:46", "Feinberg", None, false),
    ];
    let mut sheet = RgbImage::from_pixel(600, 130 * samples.len() as u32, Rgb([25, 26, 32]));
    let mut times = Vec::new();
    for (i, (stage, time, player, items, bastionless)) in samples.into_iter().enumerate() {
        let card = Card {
            stage,
            time,
            player,
            items,
            bastionless,
            head: if player == "Feinberg" {
                face.as_ref()
            } else {
                None
            },
        };
        let png = card.png()?;
        let image = image::load_from_memory(&png)?.into_rgb8();
        assert_eq!(image.dimensions(), SIZE);
        imageops::replace(
            &mut sheet,
            &imageops::resize(&image, 600, 120, imageops::FilterType::Nearest),
            0,
            i as i64 * 130,
        );
        fs::write(dir.join(format!("{i:02}-{stage:?}.png")), &png)?;
        println!("{stage:?}: {} bytes", png.len());
        for _ in 0..20 {
            let start = Instant::now();
            std::hint::black_box(card.png()?);
            times.push(start.elapsed());
        }
    }
    sheet.save(dir.join("palette.png"))?;
    times.sort();
    println!(
        "{} warm renders: median {:?}, p95 {:?}",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 95 / 100]
    );
    Ok(())
}
