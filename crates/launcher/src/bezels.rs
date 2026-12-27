//! The user's bezel folder (`bezels_dir`, `launcher.yaml`): a game's own image found by name,
//! shown as `--bezel <image>` does.

use std::path::{Path, PathBuf};

const EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];

/// The image of a game in `dir`: `<system>/<name>.png`, `<dump's folder>/<name>.png` (a
/// frontend's name of the system: the folder the game's image or dump folder is in), else
/// `<name>.png` (or .jpg, .jpeg). `<name>`: the dump's (`dump` as launched: a SquashFS image
/// without its extension, a dump folder, or a dump file's folder), else the game id `slug`.
pub fn find(dir: &Path, system: &str, slug: &str, dump: &Path) -> Option<PathBuf> {
    let dump = std::path::absolute(dump).unwrap_or_else(|_| dump.to_path_buf());
    let is_image = crate::squashfs::is_image(&dump);
    let dump = if !is_image && dump.is_file() { dump.parent().unwrap_or(&dump) } else { &dump };
    // (a folder's whole name: "Game v1.2" has no extension)
    let name = if is_image { dump.file_stem() } else { dump.file_name() };
    let name = name.map(|n| n.to_string_lossy().into_owned());
    let parent = dump.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned());

    let folders: Vec<PathBuf> = [Some(system), parent.as_deref()].into_iter().flatten().map(|f| dir.join(f)).chain([dir.to_path_buf()]).collect();
    for name in [name.as_deref(), Some(slug)].into_iter().flatten().filter(|n| !n.is_empty()) {
        for folder in &folders {
            for ext in EXTENSIONS {
                let image = folder.join(format!("{name}.{ext}"));
                if image.is_file() {
                    return Some(image);
                }
            }
        }
    }
    None
}

/// Whether `image` is a PNG whose middle is transparent (the Linux loader's own test: alpha
/// under 32).
pub fn clear_middle(image: &Path) -> bool {
    middle_alpha(image).is_some_and(|a| a < 32)
}

fn middle_alpha(image: &Path) -> Option<u8> {
    let mut decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(image).ok()?));
    // 8 bits a channel, the palette's and tRNS transparency as an alpha channel
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    let samples = info.color_type.samples();
    let middle = (info.height / 2) as usize * info.line_size + (info.width / 2) as usize * samples;
    pixels.get(middle + samples - 1).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_middle() {
        let file = std::env::temp_dir().join(format!("wal-bezel-{}.png", std::process::id()));
        let write = |color: png::ColorType, pixel: &[u8]| {
            let mut encoder = png::Encoder::new(std::fs::File::create(&file).unwrap(), 4, 4);
            encoder.set_color(color);
            encoder.write_header().unwrap().write_image_data(&pixel.repeat(16)).unwrap();
        };
        write(png::ColorType::Rgba, &[0, 0, 0, 0]);
        assert!(clear_middle(&file));
        write(png::ColorType::Rgba, &[0, 0, 0, 255]);
        assert!(!clear_middle(&file));
        // no alpha channel: black, not transparent
        write(png::ColorType::Rgb, &[0, 0, 0]);
        assert!(!clear_middle(&file));
        std::fs::write(&file, "not a PNG").unwrap();
        assert!(!clear_middle(&file));
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn found_by_name() {
        let base = std::env::temp_dir().join(format!("wal-bezels-{}", std::process::id()));
        let (dir, roms) = (base.join("bezels"), base.join("roms/taito"));
        let folder = roms.join("Game v1.2");
        std::fs::create_dir_all(&folder).unwrap();
        for d in ["typex", "taito"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let image = roms.join("Game v1.2.squashfs");
        let marker = folder.join("game.windowsloader");
        std::fs::write(&image, "").unwrap();
        std::fs::write(&marker, "").unwrap();
        let find = |dump: &Path| find(&dir, "typex", "game", dump);
        assert_eq!(find(&image), None);
        // each one goes before the previous
        for bezel in ["game.png", "typex/game.jpg", "Game v1.2.png", "taito/Game v1.2.png", "typex/Game v1.2.png"] {
            let bezel = dir.join(bezel);
            std::fs::write(&bezel, "").unwrap();
            for dump in [&image, &folder, &marker] {
                assert_eq!(find(dump).as_ref(), Some(&bezel), "{}", dump.display());
            }
        }
        std::fs::remove_dir_all(&base).unwrap();
    }
}
