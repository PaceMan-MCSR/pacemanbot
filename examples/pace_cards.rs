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
        (Nether, "3:08", 576),
        (Fortress, "4:32", 492),
        (Portal, "7:44", 300),
        (Stronghold, "9:56", 168),
        (End, "10:40", 124),
        (Finish, "12:44", 0),
    ];
    let mut sheet = RgbImage::from_pixel(600, 130 * samples.len() as u32, Rgb([25, 26, 32]));
    let mut times = Vec::new();
    for (i, (stage, time, _)) in samples.into_iter().enumerate() {
        let card = Card {
            stage,
            time,
            player: "Feinberg",
            items: None,
            bastionless: false,
            head: face.as_ref(),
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
