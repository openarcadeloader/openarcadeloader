//! Game dumps packed as a SquashFS image (`<name>.squashfs`, as Batocera packs them): the
//! `<gameid>.windowsloader` files at the image's root read without mounting it, and the image
//! mounted read-only with an overlay for the game's writes (settings, saves), as Batocera's
//! configgen does: `<saves>/<image folder name>/<image name>/{upper,work}` (Batocera:
//! `/userdata/saves/<system>/<image name>`, the same save data).
//!
//! As root: kernel squashfs (loop) and overlayfs mounts. Else the same kernel mounts through
//! `sudo -n <launcher folder>/squashfs-mount` (`tools/linux/squashfs-mount`: FUSE made
//! Magician's Dead's boot over 2 minutes instead of 35 s, its 32,000 loose files looked up
//! through two user-space daemons), unless `WAL_KERNEL_MOUNT=0` (the launcher's environment). When sudo refuses, the
//! helper is missing or the image has files of another owner: FUSE, squashfuse (`squashfuse_ll`
//! when installed) and fuse-overlayfs, the image's files shown as the user's
//! (`squash_to_uid`/`gid`: files of another owner could not be copied up).

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use backhand::{FilesystemReader, InnerNode};

use crate::config::{DUMP_EXT, is_dump_ext};

/// fuse-overlayfs's inode numbers fitted in 32 bits (still unique: its own are its layers'
/// small numbers moved above 2^32): a 32-bit game's stat / readdir fail with EOVERFLOW on
/// larger ones (the Linux loader's: The Act's release lookup, Rockin Bowl-O-Rama's jukebox).
const FUSE_INO32: &str = "ino32_t";

pub const EXT: &str = "squashfs";

pub fn is_image(path: &Path) -> bool {
    path.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXT))
}

/// A `<gameid>.windowsloader` (or `.linuxloader`) file of an image: the game id and its executable
/// path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DumpFile {
    pub id: String,
    /// The executable's path from the image's root.
    pub exe: String,
    /// The loader file's path from the image's root (`<id>.windowsloader` or `.linuxloader`, in
    /// the root or in a version's folder).
    pub file: String,
    /// The version's folder holding the loader file (`Chaos Breaker (Japan) (v2.02)`); empty for
    /// one at the root.
    pub folder: String,
}

impl DumpFile {
    /// What names this entry in `<image>#<key>`: its folder, else its game id.
    pub fn key(&self) -> &str {
        if self.folder.is_empty() { &self.id } else { &self.folder }
    }
}

/// A folder name's version, for sorting: the numbers of its last `(v2.02)` group.
fn version_of(folder: &str) -> Vec<u64> {
    let group = folder.rsplit('(').find(|g| g.starts_with(['v', 'V'])).unwrap_or_default();
    group.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
}

/// The newest of an image's entries of one game (by the version in their folder names).
pub fn newest<'a>(files: impl Iterator<Item = &'a DumpFile>) -> Option<&'a DumpFile> {
    files.max_by_key(|f| (version_of(&f.folder), f.folder.is_empty()))
}

/// The keys of an image's entries of one game, the newest version first (the GUI's version list).
pub fn game_versions(files: &[DumpFile], id: &str) -> Vec<String> {
    let mut v: Vec<&DumpFile> = files.iter().filter(|f| f.id.eq_ignore_ascii_case(id)).collect();
    v.sort_by_key(|f| std::cmp::Reverse((version_of(&f.folder), f.folder.is_empty())));
    v.iter().map(|f| f.key().to_string()).collect()
}

/// The `.windowsloader` and `.linuxloader` files at the root of an image (its metadata only, no
/// mount).
pub fn dump_files(image: &Path) -> Result<Vec<DumpFile>> {
    let file = File::open(image).with_context(|| format!("opening {}", image.display()))?;
    let fs = FilesystemReader::from_reader(BufReader::new(file))
        .map_err(|e| anyhow::anyhow!("{}: not a SquashFS image ({e})", image.display()))?;
    let mut out = Vec::new();
    for node in fs.files() {
        let path = &node.fullpath;
        // at the root, or in a folder of the root (a version of the game: its own loader file)
        let at_root = path.parent().is_some_and(|p| p == Path::new("/"));
        let in_folder = path.parent().and_then(Path::parent).is_some_and(|p| p == Path::new("/"));
        let ext = path.extension().is_some_and(is_dump_ext);
        let InnerNode::File(f) = &node.inner else { continue };
        if !(at_root || in_folder) || !ext {
            continue;
        }
        let mut text = String::new();
        fs.file(f).reader().take(64 * 1024).read_to_string(&mut text).with_context(|| format!("reading {}", path.display()))?;
        let exe = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or_default();
        let id = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let folder = if at_root { String::new() } else { path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned() };
        let file = path.strip_prefix("/").unwrap_or(path).to_string_lossy().replace('\\', "/");
        // (the loader file's executable is relative to its own folder)
        let exe = if folder.is_empty() { exe.to_string() } else { format!("{folder}/{exe}") };
        out.push(DumpFile { id, exe, file, folder });
    }
    // a root loader file pointing into a version's folder that has its own for the game: that one
    let nested: Vec<(String, String)> = out.iter().filter(|f| !f.folder.is_empty()).map(|f| (f.id.to_lowercase(), f.folder.to_lowercase())).collect();
    out.retain(|f| {
        let top = f.exe.split(['/', '\\']).next().unwrap_or_default().to_lowercase();
        !f.folder.is_empty() || !nested.contains(&(f.id.to_lowercase(), top))
    });
    out.sort_by(|a, b| a.key().cmp(b.key()));
    Ok(out)
}

/// The folders of an image its owner cannot write in (`dr-xr-xr-x`, a dump copied from a disc or
/// a read-only partition), relative to its root ("" the root itself).
#[cfg(unix)]
fn read_only_folders(image: &Path) -> Result<Vec<PathBuf>> {
    let file = File::open(image).with_context(|| format!("opening {}", image.display()))?;
    let fs = FilesystemReader::from_reader(BufReader::new(file))
        .map_err(|e| anyhow::anyhow!("{}: not a SquashFS image ({e})", image.display()))?;
    let read_only = |n: &&backhand::Node<_>| matches!(n.inner, InnerNode::Dir(_)) && n.header.permissions & 0o200 == 0;
    Ok(fs.files().filter(read_only).map(|n| n.fullpath.strip_prefix("/").unwrap_or(&n.fullpath).to_path_buf()).collect())
}

/// Those folders made writable for the game, before the overlay is mounted: in its upper layer,
/// where the image's files still show in them (the image is unchanged). A game that creates a
/// file next to its own stops at once otherwise (Ghost Squad Evolution's eeprom.bin). Not in the
/// mounted overlay: fuse-overlayfs cannot copy up a read-only folder. Root writes in them as they
/// are.
#[cfg(unix)]
fn make_folders_writable(folders: &[PathBuf], upper: &Path) {
    use std::os::unix::fs::PermissionsExt;
    for dir in folders {
        let dir = upper.join(dir);
        // (one the game removed or replaced: an overlay whiteout, left)
        let set = match std::fs::symlink_metadata(&dir) {
            Ok(m) if !m.is_dir() => Ok(()),
            Ok(m) => std::fs::set_permissions(&dir, PermissionsExt::from_mode(m.permissions().mode() | 0o200)),
            Err(_) => std::fs::create_dir_all(&dir),
        };
        if let Err(e) = set {
            eprintln!("launcher: read-only folder of the image: {}: {e}", dir.display());
        }
    }
}

/// Whether an image holds several games: more than one `<gameid>.windowsloader` / `.linuxloader`
/// at its root (read from the image itself, nothing stored to go stale).
pub fn is_merged(files: &[DumpFile]) -> bool {
    files.len() > 1
}

/// `<image>.squashfs#<gameid>`: the image and the game chosen in it. Anything else: no selection.
pub fn split_selector(arg: &str) -> (&str, Option<&str>) {
    match arg.rsplit_once('#') {
        Some((image, id)) if !id.is_empty() && image.to_ascii_lowercase().ends_with(".squashfs") => (image, Some(id)),
        _ => (arg, None),
    }
}

/// The image's game: the only one, else the one named `select` (a version's folder, else a game
/// id: its newest version, any case), else the newest when all are one game; and the number of
/// games (loader files) the image holds.
pub fn pick_game(image: &Path, select: Option<&str>) -> Result<(DumpFile, usize)> {
    let files = dump_files(image)?;
    let count = files.len();
    let keys = |f: &[DumpFile]| f.iter().map(|f| f.key().to_string()).collect::<Vec<_>>();
    let found = match select {
        _ if count == 0 => bail!("{}: no <gameid>.{DUMP_EXT} file in the image", image.display()),
        None if count == 1 || files.iter().all(|f| f.id == files[0].id) => newest(files.iter()),
        None => bail!("{}: several games in this image, choose one with <image>#<game>: {:?}", image.display(), keys(&files)),
        Some(s) => files.iter().find(|f| f.key().eq_ignore_ascii_case(s)).or_else(|| newest(files.iter().filter(|f| f.id.eq_ignore_ascii_case(s)))),
    };
    let found = found.cloned().with_context(|| format!("{}: no game {:?} in this image ({:?})", image.display(), select.unwrap_or_default(), keys(&files)))?;
    Ok((found, count))
}

/// The suffix of the mount and save folders of one game of an image holding several (a
/// single-game image keeps its own: its saves stay where they were).
pub fn game_suffix(game: &DumpFile, count: usize) -> String {
    if count > 1 { format!("@{}", game.key()) } else { String::new() }
}

/// An image mounted with its overlay, unmounted on drop.
#[cfg(unix)]
pub struct Mount {
    lower: PathBuf,
    merged: PathBuf,
    fuse: bool,
    /// Mounted by the sudo helper (`squashfs-mount`), unmounted by it.
    helper: Option<PathBuf>,
}

#[cfg(unix)]
fn is_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

#[cfg(windows)]
fn is_root() -> bool {
    false
}

#[cfg(unix)]
fn ids() -> (u32, u32) {
    unsafe { (libc::getuid(), libc::getgid()) }
}

#[cfg(windows)]
fn ids() -> (u32, u32) {
    (0, 0)
}

/// Mounts and overlay directories: `$XDG_RUNTIME_DIR/wal-squashfs/<image name><suffix>`.
fn mount_base(image: &Path, suffix: &str) -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("wal-{}", ids().0)));
    let mut name = image.file_stem().unwrap_or_default().to_os_string();
    name.push(suffix);
    runtime.join("wal-squashfs").join(name)
}

/// The image's save directory (overlay upper and work): `<saves>/<image folder>/<image
/// name><suffix>` (a suffix: a later split screen instance's own writes).
pub fn save_dir(image: &Path, saves: &Path, suffix: &str) -> PathBuf {
    let folder = image.parent().and_then(Path::file_name).unwrap_or_default();
    let mut name = image.file_stem().unwrap_or_default().to_os_string();
    name.push(suffix);
    saves.join(folder).join(name)
}

/// `lowerdir=...,upperdir=...,workdir=...` (commas in paths escaped).
fn overlay_options(lower: &Path, upper: &Path, work: &Path) -> String {
    let esc = |p: &Path| p.display().to_string().replace(',', "\\,");
    format!("lowerdir={},upperdir={},workdir={}", esc(lower), esc(upper), esc(work))
}

/// `squashfuse_ll` (the low-level, multithreaded FUSE API: faster lookups) when installed, else
/// `squashfuse`.
#[cfg(unix)]
fn squashfuse() -> &'static str {
    let on_path = |bin: &str| {
        std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
    };
    if on_path("squashfuse_ll") { "squashfuse_ll" } else { "squashfuse" }
}

/// The kernel mount helper next to the launcher, unless `WAL_KERNEL_MOUNT=0`.
#[cfg(unix)]
fn kernel_helper() -> Option<PathBuf> {
    if std::env::var("WAL_KERNEL_MOUNT").is_ok_and(|v| v.trim() == "0") {
        return None;
    }
    let helper = std::env::current_exe().ok()?.parent()?.join("squashfs-mount");
    helper.is_file().then_some(helper)
}

/// `sudo -n <helper> <args>`: whether it succeeded (its error on stderr when it ran).
#[cfg(unix)]
fn helper_run(helper: &Path, args: &[&std::ffi::OsStr]) -> std::result::Result<(), String> {
    let out = Command::new("sudo")
        .arg("-n")
        .arg(helper)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("sudo: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn run(cmd: &mut Command) -> Result<()> {
    let out = cmd.stdin(Stdio::null()).output().with_context(|| format!("running {:?}", cmd.get_program()))?;
    if !out.status.success() {
        bail!("{:?} failed ({}): {}", cmd.get_program(), out.status, String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

fn unmount(dir: &Path, fuse: bool) {
    if !dir.exists() {
        return;
    }
    // a process the game left can keep it busy for a moment: detach it lazily then
    let ok = |c: &mut Command| c.stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    if fuse {
        for bin in ["fusermount3", "fusermount"] {
            if ok(Command::new(bin).arg("-u").arg(dir)) || ok(Command::new(bin).arg("-uz").arg(dir)) {
                return;
            }
        }
    } else if !ok(Command::new("umount").arg(dir)) {
        ok(Command::new("umount").arg("-l").arg(dir));
    }
}

#[cfg(unix)]
impl Mount {
    /// Mounts `image` read-only and an overlay over it whose writes go to
    /// `save_dir(image, saves)`.
    /// `suffix`: a later split screen instance's mount and writes, apart from the first's.
    pub fn new(image: &Path, saves: &Path, suffix: &str) -> Result<Mount> {
        let image = std::path::absolute(image)?;
        let base = mount_base(&image, suffix);
        let (lower, merged) = (base.join("lower"), base.join("merged"));
        let save = save_dir(&image, saves, suffix);
        let (upper, work) = (save.join("upper"), save.join("work"));
        let fuse = !is_root();
        let helper = if fuse { kernel_helper() } else { None };
        // left mounted by a launcher that was killed (the helper's kernel mounts too)
        if let Some(h) = &helper {
            let _ = helper_run(h, &["umount".as_ref(), merged.as_os_str(), lower.as_os_str()]);
        }
        unmount(&merged, fuse);
        unmount(&lower, fuse);
        // the kernel overlay's own work folder: it leaves root-owned entries in it, which
        // fuse-overlayfs could not use
        let kwork = save.join("kwork");
        for d in [&lower, &merged, &upper, &work] {
            std::fs::create_dir_all(d).with_context(|| format!("creating {}", d.display()))?;
        }
        if fuse {
            match read_only_folders(&image) {
                Ok(folders) => make_folders_writable(&folders, &upper),
                Err(e) => eprintln!("launcher: {e:#}"),
            }
        }
        if let Some(h) = &helper {
            std::fs::create_dir_all(&kwork).with_context(|| format!("creating {}", kwork.display()))?;
            let args = ["mount".as_ref(), image.as_os_str(), lower.as_os_str(), merged.as_os_str(), upper.as_os_str(), kwork.as_os_str()];
            match helper_run(h, &args) {
                Ok(()) => {
                    eprintln!("launcher: {} mounted on {} (kernel, writes in {})", image.display(), merged.display(), save.display());
                    return Ok(Mount { lower, merged, fuse: false, helper: helper.clone() });
                }
                Err(e) => eprintln!("launcher: no kernel mount ({}), FUSE", if e.is_empty() { "squashfs-mount failed" } else { &e }),
            }
        }
        let mount = Mount { lower, merged, fuse, helper: None };
        let options = overlay_options(&mount.lower, &upper, &work);
        if fuse {
            run(Command::new(squashfuse()).arg(&image).arg(&mount.lower))
                .context("mounting the image (install squashfuse, or run as root)")?;
            // the image's files as the user's: a non-root overlay cannot copy up a file of
            // another owner (an image packed on a NAS, uid 1026: Dream Raiders' EEPROM)
            let options = format!("{options},squash_to_uid={},squash_to_gid={},{FUSE_INO32}", ids().0, ids().1);
            run(Command::new("fuse-overlayfs").arg("-o").arg(&options).arg(&mount.merged))
                .context("mounting its overlay (install fuse-overlayfs, or run as root)")?;
        } else {
            run(Command::new("mount").args(["-t", "squashfs", "-o", "ro,loop"]).arg(&image).arg(&mount.lower))
                .context("mounting the image")?;
            run(Command::new("mount").args(["-t", "overlay", "overlay", "-o"]).arg(&options).arg(&mount.merged))
                .context("mounting its overlay")?;
        }
        eprintln!("launcher: {} mounted on {} (writes in {})", image.display(), mount.merged.display(), save.display());
        Ok(mount)
    }

    /// A dump folder with an overlay whose writes go to `save_dir(dir, saves, suffix)` (a later
    /// split screen instance: the first one plays in the folder itself). FUSE (fuse-overlayfs)
    /// unless root.
    pub fn folder(dir: &Path, saves: &Path, suffix: &str) -> Result<Mount> {
        let dir = std::path::absolute(dir)?;
        let base = mount_base(&dir, suffix);
        let merged = base.join("merged");
        let save = save_dir(&dir, saves, suffix);
        let (upper, work) = (save.join("upper"), save.join("work"));
        let fuse = !is_root();
        unmount(&merged, fuse);
        for d in [&merged, &upper, &work] {
            std::fs::create_dir_all(d).with_context(|| format!("creating {}", d.display()))?;
        }
        let options = overlay_options(&dir, &upper, &work);
        if fuse {
            let options = format!("{options},{FUSE_INO32}");
            run(Command::new("fuse-overlayfs").arg("-o").arg(&options).arg(&merged))
                .context("mounting the dump's overlay (install fuse-overlayfs, or run as root)")?;
        } else {
            run(Command::new("mount").args(["-t", "overlay", "overlay", "-o"]).arg(&options).arg(&merged))
                .context("mounting the dump's overlay")?;
        }
        eprintln!("launcher: {} with an overlay on {} (writes in {})", dir.display(), merged.display(), save.display());
        // (no lower mount of its own: an empty directory, removed with the others)
        Ok(Mount { lower: base.join("lower"), merged, fuse, helper: None })
    }

    /// The game dump (writable).
    pub fn dir(&self) -> &Path {
        &self.merged
    }
}

#[cfg(unix)]
impl Drop for Mount {
    fn drop(&mut self) {
        if let Some(h) = &self.helper {
            if let Err(e) = helper_run(h, &["umount".as_ref(), self.merged.as_os_str(), self.lower.as_os_str()]) {
                eprintln!("launcher: unmounting {}: {e}", self.merged.display());
            }
        } else {
            unmount(&self.merged, self.fuse);
            unmount(&self.lower, self.fuse);
        }
        let _ = std::fs::remove_dir(&self.merged);
        let _ = std::fs::remove_dir(&self.lower);
        // <image name>, then wal-squashfs when no other image is mounted
        for dir in self.lower.ancestors().skip(1).take(2) {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

#[cfg(windows)]
pub use win::Mount;

/// Windows: the image mounted as a drive letter by `mount.exe` (squashoverlay: WinFsp, the
/// image read in place, a writable overlay directory with OCI whiteouts), next to the launcher
/// or in the PATH. Unmounted by ending that process.
#[cfg(windows)]
mod win {
    use std::path::{Path, PathBuf};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use anyhow::{Context, Result, bail};
    use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;

    use super::save_dir;

    pub struct Mount {
        root: PathBuf,
        /// The image's save folder (its overlay `upper` inside, the in-place install's record).
        save: PathBuf,
        child: Child,
        /// mount.exe ends with the launcher, even a killed one (the drive unmounted)
        _job: Option<crate::process::Job>,
    }

    /// `mount.exe` (or `squashoverlay.exe`) next to the launcher, else the PATH's.
    fn program() -> PathBuf {
        let dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
        for name in ["mount.exe", "squashoverlay.exe"] {
            if let Some(p) = dir.as_ref().map(|d| d.join(name)).filter(|p| p.is_file()) {
                return p;
            }
        }
        PathBuf::from("mount.exe")
    }

    /// A drive letter no volume uses, from Z: down (the cabinets' D:, E:... stay free).
    fn free_letter() -> Option<char> {
        let used = unsafe { GetLogicalDrives() };
        (b'G'..=b'Z').rev().find(|l| used & (1 << (l - b'A')) == 0).map(|l| l as char)
    }

    impl Mount {
        /// `image` mounted with its writes in `<save_dir>/upper` (the folder Linux's overlay uses).
        pub fn new(image: &Path, saves: &Path, suffix: &str) -> Result<Mount> {
            let image = std::path::absolute(image)?;
            let save = save_dir(&image, saves, suffix);
            let upper = save.join("upper");
            std::fs::create_dir_all(&upper).with_context(|| format!("creating {}", upper.display()))?;
            // the previous launch's payloads and hidden files out of the overlay (not mounted)
            crate::rundir::undo_in_place(&save.join(crate::rundir::IN_PLACE_RECORD), &upper)?;
            let letter = free_letter().context("no free drive letter for the image")?;
            let drive = format!("{letter}:");
            let program = program();
            let mut command = Command::new(&program);
            command.arg("-drive").arg(&drive).arg("-overlay").arg(&upper);
            // mount.exe mounts a network drive (`\\mount\<letter>`), which Windows Defender's
            // exclusions can name (`\\mount\`: `win/defender.rs`), reported to the game as a
            // fixed disk. `WAL_MOUNT_NETWORK=0` (the launcher's environment): a local disk
            // (`-local`; its files are `\Device\Volume{<GUID>}\...` for Defender, a new GUID at
            // every mount: the exclusion `\Device\Volume{*}\*`). Either way the payload is told
            // the image's letter (WAL_MOUNT_DRIVE): an overlapped read of one of its files still
            // pending when ReadFile returns is completed before returning, the first read of a
            // file can be on either disk (Unreal Engine 4.12 games took it as an empty file:
            // "Invalid Json Token").
            let network = !std::env::var("WAL_MOUNT_NETWORK").is_ok_and(|v| v.trim() == "0");
            // `WAL_MOUNT_LOG=<file>` (the launcher's environment): mount.exe's debug log
            if let Ok(log) = std::env::var("WAL_MOUNT_LOG") {
                command.arg("-log").arg(log);
            }
            // the network drive: mount.exe's default (no argument: older versions' arguments)
            if !network {
                command.arg("-local");
            }
            // SAFETY: set before the game starts, no other thread reads it yet
            unsafe { std::env::set_var("WAL_MOUNT_DRIVE", letter.to_string()) };
            let mut child = command
                .arg(&image)
                .stdin(Stdio::null())
                .creation_flags(crate::wine::CREATE_NO_WINDOW)
                .spawn()
                .with_context(|| format!("starting {} (squashoverlay, needs WinFsp)", program.display()))?;
            let job = crate::process::Job::new().ok().filter(|j| j.adopt(&child));
            let root = PathBuf::from(format!("{drive}\\"));
            let start = Instant::now();
            while !root.is_dir() {
                if let Some(status) = child.try_wait()? {
                    bail!("{} ended ({status}) before mounting {} (is WinFsp installed?)", program.display(), image.display());
                }
                if start.elapsed() > Duration::from_secs(20) {
                    let _ = child.kill();
                    bail!("{} not mounted on {drive} after 20 s", image.display());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            eprintln!("launcher: {} mounted on {drive} (writes in {})", image.display(), upper.display());
            crate::defender::ensure_excluded(network);
            Ok(Mount { root, save, child, _job: job })
        }

        /// Split screen instances' dump folders: not mounted on Windows (each instance's run
        /// directory is its own).
        #[allow(dead_code)]
        pub fn folder(dir: &Path, _saves: &Path, _suffix: &str) -> Result<Mount> {
            bail!("{}: split screen instances are not supported on Windows yet", dir.display())
        }

        /// The game dump (writable).
        pub fn dir(&self) -> &Path {
            &self.root
        }

        /// The image's save folder: the game runs in the image itself (no run directory), the
        /// record of what the launcher installed in it written there (`rundir::install_in_place`).
        pub fn save_dir(&self) -> &Path {
            &self.save
        }
    }

    impl Drop for Mount {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            // the drive gone before the next launch reuses the letter
            let start = Instant::now();
            while self.root.is_dir() && start.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_dir_as_batocera() {
        let d = save_dir(Path::new("/userdata/roms/typex/Valve Limit R.squashfs"), Path::new("/userdata/saves"), "");
        assert_eq!(d, Path::new("/userdata/saves/typex/Valve Limit R"));
        let d = save_dir(Path::new("/userdata/roms/typex/Valve Limit R.squashfs"), Path::new("/userdata/saves"), "-2");
        assert_eq!(d, Path::new("/userdata/saves/typex/Valve Limit R-2"));
    }

    #[test]
    fn newest_version_is_the_default() {
        let names = [
            "v2.00.01", "v1.20.01", "v2.01.00", "v1.01.00", "v1.30.01", "v1.10.00", "v2.00.00", "v1.30.00", "v1.20.00",
        ];
        let files: Vec<DumpFile> = names
            .iter()
            .map(|v| {
                let folder = format!("BlazBlue Central Fiction (Japan) ({v})");
                DumpFile { id: "blazblue-central-fiction".into(), exe: format!("{folder}/game.exe"), file: format!("{folder}/x.windowsloader"), folder }
            })
            .collect();
        assert_eq!(newest(files.iter()).unwrap().folder, "BlazBlue Central Fiction (Japan) (v2.01.00)");
        let all = game_versions(&files, "blazblue-central-fiction");
        let order: Vec<&str> = all.iter().map(|k| k.rsplit_once("(v").unwrap().1.trim_end_matches(')')).collect();
        assert_eq!(order, ["2.01.00", "2.00.01", "2.00.00", "1.30.01", "1.30.00", "1.20.01", "1.20.00", "1.10.00", "1.01.00"]);
    }

    #[test]
    fn overlay_options_escape_commas() {
        let o = overlay_options(Path::new("/a,b"), Path::new("/u"), Path::new("/w"));
        assert_eq!(o, "lowerdir=/a\\,b,upperdir=/u,workdir=/w");
    }

    #[cfg(unix)]
    #[test]
    fn read_only_folders_writable_in_upper() {
        use std::os::unix::fs::PermissionsExt;
        let upper = std::env::temp_dir().join(format!("wal-upper-{}", std::process::id()));
        std::fs::create_dir_all(upper.join("a")).unwrap();
        std::fs::set_permissions(upper.join("a"), PermissionsExt::from_mode(0o555)).unwrap();
        std::fs::write(upper.join("gone"), "").unwrap();
        make_folders_writable(&["", "a", "a/b", "c/d", "gone"].map(PathBuf::from), &upper);
        for d in ["", "a", "a/b", "c/d"] {
            let m = std::fs::metadata(upper.join(d)).unwrap();
            assert!(m.is_dir() && m.permissions().mode() & 0o200 != 0, "{d}");
        }
        assert!(upper.join("gone").is_file());
        std::fs::remove_dir_all(&upper).unwrap();
    }

    /// `WAL_TEST_IMAGE=<image.squashfs>`: its read-only folders, against `WAL_TEST_READ_ONLY`.
    #[cfg(unix)]
    #[test]
    fn lists_read_only_folders() {
        let Some(image) = std::env::var_os("WAL_TEST_IMAGE") else { return };
        let Some(count) = std::env::var("WAL_TEST_READ_ONLY").ok().and_then(|n| n.parse::<usize>().ok()) else { return };
        let folders = read_only_folders(Path::new(&image)).unwrap();
        eprintln!("{folders:?}");
        assert_eq!(folders.len(), count);
    }

    #[test]
    fn selector_and_merged() {
        assert_eq!(split_selector("a/Set.squashfs#dark-awake"), ("a/Set.squashfs", Some("dark-awake")));
        assert_eq!(split_selector("a/Set.SQUASHFS#x"), ("a/Set.SQUASHFS", Some("x")));
        assert_eq!(split_selector("a/Set.squashfs"), ("a/Set.squashfs", None));
        assert_eq!(split_selector("a/Set.squashfs#"), ("a/Set.squashfs#", None));
        // a `#` in a folder name is not a selector
        assert_eq!(split_selector("C:/Games #1/game.windowsloader"), ("C:/Games #1/game.windowsloader", None));
        let f = |id: &str| DumpFile { id: id.into(), exe: "game.exe".into(), file: format!("{id}.windowsloader"), folder: String::new() };
        assert!(!is_merged(&[f("a")]));
        assert!(is_merged(&[f("a"), f("b")]));
        assert_eq!(game_suffix(&f("b"), 2), "@b");
        assert_eq!(game_suffix(&f("a"), 1), "");
        // versions of one game: a folder each, the newest by the number in its `(vX.XX)`
        let v = |folder: &str| DumpFile { folder: folder.into(), ..f("ccn") };
        let set = [v("Chaos Code (Japan) (v1.03.00)"), v("Chaos Code (Japan) (v2.11.00)"), v("Chaos Code (Japan) (v2.9)")];
        assert_eq!(newest(set.iter()).unwrap().folder, "Chaos Code (Japan) (v2.11.00)");
        assert_eq!(set[1].key(), "Chaos Code (Japan) (v2.11.00)");
        assert_eq!(f("ccn").key(), "ccn");
    }

    /// `WAL_TEST_IMAGE=<image.squashfs>`: its .windowsloader files.
    #[test]
    fn reads_image_dump_files() {
        let Some(image) = std::env::var_os("WAL_TEST_IMAGE") else { return };
        let files = dump_files(Path::new(&image)).unwrap();
        eprintln!("{files:?}");
        assert!(!files.is_empty());
    }
}
