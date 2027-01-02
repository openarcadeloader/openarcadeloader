//! Known game executables (`systemprofiles/exe-index.yaml`): each game's executable (the file its
//! `<gameid>.windowsloader` names, a Linux loader game's `.linuxloader`: its ELF) with its size
//! and MD5, read from the game images (`arcade-loader exe-index <folder>...`). The frontend's
//! scan recognises a dump without its dump file from it, and writes the file.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use backhand::{FilesystemReader, InnerNode};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};

use crate::config::{SYSTEM_PROFILES, is_dump_ext};
use crate::squashfs;

pub const FILE: &str = "exe-index.yaml";

/// A known game executable.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Entry {
    /// Game id (the `.windowsloader` file's name, the profile's file name).
    pub game: String,
    /// Path relative to the dump root, `/` separated.
    pub exe: String,
    pub size: u64,
    pub md5: String,
    /// Games with the same executable (an engine's player): a file of this game's dump, path
    /// relative to the root (`/` separated) and size, that the others do not have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marker_size: Option<u64>,
}

pub fn path(root: &Path) -> PathBuf {
    root.join(SYSTEM_PROFILES).join(FILE)
}

/// The index (empty when there is none).
pub fn load(root: &Path) -> Result<Vec<Entry>> {
    let path = path(root);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let entries: Option<Vec<Entry>> = serde_yaml_ng::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(entries.unwrap_or_default())
}

fn save(root: &Path, entries: &BTreeSet<Entry>) -> Result<()> {
    let path = path(root);
    let mut text = String::from(
        "# Known game executables: the file each game's <gameid>.windowsloader (a Linux loader game's\n\
         # .linuxloader: its ELF) names (path in the dump, size, MD5), read from the game images by\n\
         # `arcade-loader exe-index <folder>...`. The frontend's scan recognises a dump without\n\
         # its dump file from it.\n",
    );
    for e in entries {
        // one line per executable (flow mapping)
        text += &format!("- {{game: {}, exe: {}, size: {}, md5: {}", e.game, yaml_str(&e.exe), e.size, e.md5);
        if let (Some(m), Some(size)) = (&e.marker, e.marker_size) {
            text += &format!(", marker: {}, marker_size: {size}", yaml_str(m));
        }
        text += "}\n";
    }
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

/// `s` as a YAML scalar (quoted when it has to be).
fn yaml_str(s: &str) -> String {
    let plain = !s.is_empty()
        && s.chars().all(|c| c.is_alphanumeric() || " ._-/()+&!'~".contains(c))
        && !s.starts_with([' ', '-', '\'', '!', '&'])
        && !s.ends_with(' ');
    if plain { s.to_string() } else { format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")) }
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// A game's executable checked against the index: the version the dump holds.
#[derive(Clone, Debug)]
pub struct Check {
    /// Path relative to the dump root, `/` separated.
    pub exe: String,
    pub size: u64,
    pub md5: String,
    /// The index's executables of the game (empty: a game not in the index).
    pub known: Vec<Entry>,
}

impl Check {
    /// A version of the index, or a game the index does not list.
    pub fn matches(&self) -> bool {
        self.known.is_empty() || self.known.iter().any(|e| e.md5 == self.md5)
    }

    /// The log line: the executable's size and MD5, and whether the index has them.
    pub fn line(&self) -> String {
        let verdict = if self.known.is_empty() {
            "not in the executable index".to_string()
        } else if self.matches() {
            "a known version".to_string()
        } else {
            format!("UNKNOWN version, known: {}", self.expected())
        };
        format!("{}: size {}, md5 {} ({verdict})", self.exe, self.size, self.md5)
    }

    /// The known versions: MD5 and size of each.
    pub fn expected(&self) -> String {
        self.known.iter().map(|e| format!("{} ({} bytes)", e.md5, e.size)).collect::<Vec<_>>().join(", ")
    }
}

fn check_entry(root: &Path, game: &str, found: Entry) -> Check {
    let game = game.rsplit('/').next().unwrap_or(game).to_ascii_lowercase();
    let known = load(root).unwrap_or_default().into_iter().filter(|e| e.game == game).collect();
    Check { exe: found.exe, size: found.size, md5: found.md5, known }
}

/// The executable `file` (`rel`: its path in the dump) of game `game` (id or slug) checked
/// against the index of the profiles root `root`.
pub fn check_file(root: &Path, game: &str, file: &Path, rel: &str) -> Result<Check> {
    let f = File::open(file).with_context(|| format!("opening {}", file.display()))?;
    let (md5, size) = md5_of(BufReader::new(f)).with_context(|| format!("reading {}", file.display()))?;
    Ok(check_entry(root, game, Entry { game: String::new(), exe: rel.to_string(), size, md5, marker: None, marker_size: None }))
}

/// The executable of a launch target (a dump file or a SquashFS image) of game `game` checked
/// against the index; `None` when the target names no executable of the game.
pub fn check_target(root: &Path, game: &str, target: &Path) -> Result<Option<Check>> {
    let slug = game.rsplit('/').next().unwrap_or(game).to_ascii_lowercase();
    // (`<image>#<version's folder>`: that version only)
    let target_str = target.to_string_lossy();
    let (target, only) = squashfs::split_selector(&target_str);
    let target = Path::new(target);
    let (entries, _) = if squashfs::is_image(target) { image_entries(target, only)? } else { folder_entry(target)? };
    Ok(entries.into_iter().find(|e| e.game == slug).map(|e| check_entry(root, game, e)))
}

/// The dump root above `dir` when `dir` is a folder inside the dump (`WindowsNoEditor` given for
/// the folder holding it): `exe`, an executable of `game` in `dir`, is at the end of a known
/// version's path (size and MD5 checked) that starts above `dir`. The root and the executable's
/// path in it; `None` when `dir` is the root, or the executable is not a known one.
pub fn root_above(index: &[Entry], game: &str, dir: &Path, exe: &Path) -> Option<(PathBuf, PathBuf)> {
    let names = |p: &Path| -> Vec<String> { p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect() };
    let file = dir.join(exe);
    let (full, depth) = (names(&file), names(exe).len());
    // the known paths the file's ends with: `dir` is the root of one of the executable's length
    let candidates: Vec<(&Entry, usize)> = index
        .iter()
        .filter(|e| e.game.eq_ignore_ascii_case(game))
        .filter_map(|e| {
            let known: Vec<String> = e.exe.split('/').map(str::to_lowercase).collect();
            (known.len() >= depth && full.ends_with(&known)).then_some((e, known.len()))
        })
        .collect();
    if !candidates.iter().any(|(_, n)| *n > depth) {
        return None;
    }
    let size = std::fs::metadata(&file).ok()?.len();
    if !candidates.iter().any(|(e, n)| *n > depth && e.size == size) {
        return None;
    }
    let (md5, _) = File::open(&file).map(BufReader::new).and_then(md5_of).ok()?;
    let n = candidates.iter().filter(|(e, _)| e.md5 == md5).map(|(_, n)| *n).min()?;
    if n == depth {
        return None;
    }
    let root = file.ancestors().nth(n)?.to_path_buf();
    let exe = file.strip_prefix(&root).ok()?.to_path_buf();
    Some((root, exe))
}

/// The dump root below `dir` when the dump is in a folder of `dir` (`game\WindowsNoEditor` where
/// the known version has `WindowsNoEditor`): `exe`, the executable's path in `dir`, ends with a
/// known version's path (size and MD5 checked) and is no known path itself. The root and the
/// executable's path in it.
pub fn root_below(index: &[Entry], game: &str, dir: &Path, exe: &Path) -> Option<(PathBuf, PathBuf)> {
    let parts: Vec<String> = exe.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    let candidates: Vec<(&Entry, usize)> = index
        .iter()
        .filter(|e| e.game.eq_ignore_ascii_case(game))
        .filter_map(|e| {
            let known: Vec<String> = e.exe.split('/').map(str::to_lowercase).collect();
            parts.ends_with(&known).then_some((e, known.len()))
        })
        .collect();
    if candidates.is_empty() || candidates.iter().any(|(_, n)| *n == parts.len()) {
        return None;
    }
    let file = dir.join(exe);
    let size = std::fs::metadata(&file).ok()?.len();
    if !candidates.iter().any(|(e, _)| e.size == size) {
        return None;
    }
    let (md5, _) = File::open(&file).map(BufReader::new).and_then(md5_of).ok()?;
    let n = candidates.iter().filter(|(e, _)| e.md5 == md5).map(|(_, n)| *n).max()?;
    let root = file.ancestors().nth(n)?.to_path_buf();
    let exe = file.strip_prefix(&root).ok()?.to_path_buf();
    Some((root, exe))
}

/// [`root_above`] for a folder without an executable named: the known ones looked for in it.
pub fn find_root_above(index: &[Entry], game: &str, dir: &Path) -> Option<(PathBuf, PathBuf)> {
    index.iter().filter(|e| e.game.eq_ignore_ascii_case(game)).find_map(|e| {
        let parts: Vec<&str> = e.exe.split('/').collect();
        (1..parts.len()).find_map(|skip| {
            let exe: PathBuf = parts[skip..].iter().collect();
            dir.join(&exe).is_file().then(|| root_above(index, game, dir, &exe)).flatten()
        })
    })
}

/// MD5 of a file.
pub fn file_md5(path: &Path) -> Result<String> {
    let f = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    Ok(md5_of(BufReader::new(f)).with_context(|| format!("reading {}", path.display()))?.0)
}

/// MD5 and size of a stream.
fn md5_of(mut r: impl Read) -> std::io::Result<(String, u64)> {
    let mut h = Md5::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut size = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        size += n as u64;
    }
    Ok((hex(&h.finalize()), size))
}

/// The executable path of a `.windowsloader` file's text, `/` separated.
pub fn exe_line(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?;
    let parts: Vec<&str> = line.split(['/', '\\']).filter(|c| !c.is_empty() && *c != ".").collect();
    (!parts.is_empty() && !parts.contains(&"..")).then(|| parts.join("/"))
}

/// A dump's files: path relative to its root (`/` separated) and size.
type Listing = Vec<(String, u64)>;

/// The executables of an image's `.windowsloader` (`.linuxloader`) files, and the image's files.
fn image_entries(image: &Path, only: Option<&str>) -> Result<(Vec<Entry>, Listing)> {
    let file = File::open(image).with_context(|| format!("opening {}", image.display()))?;
    let fs = FilesystemReader::from_reader(BufReader::new(file))
        .map_err(|e| anyhow::anyhow!("{}: not a SquashFS image ({e})", image.display()))?;
    let mut out = Vec::new();
    for df in squashfs::dump_files(image)? {
        if only.is_some_and(|key| !df.key().eq_ignore_ascii_case(key)) {
            continue;
        }
        let Some(exe) = exe_line(&df.exe) else { continue };
        let wanted = Path::new("/").join(&exe);
        // the path as written, else ignoring case (Windows paths)
        let node = fs.files().find(|n| n.fullpath == wanted).or_else(|| {
            let lower = wanted.to_string_lossy().to_lowercase();
            fs.files().find(|n| n.fullpath.to_string_lossy().to_lowercase() == lower)
        });
        let Some(InnerNode::File(f)) = node.map(|n| &n.inner) else {
            eprintln!("{}: {} not in the image", image.display(), exe);
            continue;
        };
        let real = node.unwrap().fullpath.strip_prefix("/").unwrap_or(Path::new("")).to_string_lossy().into_owned();
        let (md5, size) = md5_of(fs.file(f).reader()).with_context(|| format!("{}: reading {real}", image.display()))?;
        out.push(Entry { game: df.id.to_ascii_lowercase(), exe: real, size, md5, marker: None, marker_size: None });
    }
    let listing = if out.is_empty() {
        Vec::new()
    } else {
        fs.files()
            .filter_map(|n| match &n.inner {
                InnerNode::File(f) => Some((n.fullpath.strip_prefix("/").ok()?.to_string_lossy().into_owned(), f.file_len() as u64)),
                _ => None,
            })
            .collect()
    };
    Ok((out, listing))
}

/// The executable of a dump folder's `.windowsloader` file, and the folder's files.
fn folder_entry(file: &Path) -> Result<(Vec<Entry>, Listing)> {
    let text = std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let (Some(exe), Some(root)) = (exe_line(&text), file.parent()) else { return Ok(Default::default()) };
    let Ok(f) = File::open(root.join(&exe)) else { return Ok(Default::default()) };
    let (md5, size) = md5_of(BufReader::new(f))?;
    let game = file.file_stem().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let mut listing = Vec::new();
    files(root, "", 8, &mut listing);
    let listing = listing.into_iter().map(|(rel, _, size)| (rel, size)).collect();
    Ok((vec![Entry { game, exe, size, md5, marker: None, marker_size: None }], listing))
}

fn find_sources(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        let Ok(kind) = e.file_type() else { continue };
        let ext = |x: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(x));
        if kind.is_file() && (path.extension().is_some_and(is_dump_ext) || ext(squashfs::EXT)) {
            out.push(path);
        } else if kind.is_dir() && depth > 0 {
            find_sources(&path, depth - 1, out);
        }
    }
}

/// `arcade-loader exe-index <folder or image>...`: the executables of the images and dump
/// folders under the folders (or of the images, dump files named) (games with a profile only) added to the index.
pub fn build(root: &Path, dirs: &[PathBuf]) -> Result<()> {
    let known: BTreeSet<String> = crate::config::game_ids(root)?
        .iter()
        .map(|id| id.rsplit('/').next().unwrap_or(id).to_ascii_lowercase())
        .collect();
    let mut sources = Vec::new();
    for d in dirs {
        // an image or a dump file itself, else a folder of them
        if d.is_file() {
            sources.push(d.clone());
        } else {
            find_sources(d, 4, &mut sources);
        }
    }
    sources.sort();
    let total = sources.len();
    let found: Mutex<Vec<(Entry, Listing)>> = Mutex::new(Vec::new());
    let next = Mutex::new(sources.into_iter().enumerate());
    // a few at once: the images are usually on a network share
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                loop {
                    let Some((i, src)) = next.lock().unwrap().next() else { return };
                    let is_image = src.extension().is_some_and(|e| e.eq_ignore_ascii_case(squashfs::EXT));
                    let r = if is_image { image_entries(&src, None) } else { folder_entry(&src) };
                    match r {
                        Ok((entries, listing)) => {
                            let entries: Vec<Entry> = entries.into_iter().filter(|e| known.contains(&e.game)).collect();
                            for e in &entries {
                                eprintln!("[{}/{total}] {}: {} {} ({})", i + 1, e.game, e.md5, e.exe, src.display());
                            }
                            let mut found = found.lock().unwrap();
                            found.extend(entries.into_iter().map(|e| (e, listing.clone())));
                        }
                        Err(e) => eprintln!("[{}/{total}] {e:#}", i + 1),
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found.dedup_by(|a, b| a.0 == b.0);
    add_markers(&mut found);
    let mut index: BTreeSet<Entry> = load(root)?.into_iter().collect();
    let before = index.len();
    // an executable read again replaces its entry (its marker)
    for (e, _) in found {
        index.retain(|o| !(o.game == e.game && o.exe == e.exe && o.md5 == e.md5));
        index.insert(e);
    }
    save(root, &index)?;
    for e in index.iter().filter(|e| e.marker.is_none() && index.iter().any(|o| o.md5 == e.md5 && o.game != e.game)) {
        eprintln!("{}: same executable as another game, no file tells them apart", e.game);
    }
    eprintln!("{}: {} executables ({} new)", path(root).display(), index.len(), index.len().saturating_sub(before));
    Ok(())
}

/// How likely a file is to be the same in every copy of the game (lower: more likely):
/// program and data files rather than settings, logs or saves, near the root.
fn marker_rank(path: &str) -> (u8, usize, usize) {
    let lower = path.to_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    // DLLs other loaders and wrappers put next to a game
    const WRAPPERS: &[&str] = &[
        "d3d8.dll", "d3d9.dll", "d3d10.dll", "d3d11.dll", "dxgi.dll", "ddraw.dll", "dinput.dll", "dinput8.dll", "dsound.dll",
        "winhttp.dll", "winmm.dll", "version.dll", "opengl32.dll", "xinput1_3.dll", "xinput1_4.dll", "iphlpapi.dll",
    ];
    let kind = if WRAPPERS.contains(&name) { 3 } else { match ext {
        "dll" | "exe" | "assets" | "resource" | "pak" | "dat" | "bin" | "pck" | "bnk" | "arc" | "cpk" | "afs" | "pac" => 0,
        "ini" | "cfg" | "log" | "txt" | "xml" | "json" | "sav" | "bak" | "tmp" | "db" | "reg" | "windowsloader" | "linuxloader" => 2,
        _ => 1,
    } };
    (kind, path.matches('/').count(), path.len())
}

/// Each entry sharing its executable with another game's: a file of its dump (path and size)
/// the other games' dumps do not have.
fn add_markers(found: &mut [(Entry, Listing)]) {
    let n = found.len();
    for i in 0..n {
        let others: Vec<usize> =
            (0..n).filter(|&j| j != i && found[j].0.md5 == found[i].0.md5 && found[j].0.game != found[i].0.game).collect();
        if others.is_empty() {
            continue;
        }
        let taken: BTreeSet<(String, u64)> =
            others.iter().flat_map(|&j| found[j].1.iter().map(|(p, s)| (p.to_lowercase(), *s))).collect();
        let best = found[i]
            .1
            .iter()
            .filter(|(p, s)| {
                let ext = p.rsplit_once('.').map(|(_, e)| e);
                *s > 0 && !ext.is_some_and(|e| is_dump_ext(e.as_ref())) && !taken.contains(&(p.to_lowercase(), *s))
            })
            .min_by_key(|(p, _)| marker_rank(p))
            .cloned();
        if let Some((p, s)) = best {
            found[i].0.marker = Some(p);
            found[i].0.marker_size = Some(s);
        }
    }
}

/// A dump recognised from its executable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The dump root: where its `.windowsloader` (`.linuxloader`) goes.
    pub root: PathBuf,
    /// The game id, or several: variants of one dump (no file tells them apart), the user
    /// chooses.
    pub games: Vec<String>,
    /// Path relative to the root, as on disk.
    pub exe: String,
}

/// Files under `dir` (relative paths, `/` separated) with their sizes, a few levels deep.
fn files(dir: &Path, rel: &str, depth: usize, out: &mut Vec<(String, PathBuf, u64)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let Ok(kind) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        let r = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        if kind.is_file() {
            if let Ok(m) = e.metadata() {
                out.push((r, e.path(), m.len()));
            }
        } else if kind.is_dir() && depth > 0 {
            files(&e.path(), &r, depth - 1, out);
        }
    }
}

/// The games of a dump folder recognised from their executables: a file whose path ends with a
/// known executable's (ignoring case), of its size and MD5. Several games with the same
/// executable (the same engine's player): the one whose marker file is there, none when that
/// is not one game; variants of one dump (no markers): all of them, for the user to choose.
/// A game known in several layouts (Steel Chronicle Victroopers: `arkkgg.dll` at the root or in
/// `modules/`): the longest path the file's ends with, `dir`'s own folders included (`dir` may be
/// the dump's `modules` folder: the root is then above it).
pub fn identify(dir: &Path, index: &[Entry]) -> Vec<Found> {
    let sizes: BTreeSet<u64> = index.iter().map(|e| e.size).collect();
    let mut all = Vec::new();
    files(dir, "", 8, &mut all);
    let sizes_by_path: std::collections::HashMap<String, u64> = all.iter().map(|(r, _, s)| (r.to_lowercase(), *s)).collect();
    let mut found: Vec<Found> = Vec::new();
    for (rel, path, size) in all {
        if !sizes.contains(&size) {
            continue;
        }
        let lower = rel.to_lowercase();
        let name = lower.rsplit('/').next().unwrap_or(&lower).to_string();
        let full = path.to_string_lossy().replace('\\', "/").to_lowercase();
        let candidates: Vec<&Entry> = index
            .iter()
            .filter(|e| e.size == size && e.exe.to_lowercase().rsplit('/').next() == Some(name.as_str()))
            .filter(|e| {
                let exe = e.exe.to_lowercase();
                lower == exe || full.ends_with(&format!("/{exe}"))
            })
            .collect();
        if candidates.is_empty() {
            continue;
        }
        let Ok((md5, _)) = File::open(&path).map(BufReader::new).and_then(md5_of) else { continue };
        let mut games: Vec<&Entry> = candidates.into_iter().filter(|e| e.md5 == md5).collect();
        // each game's longest path first: the one kept
        let depth = |e: &Entry| e.exe.split('/').count();
        games.sort_by(|a, b| a.game.cmp(&b.game).then(depth(b).cmp(&depth(a))));
        games.dedup_by(|a, b| a.game == b.game);
        if games.len() > 1 {
            // the root's path in `dir`, then each game's marker file
            let depth = games[0].exe.split('/').count();
            let parts: Vec<&str> = lower.split('/').collect();
            let prefix = parts[..parts.len().saturating_sub(depth)].join("/");
            let has = |m: &str, size: u64| {
                let m = m.to_lowercase();
                let want = if prefix.is_empty() { m } else { format!("{prefix}/{m}") };
                sizes_by_path.get(&want) == Some(&size)
            };
            let marked: Vec<&Entry> = games
                .iter()
                .copied()
                .filter(|e| matches!((&e.marker, e.marker_size), (Some(m), Some(s)) if has(m, s)))
                .collect();
            if marked.len() == 1 {
                games = marked;
            } else if games.iter().any(|e| e.marker.is_some()) {
                games.clear();
            }
            // else variants of one dump (no file tells them apart): every one of them
        }
        let Some(first) = games.first() else { continue };
        // the dump root: the file's path without the executable's
        let depth = first.exe.split('/').count();
        let mut root = path.clone();
        for _ in 0..depth {
            root.pop();
        }
        let exe = path.strip_prefix(&root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        let games: Vec<String> = games.iter().map(|e| e.game.clone()).collect();
        if !found.iter().any(|f| f.root == root && f.games == games) {
            found.push(Found { root, games, exe });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_above_a_folder_of_the_dump() {
        let base = std::env::temp_dir().join(format!("wal-root-above-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let inner = base.join("WindowsNoEditor");
        std::fs::create_dir_all(inner.join("Game/Win64")).unwrap();
        std::fs::write(inner.join("Game/Win64/Game.exe"), "exe").unwrap();
        let (md5, size) = md5_of(&b"exe"[..]).unwrap();
        let e = |exe: &str, md5: &str| Entry { game: "g".into(), exe: exe.into(), size, md5: md5.into(), marker: None, marker_size: None };
        let index = [e("WindowsNoEditor/Game/Win64/Game.exe", &md5)];
        let short = Path::new("Game/Win64/Game.exe");
        let full = Path::new("WindowsNoEditor").join(short);
        let want = Some((base.clone(), full.clone()));
        assert_eq!(root_above(&index, "g", &inner, short), want);
        assert_eq!(find_root_above(&index, "g", &inner), want);
        assert_eq!(root_above(&index, "g", &inner.join("Game/Win64"), Path::new("Game.exe")), want);
        // the right root, another game, another version, a version whose root it is
        assert_eq!(root_above(&index, "g", &base, &full), None);
        assert_eq!(find_root_above(&index, "g", &base), None);
        assert_eq!(root_above(&index, "h", &inner, short), None);
        assert_eq!(root_above(&[e("WindowsNoEditor/Game/Win64/Game.exe", "x")], "g", &inner, short), None);
        let both = [index[0].clone(), e("Game/Win64/Game.exe", &md5)];
        assert_eq!(root_above(&both, "g", &inner, short), None);
        // the dump in a folder of the one chosen
        let outer = base.parent().unwrap();
        let deep = Path::new(base.file_name().unwrap()).join(&full);
        assert_eq!(root_below(&index, "g", outer, &deep), want);
        assert_eq!(root_below(&index, "g", &base, &full), None);
        assert_eq!(root_below(&index, "h", outer, &deep), None);
        assert_eq!(root_below(&[e("WindowsNoEditor/Game/Win64/Game.exe", "x")], "g", outer, &deep), None);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn markers() {
        let e = |game: &str| Entry { game: game.into(), exe: "game.exe".into(), size: 1, md5: "m".into(), marker: None, marker_size: None };
        let l = |files: &[(&str, u64)]| files.iter().map(|(p, s)| (p.to_string(), *s)).collect::<Listing>();
        let mut found = vec![
            (e("a"), l(&[("game.exe", 1), ("a.ini", 3), ("Data/x.dll", 10), ("Data/y.pak", 7)])),
            (e("b"), l(&[("game.exe", 1), ("data/y.pak", 7), ("data/x.dll", 11)])),
            (e("c"), l(&[("game.exe", 1), ("data/y.pak", 7), ("data/x.dll", 10), ("c.windowsloader", 9)])),
        ];
        add_markers(&mut found);
        // a: its ini only (x.dll 10 is c's too); b: x.dll of its size; c: nothing of its own
        assert_eq!((found[0].0.marker.as_deref(), found[0].0.marker_size), (Some("a.ini"), Some(3)));
        assert_eq!((found[1].0.marker.as_deref(), found[1].0.marker_size), (Some("data/x.dll"), Some(11)));
        assert_eq!(found[2].0.marker, None);
    }

    #[test]
    fn exe_lines() {
        assert_eq!(exe_line("# c\n\n bin\\Game.exe \n").as_deref(), Some("bin/Game.exe"));
        assert_eq!(exe_line("./a//b.exe").as_deref(), Some("a/b.exe"));
        assert_eq!(exe_line("../b.exe"), None);
        assert_eq!(exe_line("# only\n"), None);
    }

    #[test]
    fn yaml_round_trip() {
        let dir = std::env::temp_dir().join(format!("wal-exe-index-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(SYSTEM_PROFILES)).unwrap();
        let entries: BTreeSet<Entry> = [
            Entry { game: "a".into(), exe: "bin/My Game.exe".into(), size: 3, md5: "x".into(), marker: Some("a b/c.dll".into()), marker_size: Some(9) },
            Entry { game: "b".into(), exe: "#odd: name, [1].exe".into(), size: 4, md5: "y".into(), marker: None, marker_size: None },
        ]
        .into_iter()
        .collect();
        save(&dir, &entries).unwrap();
        assert_eq!(load(&dir).unwrap(), entries.into_iter().collect::<Vec<_>>());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn identifies_nested_dump() {
        let dir = std::env::temp_dir().join(format!("wal-exe-identify-{}", std::process::id()));
        let game = dir.join("Some Game/extra");
        std::fs::create_dir_all(game.join("Bin")).unwrap();
        std::fs::write(game.join("Bin/Game.EXE"), b"hello").unwrap();
        std::fs::write(game.join("other.exe"), b"hello").unwrap();
        let (md5, size) = md5_of(&b"hello"[..]).unwrap();
        let index = vec![
            Entry { game: "game1".into(), exe: "bin/game.exe".into(), size, md5: md5.clone(), marker: None, marker_size: None },
            Entry { game: "game2".into(), exe: "bin/game.exe".into(), size, md5: "other".into(), marker: None, marker_size: None },
        ];
        let found = identify(&dir.join("Some Game"), &index);
        assert_eq!(found, vec![Found { root: game.clone(), games: vec!["game1".into()], exe: "Bin/Game.EXE".into() }]);
        // the same executable in two games without markers: variants of one dump, both
        let mut twice = index.clone();
        twice.push(Entry { game: "game3".into(), ..index[0].clone() });
        let both = identify(&dir, &twice);
        assert_eq!(both.len(), 1);
        assert_eq!(both[0].games, ["game1", "game3"]);
        // with markers, none there: not recognised
        twice[2].marker = Some("nothere.dll".into());
        twice[2].marker_size = Some(1);
        assert!(identify(&dir, &twice).is_empty());
        // told apart by their marker files
        std::fs::write(game.join("Bin/data.pak"), b"1234").unwrap();
        twice[0].marker = Some("bin/DATA.pak".into());
        twice[0].marker_size = Some(4);
        twice[2].marker = Some("bin/data.pak".into());
        twice[2].marker_size = Some(5);
        assert_eq!(identify(&dir, &twice), found);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A game known with its executable at the root and in `modules/`: each dump's own root.
    #[test]
    fn identifies_each_layout() {
        let dir = std::env::temp_dir().join(format!("wal-exe-layouts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("flat")).unwrap();
        std::fs::create_dir_all(dir.join("cabinet/modules")).unwrap();
        std::fs::write(dir.join("flat/ark.dll"), b"hello").unwrap();
        std::fs::write(dir.join("cabinet/modules/ark.dll"), b"hello").unwrap();
        let (md5, size) = md5_of(&b"hello"[..]).unwrap();
        let e = |exe: &str| Entry { game: "g".into(), exe: exe.into(), size, md5: md5.clone(), marker: None, marker_size: None };
        let index = [e("ark.dll"), e("modules/ark.dll")];
        let f = |root: &str, exe: &str| vec![Found { root: dir.join(root), games: vec!["g".into()], exe: exe.into() }];
        assert_eq!(identify(&dir.join("flat"), &index), f("flat", "ark.dll"));
        assert_eq!(identify(&dir.join("cabinet"), &index), f("cabinet", "modules/ark.dll"));
        // the folder inside the dump (the scan of the game's own folder looks in each subfolder)
        assert_eq!(identify(&dir.join("cabinet/modules"), &index), f("cabinet", "modules/ark.dll"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn version_check() {
        let dir = std::env::temp_dir().join(format!("wal-exe-check-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(SYSTEM_PROFILES)).unwrap();
        let exe = dir.join("game.exe");
        std::fs::write(&exe, b"abc").unwrap();
        // md5("abc")
        let abc = "900150983cd24fb0d6963f7d28e17f72";
        let index = |md5: &str| {
            let e = Entry { game: "g".into(), exe: "game.exe".into(), size: 3, md5: md5.into(), marker: None, marker_size: None };
            save(&dir, &[e].into_iter().collect()).unwrap();
        };
        index(abc);
        let c = check_file(&dir, "sys/g", &exe, "game.exe").unwrap();
        assert!(c.matches() && c.line().contains("a known version"), "{}", c.line());
        index("0123");
        let c = check_file(&dir, "sys/g", &exe, "game.exe").unwrap();
        assert!(!c.matches() && c.line().contains("UNKNOWN version, known: 0123 (3 bytes)"), "{}", c.line());
        // a game the index does not list: no warning
        let c = check_file(&dir, "sys/other", &exe, "game.exe").unwrap();
        assert!(c.matches() && c.known.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A real image of ./games (skipped without it): its executable a known version.
    #[test]
    fn version_check_image() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let image = root.join("games/adrenaline/Crazy Tower.squashfs");
        if !image.is_file() {
            return;
        }
        let c = check_target(&root, "adrenaline/crazy-tower", &image).unwrap().expect("crazy-tower's executable");
        assert!(c.matches() && !c.known.is_empty(), "{}", c.line());
        eprintln!("{}", c.line());
    }
}
