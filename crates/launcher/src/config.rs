//! Game profiles: layered YAML (see `defaults.yaml` for the layers and every key).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_yaml_ng::{Mapping, Value};

/// `source -> target` table: physical input name -> virtual stick input name.
pub type MapTable = BTreeMap<String, String>;

pub const SYSTEM_PROFILES: &str = "systemprofiles";
pub const USER_PROFILES: &str = "userprofiles";
/// The common crosshair option (`1`/`0`), in `env`: a game profile setting it (its default)
/// can show crosshairs; the GUI's Common options and Batocera's CROSSHAIRS change it.
pub const CROSSHAIR_ENV: &str = "WAL_CROSSHAIR";
/// The picture's aspect kept (`1`) or stretched to the whole screen (`0`).
pub const KEEP_ASPECT_ENV: &str = "WAL_KEEP_ASPECT_RATIO";
/// A 4:3 game (`four_three`) stretched too: the payloads keep the others' 4:3 picture whatever
/// [`KEEP_ASPECT_ENV`]. Set by [`Profile::stretch_four_three`].
pub const STRETCH_43_ENV: &str = "WAL_STRETCH_43";
/// `userprofiles/` file of the GUI's global settings.
pub const SETTINGS: &str = "settings.yaml";
/// The game's sound level in percent (every game: the payload's audio session volume); the
/// GUI's Common options change it.
pub const VOLUME_ENV: &str = "WAL_VOLUME";
/// The common force feedback strength in percent (0: off) of the games with a wheel
/// ([`Profile::has_ffb`]): over every effect's own gain (`input.ffb`).
pub const FFB_ENV: &str = "WAL_FFB_STRENGTH";
/// The common vsync option (payload-common's `vsync.rs`, the Linux loader's `VSYNC`), native
/// Windows only.
pub const VSYNC_ENV: &str = "WAL_VSYNC";
/// The payload's pixel shader chain (`payload-common` shader.rs): the scaling, then the shader
/// (two GUI options; `WAL_SHADER` also takes a chain of any passes or .hlsl files).
pub const SCALING_ENV: &str = "WAL_SCALING";
pub const SCALINGS: [&str; 3] = ["0", "fsr", "sharp"];
pub const SHADER_ENV: &str = "WAL_SHADER";
pub const SHADERS: [&str; 4] = ["0", "crt", "crt-curved", "scanlines"];

/// Whether the payload runs a shader chain (`WAL_SCALING`, `WAL_SHADER` or `WAL_SHADER_FILE` set,
/// not off).
pub fn shader_on(env: &std::collections::BTreeMap<String, String>) -> bool {
    let on = |key: &str| env.get(key).is_some_and(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "0" | "none" | "off"));
    [SCALING_ENV, SHADER_ENV, "WAL_SHADER_FILE"].into_iter().any(on)
}
/// The common free play option (`1`/`0`, default `1`: `defaults.yaml`), for the systems whose
/// payload can set free play ([`FREEPLAY_SYSTEMS`]).
pub const FREEPLAY_ENV: &str = "WAL_FREEPLAY";
/// The cabinet link across PCs (`1`/`0`, default `0`: alone), in `env`: a game profile setting
/// it (a game whose payload can link its cabinets) gets the link's common options: this
/// cabinet's number ([`CABINET_ENV`], `auto` by default (`defaults.yaml`): the first cabinet
/// started is the master, 1) and the master's address ([`LINK_MASTER_ENV`], empty: found by its
/// announcements on the network).
pub const LINK_ENV: &str = "WAL_LINK";
pub const CABINET_ENV: &str = "WAL_CABINET";
pub const LINK_MASTER_ENV: &str = "WAL_LINK_MASTER";
/// How many cabinets race, for the games that read it at their start (their profile sets it,
/// its default).
pub const LINK_CABINETS_ENV: &str = "WAL_LINK_CABINETS";
pub const FREEPLAY_SYSTEMS: &[&str] = &["apm3", "konami", "segashell", "europar", "unis", "namcoes3", "seganu", "linuxloader"];
const DEFAULTS: &str = include_str!("defaults.yaml");

/// Graphics stack for old DirectDraw/D3D games.
/// The displayed name of a game's arcade system (its profile's `platform`, else its `system`),
/// None when unknown.
pub fn platform_name(platform: &str) -> Option<&'static str> {
    Some(match platform {
        "adrenaline" => "Adrenaline Amusements",
        "alls" => "Sega ALLS",
        "apm3" => "Sega APM3",
        "arcadepc" => "Other arcade PCs",
        "europar" => "Sega Europa-R",
        "gaelco" => "Gaelco",
        "globalvr" => "Global VR",
        "igs" => "IGS",
        "konami" => "Konami",
        "lindbergh" => "Sega Lindbergh",
        "namcoes1" => "Namco ES1",
        "namcoes3" => "Namco ES3",
        "namcon2" => "Namco N2",
        "nesica" => "Taito NESiCAxLive",
        "nesica2" => "Taito NESiCAxLive 2",
        "rawthrills" => "Raw Thrills",
        "ringedge" => "Sega RingEdge / RingWide",
        "ringedge2" => "Sega RingEdge 2",
        "seganu" => "Sega Nu",
        "segashell" => "Sega Amusements Shell PC",
        "tsunami" => "Tsunami",
        "typex" => "Taito Type X",
        "unis" => "UNIS",
        "wahlap" => "Wahlap",
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Graphics {
    Wine,
    D7vk,
    Dgvoodoo,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub system: String,
    /// The arcade system the GUI's filter lists the game under ([`platform_name`]), when not
    /// `system` (the Linux loader's games: Lindbergh, Raw Thrills...).
    #[serde(default)]
    pub platform: Option<String>,
    pub name: Option<String>,
    /// Work in progress, the game does not run: not in the GUI ([`listed_game_ids`]), not in the
    /// packages (`tools/copy-systemprofiles.sh`); the command line still launches it.
    #[allow(dead_code)]
    pub wip: bool,
    pub args: Vec<String>,
    /// More game arguments, after `args`, those of each yes / no option that is on (`"1"`):
    /// `{WAL_MY_OPTION: [+argument, "0"]}`.
    #[serde(default)]
    pub option_args: BTreeMap<String, Vec<String>>,
    /// Windows executables to run from the game directory before the game starts.
    pub pre_launch: Vec<String>,
    /// Programs started before the game and left running beside it (`<exe> [args]`).
    pub background: Vec<String>,
    pub background_wait_ms: u64,
    pub runner: String,
    pub runners_dir: PathBuf,
    /// A missing runner is downloaded into `runners_dir` (`wine/runner.rs`).
    pub runner_install: bool,
    pub prefix: PathBuf,
    /// Archive a new prefix is unpacked from (`<archive>.tar.gz`, `<archive>.version`), empty:
    /// the prefix's own.
    pub prefix_archive: PathBuf,
    pub payloads_dir: PathBuf,
    pub payload_install: Vec<String>,
    pub payload_loader: bool,
    pub wow64: bool,
    pub wine_debug: String,
    pub dxvk: bool,
    pub dxvk_from: String,
    pub graphics: Graphics,
    pub lib32_dirs: Vec<PathBuf>,
    pub lib64_dirs: Vec<PathBuf>,
    pub prefix_tricks: Vec<String>,
    pub tricks: Vec<String>,
    pub dll_overrides: BTreeMap<String, String>,
    pub hide: Vec<String>,
    /// Hidden under Wine (Linux) only: on Windows the dump's own DLLs come first.
    pub wine_hide: Vec<String>,
    pub reshade: bool,
    /// The game can run split screen (two linked instances, [`crate::split`]): the common
    /// option (`WAL_SPLITSCREEN`, the GUI's, Batocera's 2 PLAYERS SPLITSCREEN) applies to it.
    pub splitscreen: bool,
    /// A 4:3 game whose picture the loader can stretch: [`KEEP_ASPECT_ENV`] applies to it, its
    /// default the GUI's "Stretch 4:3 games" setting ([`stretch_43_setting`]).
    pub four_three: bool,
    /// [`Self::four_three`] on native Windows too; `false`: on Linux only, where gamescope
    /// stretches the whole picture (the Global VR frontends' web pages).
    pub four_three_windows: bool,
    pub reshade_files: Vec<String>,
    pub exe_fixed_base: bool,
    pub large_address_aware: bool,
    pub dep_off: bool,
    /// Native Windows: the `OutputAPI` of the game's `dgVoodoo.conf` (next to the executable).
    pub windows_dgvoodoo_output: Option<String>,
    /// Native Windows: DXVK rather than Windows' own Direct3D, from the runtimes folder when no
    /// runner has it.
    pub windows_dxvk: bool,
    pub readonly_sections: BTreeMap<String, Vec<String>>,
    pub gamescope: GamescopeConfig,
    pub files: BTreeMap<String, PathBuf>,
    pub initial_files: BTreeMap<String, PathBuf>,
    /// As `initial_files`, installed only when the file's folder has no file at all: the
    /// calibrated settings of a game that names each save after its date and reads the last
    /// written (one installed beside the player's saves would replace them).
    pub first_save_files: BTreeMap<String, PathBuf>,
    /// Cabinet drive letters mapped to persistent directories relative to the dump root.
    pub drives: BTreeMap<String, PathBuf>,
    /// Folders of C:\ the game uses by absolute path, linked to run directory folders.
    pub c_folders: BTreeMap<String, PathBuf>,
    /// Cabinet drive letters mapped to run directory folders (with the payloads).
    pub run_drives: BTreeMap<String, PathBuf>,
    /// Registry files (relative to the root) imported in the prefix before each launch.
    pub registry: Vec<PathBuf>,
    /// Font files of the dump (relative to its root) installed in the prefix.
    pub fonts: Vec<PathBuf>,
    pub env: BTreeMap<String, String>,
    /// Split screen drawn by the game itself, in one instance (Gundam: Spirits of Zeon's 2 player
    /// mode): the settings merged over the game's profile (under the user's) when
    /// `WAL_SPLITSCREEN` is on. No linked instances, 2 players.
    #[serde(default)]
    pub splitscreen_own: Mapping,
    /// Settings an option of the game brings, by its variable: merged over the game's profile
    /// (under the user's) when it is `"1"` (Battle Gear 4 Tuned's professional cabinet: its keys,
    /// its I/O boards, its patches).
    #[serde(default)]
    #[allow(dead_code)] // read from the YAML layers, before the profile is made
    pub option_settings: Mapping,
    /// Split screen (`WAL_SPLITSCREEN`): environment over `env`, by instance (`"2"`: the second's,
    /// a Banapass card of its own) or for each (`all`: no webcam).
    #[serde(default)]
    pub splitscreen_env: BTreeMap<String, BTreeMap<String, String>>,
    /// Environment over `env` for one version of the executable, by its MD5 (the versions of a
    /// merged image: a code patch is at another address in each).
    #[serde(default)]
    pub exe_env: BTreeMap<String, BTreeMap<String, String>>,
    /// Split screen: the executable of an instance (`"1"`), relative to the dump's root, in place
    /// of its `.windowsloader` one (Mario Party's center beside its satellites).
    #[serde(default)]
    pub splitscreen_exe: BTreeMap<String, String>,
    /// Split screen: the command line of an instance (`"1"`) in place of `args`.
    #[serde(default)]
    pub splitscreen_args: BTreeMap<String, Vec<String>>,
    /// Split screen: the instances no player plays (Mario Party's center): the players play the
    /// others, in order.
    #[serde(default)]
    pub splitscreen_playerless: Vec<u8>,
    /// Split screen: the players an instance can host (Mario Party's satellite PC: 2, its left
    /// and right screens). Above 1, `WAL_SPLITSCREEN_PLAYERS` counts the players: an instance
    /// hosting two gets `splitscreen_seats_args` and `splitscreen_seats_env`.
    #[serde(default)]
    pub splitscreen_seats: u8,
    #[serde(default)]
    pub splitscreen_seats_args: Vec<String>,
    #[serde(default)]
    pub splitscreen_seats_env: BTreeMap<String, String>,
    /// Split screen: the players' counts the GUI offers (empty: 2 to 4 instances).
    #[serde(default)]
    pub splitscreen_players: Vec<u8>,
    /// The game's own options for the GUI's Options tab (its environment variables).
    #[serde(default)]
    pub options: Vec<OptionGroup>,
    pub native_map: BTreeMap<String, String>,
    pub controls: BTreeMap<String, String>,
    pub squashfs_saves: PathBuf,
    /// The user's bezel folder ([`crate::bezels`]), empty: none.
    pub bezels_dir: PathBuf,
    pub port: u16,
    pub input: InputConfig,
    /// The Linux loader's games (system `linuxloader`, [`crate::linuxloader`]).
    pub linuxloader: LinuxLoaderConfig,

    /// Game executable, Windows path (`Z:\...`), from the dump's `.windowsloader` file.
    /// Empty when the profile was loaded by id (`show`, `input-test`).
    #[serde(skip)]
    pub exe: String,
    /// Folder levels between the dump root and the executable.
    #[serde(skip)]
    pub exe_depth: usize,
    /// The folder chosen, when the dump's root is a folder of it: its `c_folders` may be there.
    #[serde(skip)]
    pub outer_root: Option<PathBuf>,
    /// Directory the relative paths are resolved from.
    #[serde(skip)]
    pub root: PathBuf,
    /// Profile id: `<system>/<game>`.
    #[serde(skip)]
    pub id: String,
    /// Files merged, in order.
    #[serde(skip)]
    pub sources: Vec<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GamescopeConfig {
    pub enabled: bool,
    pub bin: PathBuf,
    pub width: u32,
    pub height: u32,
    pub args: Vec<String>,
    /// Gamescope only on a screen narrower than `width` x `height` (a 4:3 screen for a 16:9
    /// game), the game's own window on the others.
    pub narrow_screen_only: bool,
}

/// The Linux loader running a game of system `linuxloader` (no Wine).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinuxLoaderConfig {
    /// The Linux loader program, relative to the root (Windows: `.exe` added).
    pub bin: PathBuf,
    /// Where each game's generated configuration is written (`<run_dir>/<game>`).
    pub run_dir: PathBuf,
    /// More Linux loader arguments, before the game's own (`-t`: test mode).
    pub args: Vec<String>,
    /// A game the Linux loader does not run (its own program, a shim preloaded): this command
    /// instead, `{game}` the ELF's folder, `{dump}` the dump root, `{exe}` the ELF, `{loader}`
    /// the Linux loader's folder, `{library_path}` the library path. []: the Linux loader.
    pub command: Vec<String>,
    /// On Windows, `command`'s place when set (`[]`: the Linux loader, whose Windows build runs
    /// the FreeBSD games itself).
    pub windows_command: Option<Vec<String>>,
    /// That command's folder (the same placeholders); empty: the ELF's.
    pub command_dir: String,
    /// Its configuration file's sections, `KEY: value` (scalars), `{VAR}` from `env`; a `null`
    /// value leaves the key out.
    pub ini: BTreeMap<String, BTreeMap<String, Value>>,
    /// On Windows, over `ini` (its keys replaced, `null` removing one).
    pub windows_ini: BTreeMap<String, BTreeMap<String, Value>>,
    /// Folders first on its `LD_LIBRARY_PATH`, in order: `{game}` the ELF's folder, `{dump}`
    /// the dump root, relative paths from the root; the missing ones left out.
    pub library_path: Vec<String>,
    /// A game's own library folders (the profile's), before `library_path` (the system's,
    /// which a profile keeps), the same placeholders.
    pub library_path_first: Vec<String>,
    /// A game's own library folders searched after `library_path`.
    pub library_path_last: Vec<String>,
    /// The folder of the dongle's recorded answers, next to the ELF, of a game that cannot run
    /// without them: missing or empty, the game is not started. Empty: none needed.
    pub dongle_answers: String,
    /// Its environment besides the profile's `env` (the Linux loader's games only: a system's
    /// Mesa and PipeWire paths).
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputConfig {
    pub deadzone: i16,
    pub stick_as_dpad: bool,
    /// The machine's gamepad button layout moves the 8 panel buttons (false: the table's
    /// buttons are physical choices, a trigger to fire).
    pub pad_layout: bool,
    pub exit_combo: Vec<String>,
    pub exit_keys: Vec<String>,
    pub gamepad: MapTable,
    pub wheel: MapTable,
    /// The game's steering lock, degrees: a calibrated wheel steers its full left and right
    /// over this much of its rotation (`wheels.rs`).
    pub wheel_lock: u32,
    pub keyboard_enabled: bool,
    pub keyboard: BTreeMap<String, MapTable>,
    pub keyboard_ramp_ms: u32,
    pub guns_enabled: bool,
    pub guns_mouse: bool,
    pub guns_grab: bool,
    pub guns_mice: usize,
    pub mouse_screen: [u32; 2],
    /// Sinden guns' aim steadied while held still (Windows, `aim_filter.rs`).
    pub gun_smoothing: bool,
    pub mouse_wrap: bool,
    pub touch: bool,
    pub gun: MapTable,
    /// The pointer axes (`[rx, ry]`: the gun's x and y) as a position the gamepads' sticks
    /// push (`[]`: off), across the whole axis in `pad_pointer_ms` at full tilt.
    pub pad_pointer: Vec<String>,
    pub pad_pointer_ms: u32,
    /// The game's own player order, before every game's (`players.rs`): gamepads and virtual
    /// gamepads, then lightguns and mice.
    pub players: crate::players::Priority,
    pub pointers: crate::players::Priority,
    pub devices: BTreeMap<String, DeviceConfig>,
    pub ffb: FfbConfig,
}

#[derive(Debug, Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct FfbConfig {
    pub enabled: bool,
    pub gain: u32,
    pub invert: bool,
    /// Each kind of effect's own gain, percent (0..=200).
    #[serde(default = "percent_100")]
    pub gain_constant: u32,
    #[serde(default = "percent_100")]
    pub gain_spring: u32,
    #[serde(default = "percent_100")]
    pub gain_damper: u32,
    #[serde(default = "percent_100")]
    pub gain_vibration: u32,
    /// Gamepads: a held constant force fades out of the rumble in about this time (ms), its
    /// sudden changes stay; 0: the rumble as hard as the force, as long as it is held.
    #[serde(default)]
    pub pad_fade_ms: u32,
}

fn percent_100() -> u32 {
    100
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceConfig {
    pub player: Option<usize>,
    #[serde(default)]
    pub raw: bool,
    #[serde(default)]
    pub map: MapTable,
}

/// A group of a game's own options, declared in its system profile (`options`): the GUI's
/// Options tab lists them under its title, the values in the profile's `env`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionGroup {
    /// The group's title (omitted: an untitled group).
    #[serde(default)]
    pub title: Option<String>,
    pub options: Vec<GameOption>,
}

/// A game's own option, declared in its system profile: an environment variable (`env`)
/// the GUI's Options tab edits, saved to the user profile when it differs from the game's
/// default.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameOption {
    /// The environment variable the option is stored in.
    pub key: String,
    /// The GUI's label (the variable's name when omitted).
    #[serde(default)]
    pub label: Option<String>,
    /// The GUI's control (omitted: a text field).
    #[serde(default = "default_option_kind")]
    pub kind: OptionKind,
    /// The values a `choice` offers.
    #[serde(default)]
    pub choices: Vec<String>,
    /// A `number`'s range (both set: a slider).
    #[serde(default)]
    pub min: Option<i32>,
    #[serde(default)]
    pub max: Option<i32>,
    /// The GUI's hover text.
    #[serde(default)]
    pub description: Option<String>,
}

fn default_option_kind() -> OptionKind {
    OptionKind::Text
}

/// The GUI control of a game's own option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionKind {
    /// A free text field.
    Text,
    /// A checkbox ("1" on, "0" off).
    Bool,
    /// A number (a slider between `min` and `max` when both are set).
    Number,
    /// One of `choices`.
    Choice,
}

/// Marks the default keyboard's panel keys (`b1`-`b8`) in a defaults value, so that after the
/// layers are merged a key no layer set is told from one a layer set (even to the same button).
const PANEL_MARK: &str = "panel:";

/// `defaults.yaml` parsed, its keyboard panel keys marked ([`PANEL_MARK`]).
pub(crate) fn defaults_value() -> Value {
    let mut v: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
    if let Some(Value::Mapping(players)) = v.get_mut("input").and_then(|i| i.get_mut("keyboard")) {
        for (_, table) in players.iter_mut() {
            let Value::Mapping(table) = table else { continue };
            for (_, target) in table.iter_mut() {
                if let Value::String(t) = target
                    && t.strip_prefix('b').and_then(|n| n.parse::<usize>().ok()).is_some_and(|n| (1..=crate::pad_layout::POSITIONS).contains(&n))
                {
                    *t = format!("{PANEL_MARK}{t}");
                }
            }
        }
    }
    v
}

/// The keyboard's panel keys follow the game's gamepad table: a key no layer set (still marked
/// with its default panel button, `b1`-`b8`: the same positions as the gamepad's reference
/// layout, Left Ctrl = top 1 = `x`) takes what the gamepad table gives that position (KOF: Left
/// Shift, bottom 1, light kick as the pad's A). Keys a layer set, positions the gamepad table
/// leaves out, and gamepad entries driving an axis keep the keyboard's entry. Only a table of
/// panel positions: not for a game whose gamepad buttons are physical choices (`pad_layout:
/// false`) or drive an axis (a racing game's triggers as pedals), as the machine's button
/// layout ([`crate::pad_layout`]); there the marked keys are their default buttons.
fn keyboard_follows_gamepad(input: &mut InputConfig) {
    let positional = input.pad_layout && !crate::pad_layout::uses_axis(&input.gamepad);
    let gamepad = input.gamepad.clone();
    for table in input.keyboard.values_mut() {
        for target in table.values_mut() {
            let Some(default) = target.strip_prefix(PANEL_MARK).map(str::to_string) else { continue };
            *target = default.clone();
            let Some(n) = default.strip_prefix('b').and_then(|n| n.parse::<usize>().ok()) else { continue };
            if !positional {
                continue;
            }
            let source = crate::pad_layout::REFERENCE[n - 1];
            let Some(pad) = gamepad.iter().find(|(s, _)| crate::pad_layout::canonical(s) == Some(source)).map(|(_, t)| t) else {
                continue;
            };
            let axis = pad.split(',').any(|t| matches!(crate::mapping::parse_target(t.trim()), Some(crate::mapping::Target::Axis { .. })));
            if !axis {
                *target = pad.clone();
            }
        }
    }
}

/// Deep merge: maps key by key, anything else replaced.
pub(crate) fn merge(base: &mut Value, over: Value) {
    match (base, over) {
        (Value::Mapping(b), Value::Mapping(o)) => {
            for (k, v) in o {
                match b.get_mut(&k) {
                    Some(slot) => merge(slot, v),
                    None => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (slot, v) => *slot = v,
    }
}

/// `base` (a game's profile over the defaults) with the user's layers (`over`) over it, and
/// between them the settings of the profile's options these layers leave on ([`with_options`]).
fn merge_layers(base: Value, over: Vec<Value>) -> Value {
    let mut value = with_options(base, &over);
    over.into_iter().for_each(|o| merge(&mut value, o));
    value
}

/// `base` with the settings its options bring over it, as the layers `over` leave these options:
/// `splitscreen_own` (split screen on), `option_settings` (each option set to `"1"`).
fn with_options(mut base: Value, over: &[Value]) -> Value {
    let option = |key: &str| {
        over.iter().rev().chain([&base]).find_map(|v| v.get("env")?.get(key)).and_then(Value::as_str).map(str::to_string)
    };
    let mut settings = Vec::new();
    if crate::split::is_on(option(crate::split::ENV).as_deref()) {
        settings.extend(base.get("splitscreen_own").cloned());
    }
    if let Some(by_option) = base.get("option_settings").and_then(Value::as_mapping) {
        for (key, layer) in by_option {
            if key.as_str().and_then(option).is_some_and(|v| v.trim() == "1") {
                settings.push(layer.clone());
            }
        }
    }
    for layer in settings.into_iter().filter(Value::is_mapping) {
        merge(&mut base, layer);
    }
    base
}

fn read_yaml(path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let v: Value = serde_yaml_ng::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(if v.is_null() { Value::Mapping(Mapping::new()) } else { v })
}

/// Extension of the file at the root of a game dump: `<gameid>.windowsloader`, whose first line
/// is the game executable's path relative to the dump root (`/` or `\\`).
pub const DUMP_EXT: &str = "windowsloader";
/// The Linux loader's games' file instead (system `linuxloader`): `<gameid>.linuxloader`, the
/// game's ELF path relative to the dump root, the same way.
pub const LINUX_DUMP_EXT: &str = "linuxloader";

/// A dump file's extension (`windowsloader` or `linuxloader`).
pub fn is_dump_ext(ext: &std::ffi::OsStr) -> bool {
    ext.eq_ignore_ascii_case(DUMP_EXT) || ext.eq_ignore_ascii_case(LINUX_DUMP_EXT)
}

/// The dump file's extension of game `slug` (a game id without its system): `.linuxloader`
/// when it is a Linux loader game (`systemprofiles/linuxloader/<slug>.yaml`).
pub fn game_dump_ext(root: &Path, slug: &str) -> &'static str {
    let linux = root.join(SYSTEM_PROFILES).join(crate::linuxloader::SYSTEM).join(format!("{slug}.yaml"));
    if linux.is_file() { LINUX_DUMP_EXT } else { DUMP_EXT }
}

/// The dump file's extension of a game of `system`.
pub fn dump_ext(system: &str) -> &'static str {
    if system == crate::linuxloader::SYSTEM { LINUX_DUMP_EXT } else { DUMP_EXT }
}

/// A game dump, found from its directory or its `.windowsloader` file.
#[derive(Debug)]
pub struct Dump {
    /// Game id: the system profile `systemprofiles/<system>/<id>.yaml`.
    pub id: String,
    /// Dump root (the `.windowsloader` file's directory), absolute.
    pub root: PathBuf,
    /// Executable path relative to the root.
    pub exe: PathBuf,
    /// From a `.linuxloader` file (a Linux loader game).
    pub linux: bool,
}

impl Dump {
    /// `arg` is a dump directory (with one `.windowsloader` file) or the file itself;
    /// `None` when it is neither (a profile id).
    pub fn find(arg: &str) -> Result<Option<Dump>> {
        let path = Path::new(arg);
        let file = if path.is_dir() {
            let mut found: Vec<PathBuf> = std::fs::read_dir(path)
                .with_context(|| format!("reading {arg}"))?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && p.extension().is_some_and(is_dump_ext))
                .collect();
            match found.len() {
                1 => found.remove(0),
                0 => bail!("{arg}: no <gameid>.{DUMP_EXT} (or .{LINUX_DUMP_EXT}) file in this game dump"),
                _ => bail!("{arg}: several dump files: {found:?}"),
            }
        } else if path.is_file() && path.extension().is_some_and(is_dump_ext) {
            path.to_path_buf()
        } else {
            return Ok(None);
        };
        let file = std::path::absolute(&file)?;
        let id = file.file_stem().context("dump file name")?.to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
        let rel = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .with_context(|| format!("{}: no executable path", file.display()))?;
        let exe: PathBuf = rel.split(['/', '\\']).filter(|c| !c.is_empty() && *c != ".").collect();
        if exe.components().any(|c| !matches!(c, Component::Normal(_))) {
            bail!("{}: {rel:?} must be a path inside the dump", file.display());
        }
        let root = file.parent().context("dump root")?.to_path_buf();
        let linux = file.extension().is_some_and(|e| e.eq_ignore_ascii_case(LINUX_DUMP_EXT));
        // a missing executable may be a profile file (a player the dump lacks): checked at launch
        Ok(Some(Dump { id, root, exe, linux }))
    }
}

/// Where `systemprofiles/` is: `--root`, else the current directory, else next to the
/// launcher (its directory or the one above, e.g. `dist/..`).
pub fn profiles_root(root: Option<&Path>) -> Result<PathBuf> {
    if let Some(r) = root {
        return Ok(std::path::absolute(r)?);
    }
    let cwd = std::env::current_dir()?;
    let mut candidates = vec![cwd.clone()];
    if let Ok(exe) = std::env::current_exe() {
        candidates.extend(exe.ancestors().skip(1).take(2).map(Path::to_path_buf));
    }
    Ok(candidates.into_iter().find(|d| d.join(SYSTEM_PROFILES).is_dir()).unwrap_or(cwd))
}

impl Profile {
    /// The files hidden on this platform: `hide`, and `wine_hide` under Wine (Linux).
    pub fn hidden(&self) -> impl Iterator<Item = &String> {
        self.hide.iter().chain(self.wine_hide.iter().filter(|_| cfg!(unix)))
    }

    /// Loads the profile of a game dump (its directory or `<gameid>.windowsloader` file): the
    /// game id selects `systemprofiles/<system>/<id>.yaml` (+ `userprofiles/`), the dump gives
    /// the executable. A game id (`<id>` or `<system>/<id>`) loads the profile alone.
    /// `extra`: more layers merged last (`--profile`, e.g. a frontend's per-game options).
    pub fn load(arg: &str, root: Option<&Path>, extra: &[PathBuf]) -> Result<Profile> {
        let root = profiles_root(root)?;
        let Some(mut dump) = Dump::find(arg)? else {
            return Profile::load_id(arg.trim_end_matches(".yaml"), &root, extra);
        };
        let mut profile = Profile::load_id(&dump.id, &root, extra)?;
        // the marker of the game's loader: a Linux loader game's .linuxloader, the others'
        // .windowsloader
        let linux = profile.system == crate::linuxloader::SYSTEM;
        if dump.linux != linux {
            let ext = dump_ext(&profile.system);
            bail!("{}: a game of system {}: its dump file is {}.{ext}", profile.id, profile.system, dump.id);
        }
        // the dump file written in a folder of the dump, not at its root: the payload and the
        // profile's files went to the wrong folders (Street Fighter V's WindowsNoEditor: its I/O
        // library not replaced, no input)
        let index = crate::exe_index::load(&root).unwrap_or_default();
        if let Some((above, exe)) = crate::exe_index::root_above(&index, &dump.id, &dump.root, &dump.exe) {
            eprintln!("launcher: the dump's root is {}, not {}", above.display(), dump.root.display());
            (dump.root, dump.exe) = (above, exe);
        } else if profile.payload_install.iter().any(|p| p.contains('/')) {
            // the dump in a folder of the one chosen (game\WindowsNoEditor beside Patch): the
            // payload went to WindowsNoEditor, not read by the game (issue #175). Only the games
            // whose payload has its place in the dump: the others work, their saves stay there
            if let Some((below, exe)) = crate::exe_index::root_below(&index, &dump.id, &dump.root, &dump.exe) {
                eprintln!("launcher: the dump's root is {}, not {}", below.display(), dump.root.display());
                profile.outer_root = Some(std::mem::replace(&mut dump.root, below));
                dump.exe = exe;
            }
        }
        let exe = dump.root.join(&dump.exe);
        // Wine's Z: drive is the Linux root; on Windows the path itself
        profile.exe = if cfg!(windows) { exe.display().to_string() } else { format!("Z:{}", exe.display()) }.replace('/', "\\");
        profile.exe_depth = dump.exe.components().count() - 1;
        // this version of the executable's own settings
        if !profile.exe_env.is_empty()
            && let Ok(md5) = crate::exe_index::file_md5(&exe)
            && let Some((_, env)) = profile.exe_env.iter().find(|(k, _)| k.eq_ignore_ascii_case(&md5))
        {
            let env = env.clone();
            profile.env.extend(env);
        }
        Ok(profile)
    }

    /// The profile of game id `<id>` (searched in every system) or `<system>/<id>`.
    fn load_id(id: &str, root: &Path, extra: &[PathBuf]) -> Result<Profile> {
        let layers = Layers::load(id, root)?;
        let mut over = Vec::new();
        let mut sources = layers.sources;
        if layers.user_path.exists() {
            over.push(layers.user);
            sources.push(layers.user_path);
        }
        for layer in extra {
            if layer.exists() {
                over.push(read_yaml(layer)?);
                sources.push(layer.clone());
            }
        }
        Profile::from_value(merge_layers(layers.base, over), root, &layers.id, sources)
    }

    /// The profile of merged layers.
    pub fn from_value(value: Value, root: &Path, id: &str, sources: Vec<PathBuf>) -> Result<Profile> {
        if value.get("system").is_none_or(Value::is_null) {
            bail!("profile {id}: 'system' is not set (in {sources:?})");
        }
        let mut profile: Profile =
            serde_yaml_ng::from_value(value).with_context(|| format!("profile {id} (from {sources:?})"))?;
        profile.root = root.to_path_buf();
        profile.id = id.to_string();
        profile.sources = sources;
        let on = |key: &str| profile.env.get(key).is_some_and(|v| v == "1");
        let more = profile.option_args.iter().filter(|(key, _)| on(key)).flat_map(|(_, args)| args);
        profile.args = profile.args.iter().chain(more).map(|a| expand_env(a, &profile.env)).collect();
        // a source chosen by an option (Sega Rally 2's aspect ratio file, read before the payload)
        for src in profile.files.values_mut() {
            *src = PathBuf::from(expand_env(&src.to_string_lossy(), &profile.env));
        }
        profile.add_common_options();
        profile.stretch_four_three();
        profile.apply_ffb_strength();
        keyboard_follows_gamepad(&mut profile.input);
        Ok(profile)
    }

    /// The game sends force feedback, as far as its profile tells: its `lx` control named as a
    /// steering one (the other games' is a gun's aim, a stick, a touch position), or a force
    /// feedback setting of its own.
    fn has_ffb(&self) -> bool {
        let steering = |name: &String| {
            let name = name.to_ascii_lowercase();
            ["wheel", "steer", "handle", "flight stick"].iter().any(|w| name.contains(w))
        };
        self.uses("lx") && self.controls.get("lx").is_some_and(steering)
            || self.env.iter().any(|(k, v)| k != FFB_ENV && k.contains("_FFB") && v != "0")
    }

    /// A 4:3 game with the aspect not kept: what stretches its picture to the whole screen.
    fn stretch_four_three(&mut self) {
        if !self.four_three || self.env.get(KEEP_ASPECT_ENV).is_none_or(|v| v.trim() != "0") {
            return;
        }
        self.env.insert(STRETCH_43_ENV.into(), "1".into());
        // a window of the picture's rectangle: the whole screen
        if let Some(size) = self.env.get_mut("WAL_WINDOW_SIZE").filter(|v| v.trim() == "aspect") {
            *size = "picture".into();
        }
        // a desktop of the game's own, fitted on the screen: stretched over it
        if self.env.contains_key("WAL_DESKTOP_SIZE") {
            self.env.entry("WAL_DESKTOP_STRETCH".into()).or_insert_with(|| "1".into());
        }
        // Linux: a fullscreen device's picture is scaled by Wine, its aspect always kept: its
        // window a borderless one over the screen, as on native Windows (`win/host.rs`)
        let sized = ["WAL_D3D9_WINDOWED_SIZE", "WAL_GL_SIZE", "WAL_GL_CORNER"].iter().any(|k| self.env.contains_key(*k));
        if !sized && self.system != crate::linuxloader::SYSTEM {
            self.env.entry("WAL_D3D_BORDERLESS".into()).or_insert_with(|| "1".into());
        }
    }

    /// [`FFB_ENV`] over the effects' gains, not the overall one: a wheel's driver keeps that one
    /// (`FF_GAIN`) after the game, a 0 would leave the wheel without force in other programs.
    fn apply_ffb_strength(&mut self) {
        let Some(strength) = self.env.get(FFB_ENV).and_then(|v| v.trim().parse::<u32>().ok()) else { return };
        let ffb = &mut self.input.ffb;
        for gain in [&mut ffb.gain_constant, &mut ffb.gain_spring, &mut ffb.gain_damper, &mut ffb.gain_vibration] {
            *gain = (*gain).min(200) * strength.min(100) / 100;
        }
    }

    /// The common options of the games able to use them, for the GUI's Options tab (unless the
    /// game declares the option itself, with its own label): the crosshairs of the games whose
    /// profile sets [`CROSSHAIR_ENV`] (their default), free play for [`FREEPLAY_SYSTEMS`], the
    /// cabinet link of the games whose profile sets [`LINK_ENV`], the volume ([`VOLUME_ENV`]) for
    /// every game.
    fn add_common_options(&mut self) {
        let declared = |key: &str| self.options.iter().flat_map(|g| &g.options).any(|o| o.key == key);
        let option = |key: &str, label: &str, description: &str| GameOption {
            key: key.into(),
            label: Some(label.into()),
            kind: OptionKind::Bool,
            choices: Vec::new(),
            min: None,
            max: None,
            description: Some(description.into()),
        };
        let mut common = Vec::new();
        if self.env.contains_key(CROSSHAIR_ENV) && !declared(CROSSHAIR_ENV) {
            common.push(option(
                CROSSHAIR_ENV,
                "Crosshairs",
                "Each player's crosshair shown where the gun (or mouse) aims. Batocera: CROSSHAIRS in the \
                 game's advanced settings.",
            ));
        }
        if self.four_three && !declared(KEEP_ASPECT_ENV) {
            common.push(option(
                KEEP_ASPECT_ENV,
                "Keep aspect ratio",
                "The game's 4:3 picture with its aspect kept, black bars on a wider screen. Off: stretched to \
                 the whole screen. Its default for every 4:3 game: \"Stretch 4:3 games\" at the top of the window. \
                 Batocera: KEEP ASPECT RATIO in the game's advanced settings.",
            ));
        }
        if FREEPLAY_SYSTEMS.contains(&self.system.as_str()) && !declared(FREEPLAY_ENV) {
            common.push(option(
                FREEPLAY_ENV,
                "Free play",
                "Games start without coins (off: insert coins). Batocera: FREE PLAY in the game's advanced \
                 settings.",
            ));
        }
        if self.env.contains_key(LINK_ENV) && !declared(LINK_ENV) {
            common.push(option(
                LINK_ENV,
                "Cabinet link",
                "Races or matches between cabinets on other PCs of the network, each running this game. Off: \
                 this cabinet plays alone.",
            ));
            common.push(GameOption {
                kind: OptionKind::Choice,
                choices: ["auto", "1", "2", "3", "4", "5", "6", "7", "8"].map(String::from).to_vec(),
                ..option(
                    CABINET_ENV,
                    "Cabinet number",
                    "Auto: the first cabinet started is the master (1) and announces itself on the network, \
                     the others find it and get the next numbers (2, 3...). 1: always the master; 2 to 8: \
                     joins the master as that cabinet.",
                )
            });
            if self.env.contains_key(LINK_CABINETS_ENV) {
                common.push(GameOption {
                    kind: OptionKind::Number,
                    min: Some(2),
                    max: Some(8),
                    ..option(
                        LINK_CABINETS_ENV,
                        "Cabinets in the link",
                        "How many cabinets race together, the same on each (the game reads it at its start, \
                         before the others have joined).",
                    )
                });
            }
            common.push(GameOption {
                kind: OptionKind::Text,
                ..option(
                    LINK_MASTER_ENV,
                    "Master cabinet IP",
                    "The master cabinet's address (its PC's, e.g. 192.168.1.20). Empty: found on the network \
                     (the master announces itself); set it when the network does not pass broadcasts.",
                )
            });
        }
        if !self.splitscreen_own.is_empty() && !declared(crate::split::ENV) {
            common.push(GameOption {
                kind: OptionKind::Choice,
                choices: crate::split::MODES[..2].iter().map(|m| m.to_string()).collect(),
                ..option(
                    crate::split::ENV,
                    "Split screen",
                    "The game's own 2 player mode: the two players' screens side by side (vertical), a gun \
                     each. Off: one screen. Batocera: SPLITSCREEN in the game's advanced settings.",
                )
            });
        } else if self.splitscreen && !declared(crate::split::ENV) {
            common.push(GameOption {
                kind: OptionKind::Choice,
                choices: crate::split::MODES.iter().map(|m| m.to_string()).collect(),
                ..option(
                    crate::split::ENV,
                    "Split screen",
                    "Two players on this PC, each in an instance of the game of their own, linked as two \
                     cabinets: player 1's controls play the first, player 2's the second. vertical: side by \
                     side; horizontal: one above the other; monitors: each on a monitor of its own (the \
                     primary monitor player 1's); overlay (Mario Party): the satellites' screens in rows, \
                     the roulette over them while a ball rolls. Off: one game.",
                )
            });
            let choices: Vec<u8> =
                if self.splitscreen_players.is_empty() { (2..=crate::split::MAX).collect() } else { self.splitscreen_players.clone() };
            common.push(GameOption {
                kind: OptionKind::Choice,
                choices: choices.iter().map(|n| n.to_string()).collect(),
                ..option(
                    crate::split::PLAYERS_ENV,
                    "Split screen players",
                    "How many players (instances of the game, linked cabinets): 3 or 4 share the screen in a \
                     2x2 grid (monitors: the players shared out among the monitors).",
                )
            });
        }
        if !declared(VOLUME_ENV) {
            common.push(GameOption {
                kind: OptionKind::Number,
                min: Some(0),
                max: Some(100),
                ..option(VOLUME_ENV, "Volume", "The game's sound level in percent (all its sounds, music and videos).")
            });
        }
        if self.has_ffb() && !declared(FFB_ENV) {
            common.push(GameOption {
                kind: OptionKind::Number,
                min: Some(0),
                max: Some(100),
                ..option(
                    FFB_ENV,
                    "Force feedback strength",
                    "How hard the game's forces play on the wheel (on a gamepad: its rumble), in percent. 0: off.",
                )
            });
        }
        // (Wine: DXVK and the driver do it)
        if cfg!(windows) && !declared(VSYNC_ENV) {
            common.push(option(
                VSYNC_ENV,
                "VSync",
                "Each frame shown on a refresh of the screen: no tearing, a little more input lag. Off: \
                 as the game asks.",
            ));
        }
        if !declared(SCALING_ENV) {
            common.push(GameOption {
                kind: OptionKind::Choice,
                choices: SCALINGS.map(String::from).to_vec(),
                ..option(
                    SCALING_ENV,
                    "Scaling",
                    "How the picture is scaled to the screen (Direct3D 8, 9 and 11 games). fsr: AMD FSR 1 \
                     upscaling and sharpening (3D games drawn at a low resolution); sharp: crisp square pixels \
                     (2D pixel art). 0: the plain stretch.",
                )
            });
            common.push(GameOption {
                kind: OptionKind::Number,
                min: Some(0),
                max: Some(100),
                ..option("WAL_FSR_SHARPNESS", "FSR sharpness", "FSR's sharpening in percent (100: the sharpest, 0: the softest).")
            });
            common.push(GameOption {
                kind: OptionKind::Choice,
                choices: SHADERS.map(String::from).to_vec(),
                ..option(
                    SHADER_ENV,
                    "Shader",
                    "A shader after the scaling (Direct3D 8, 9 and 11 games). crt: a CRT tube (scanlines, glow, aperture grille; it redraws \
                     the game's pixels, FSR's detail mostly lost); crt-curved: a curved tube (guns aim slightly \
                     off near its edges); scanlines: dark lines between the game's lines (FSR's detail kept). 0: off.",
                )
            });
            common.push(GameOption {
                kind: OptionKind::Choice,
                choices: ["auto", "224", "240", "288", "360", "480", "540"].map(String::from).to_vec(),
                ..option(
                    "WAL_CRT_LINES",
                    "CRT lines",
                    "The scanlines of the CRT shaders: auto (the game's lines; a high resolution game shown \
                     as fewer, full HD as 360, else its scanlines are too fine to see), or a count.",
                )
            });
            common.push(GameOption {
                kind: OptionKind::Text,
                ..option(
                    "WAL_SHADER_FILE",
                    "Custom shader file (optional)",
                    "Not needed for the CRT shaders above. An HLSL pass of your own after them (its path): it defines float4 effect(float2 \
                     uv) and reads the picture with Source(uv) (see payload-common's shader.rs). Empty: none.",
                )
            });
        }
        if !declared(crate::net_outputs::ENV) {
            common.push(option(
                crate::net_outputs::ENV,
                "Network outputs",
                "The cabinet's lamps, gun recoil and drive board sent on the network as MAME does, for \
                 MAMEHooker, BackForceFeeder or any tool reading MAME's network outputs (TCP port below; \
                 the game's name in mame_start).",
            ));
            common.push(GameOption {
                kind: OptionKind::Number,
                min: Some(1024),
                max: Some(65535),
                ..option(crate::net_outputs::PORT_ENV, "Outputs port", "The network outputs' TCP port (MAME's: 8000).")
            });
            for (key, label, description) in [
                ("WAL_OUTPUTS_RECOIL_ON", "Recoil pulse (ms)", "How long a recoil output (P1_CtmRecoil) stays on, as DemulShooter's setting (10)."),
                ("WAL_OUTPUTS_RECOIL_OFF", "Recoil pause (ms)", "After a recoil pulse, the time before the next one may start (DemulShooter's: 30)."),
                ("WAL_OUTPUTS_DAMAGED", "Damage pulse (ms)", "How long a hit output (P1_Damaged) stays on, as DemulShooter's setting (200)."),
            ] {
                common.push(GameOption { kind: OptionKind::Number, min: Some(1), max: Some(2000), ..option(key, label, description) });
            }
        }
        if self.input.guns_enabled {
            for (key, label, kind, choices, description) in [
                ("WAL_SINDEN_BORDER", "Sinden border", OptionKind::Choice, vec!["auto", "1", "0"], "Auto: enabled when a Sinden is plugged in. 1: always on. 0: off."),
                ("WAL_SINDEN_BORDER_SIZE", "Border size", OptionKind::Text, vec![], "thin, medium, big, or thickness in percent of screen width (0.1 to 10)."),
                ("WAL_SINDEN_BORDER_COLOR", "Border color", OptionKind::Text, vec![], "white, red, green, blue, or #RRGGBB."),
            ] {
                if !declared(key) {
                    common.push(GameOption { kind, choices: choices.into_iter().map(str::to_string).collect(), ..option(key, label, description) });
                }
            }
        }
        if !common.is_empty() {
            self.options.insert(0, OptionGroup { title: Some("Common".into()), options: common });
        }
    }

    /// Defaults and `launcher.yaml` only, without a game (input test).
    pub fn without_game(root: &Path) -> Result<Profile> {
        let root = std::path::absolute(root)?;
        let mut value = defaults_value();
        let mut sources = Vec::new();
        merge_machine(&mut value, &root, &mut sources)?;
        merge(&mut value, serde_yaml_ng::from_str("{system: none}")?);
        let mut profile: Profile = serde_yaml_ng::from_value(value)?;
        keyboard_follows_gamepad(&mut profile.input);
        profile.root = root;
        profile.sources = sources;
        Ok(profile)
    }

    /// The game uses this virtual stick input: in `controls`, not set to none there nor in
    /// `native_map`.
    pub fn uses(&self, target: &str) -> bool {
        let none = |v: Option<&String>| v.is_some_and(|v| v.eq_ignore_ascii_case("none"));
        self.controls.contains_key(target) && !none(self.controls.get(target)) && !none(self.native_map.get(target))
    }

    pub fn path(&self, p: &Path) -> PathBuf {
        self.root.join(p)
    }

    /// Short name of the game, for directories.
    pub fn slug(&self) -> String {
        Path::new(&self.id).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

pub fn on_batocera() -> bool {
    cfg!(unix) && Path::new("/userdata/system").is_dir()
}

/// The GUI's "Stretch 4:3 games" setting (`stretch_43` in `userprofiles/settings.yaml`).
pub fn stretch_43_setting(root: &Path) -> bool {
    let path = root.join(USER_PROFILES).join(SETTINGS);
    path.is_file() && read_yaml(&path).is_ok_and(|v| v.get("stretch_43").and_then(Value::as_bool) == Some(true))
}

/// The default of a 4:3 game's [`KEEP_ASPECT_ENV`] in `base`: off with the "Stretch 4:3 games"
/// setting, else its profile's, else on. The game's own user profile goes over it. On native
/// Windows a game with `four_three_windows: false` loses its mark.
fn four_three_default(base: &mut Value, stretch: bool, windows: bool) {
    if windows && base.get("four_three_windows").and_then(Value::as_bool) == Some(false) {
        merge(base, serde_yaml_ng::to_value(BTreeMap::from([("four_three", false)])).expect("a mapping"));
    }
    if base.get("four_three").and_then(Value::as_bool) != Some(true) {
        return;
    }
    let set = base.get("env").is_some_and(|e| e.get(KEEP_ASPECT_ENV).is_some());
    if stretch || !set {
        let keep = if stretch { "0" } else { "1" };
        merge(base, serde_yaml_ng::to_value(BTreeMap::from([("env", BTreeMap::from([(KEEP_ASPECT_ENV, keep)]))])).expect("a mapping"));
    }
}

/// The machine's settings over `value`: `launcher.yaml` (the package's, replaced by an update),
/// then `launcher.local.yaml` (the user's own, in no package), then the GUI's exit combo, each optional.
fn merge_machine(value: &mut Value, root: &Path, sources: &mut Vec<PathBuf>) -> Result<()> {
    let package = root.join("launcher.yaml");
    if package.exists() {
        merge(value, machine_settings(read_yaml(&package)?, on_batocera()));
        sources.push(package);
    }
    let local = root.join("launcher.local.yaml");
    if local.exists() {
        merge(value, read_yaml(&local)?);
        sources.push(local);
    }
    // the GUI's "Exit shortcut" buttons
    match crate::exit_combo::load(root) {
        Ok(Some(combo)) => merge(value, serde_yaml_ng::to_value(BTreeMap::from([("input", BTreeMap::from([("exit_combo", combo)]))]))?),
        Ok(None) => {}
        Err(e) => eprintln!("input: {e:#}"),
    }
    Ok(())
}

/// `launcher.yaml`'s settings. The Linux package is Batocera's too and has its `launcher.yaml`:
/// on another system its `/userdata` folders are left out (the defaults' own, next to the
/// launcher), with the runner and `runner_install: false` that go with Batocera's, and the Linux
/// loader's `/lib32` folders and `/var/run` (its sound and GL modules, its sockets: elsewhere the
/// host's 32-bit libraries know their own).
fn machine_settings(mut settings: Value, batocera: bool) -> Value {
    if let (false, Some(map)) = (batocera, settings.as_mapping_mut()) {
        let there = |map: &Mapping, key: &str| map.get(key).and_then(Value::as_str).is_some_and(|v| v.starts_with("/userdata/"));
        if there(map, "runners_dir") {
            map.remove("runners_dir");
            map.remove("runner");
            map.remove("runner_install");
        }
        if there(map, "squashfs_saves") {
            map.remove("squashfs_saves");
        }
        if let Some(linuxloader) = map.get_mut("linuxloader").and_then(Value::as_mapping_mut) {
            let batocera_path = |v: &Value| v.as_str().is_some_and(|v| v == "/lib32" || v.starts_with("/lib32/"));
            if linuxloader.get("library_path").and_then(Value::as_sequence).is_some_and(|dirs| dirs.iter().any(batocera_path)) {
                linuxloader.remove("library_path");
            }
            if let Some(env) = linuxloader.get_mut("env").and_then(Value::as_mapping_mut) {
                env.retain(|_, v| !batocera_path(v) && v.as_str() != Some("/var/run"));
            }
        }
    }
    settings
}

/// A game's profile layers, apart: the user layer is what the GUI edits.
pub struct Layers {
    /// `<system>/<game>`.
    pub id: String,
    /// Defaults, `launcher.yaml` and the system profile, merged.
    pub base: Value,
    /// Files of `base`, in order.
    pub sources: Vec<PathBuf>,
    /// `userprofiles/<system>/<game>.yaml` (an empty mapping when it does not exist).
    pub user: Value,
    pub user_path: PathBuf,
}

impl Layers {
    /// Layers of game id `<id>` (searched in every system) or `<system>/<id>`.
    pub fn load(id: &str, root: &Path) -> Result<Layers> {
        let rel = if id.contains('/') {
            PathBuf::from(format!("{id}.yaml"))
        } else {
            let mut found: Vec<PathBuf> = std::fs::read_dir(root.join(SYSTEM_PROFILES))
                .with_context(|| format!("no {SYSTEM_PROFILES} in {}", root.display()))?
                .flatten()
                .map(|system| PathBuf::from(system.file_name()).join(format!("{id}.yaml")))
                .filter(|rel| root.join(SYSTEM_PROFILES).join(rel).is_file())
                .collect();
            match found.len() {
                1 => found.remove(0),
                0 => bail!("no system profile for game id {id:?} in {}/{SYSTEM_PROFILES}", root.display()),
                _ => bail!("game id {id:?} is ambiguous: {found:?}"),
            }
        };
        let template = root.join(SYSTEM_PROFILES).join(&rel);
        let user_path = root.join(USER_PROFILES).join(&rel);
        if !template.exists() && !user_path.exists() {
            bail!("no profile {} in {}/{{{SYSTEM_PROFILES},{USER_PROFILES}}}", rel.display(), root.display());
        }
        let mut base = defaults_value();
        let mut sources = Vec::new();
        merge_machine(&mut base, root, &mut sources)?;
        if template.exists() {
            merge(&mut base, read_yaml(&template)?);
            sources.push(template);
        }
        four_three_default(&mut base, stretch_43_setting(root), cfg!(windows));
        let user = if user_path.exists() { read_yaml(&user_path)? } else { Value::Mapping(Mapping::new()) };
        // `<system>/<game>` on every platform (Windows paths join with `\`)
        let id = rel.with_extension("").components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
        Ok(Layers { id, base, sources, user, user_path })
    }

    /// `base` with the settings of the options in use: the GUI's reference for a user's changes
    /// (else an option's own keys would be taken for the user's).
    pub fn base_in_use(&self) -> Value {
        with_options(self.base.clone(), std::slice::from_ref(&self.user))
    }

    /// The profile without the user layer (its options in use kept).
    pub fn base_profile(&self, root: &Path) -> Result<Profile> {
        Profile::from_value(self.base_in_use(), root, &self.id, self.sources.clone())
    }

    /// The merged profile.
    pub fn profile(&self, root: &Path) -> Result<Profile> {
        let value = merge_layers(self.base.clone(), vec![self.user.clone()]);
        let mut sources = self.sources.clone();
        if self.user_path.exists() {
            sources.push(self.user_path.clone());
        }
        Profile::from_value(value, root, &self.id, sources)
    }
}

/// Every game of `systemprofiles/`: `<system>/<game>` ids, sorted.
pub fn game_ids(root: &Path) -> Result<Vec<String>> {
    let dir = root.join(SYSTEM_PROFILES);
    let mut ids = Vec::new();
    for system in std::fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))?.flatten() {
        if !system.path().is_dir() {
            continue;
        }
        for file in std::fs::read_dir(system.path())?.flatten() {
            let path = file.path();
            if path.is_file() && path.extension().is_some_and(|e| e == "yaml") {
                let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                ids.push(format!("{}/{stem}", system.file_name().to_string_lossy()));
            }
        }
    }
    ids.sort();
    Ok(ids)
}

/// The games the GUI shows: [`game_ids`] without the work in progress ones (`wip: true`).
pub fn listed_game_ids(root: &Path) -> Result<Vec<String>> {
    let mut ids = game_ids(root)?;
    ids.retain(|id| !is_wip(root, id));
    Ok(ids)
}

/// Whether the system profile of `<system>/<game>` has the line `wip: true` (read as text, as
/// `tools/copy-systemprofiles.sh` does: no YAML of every game parsed for it).
fn is_wip(root: &Path, id: &str) -> bool {
    std::fs::read_to_string(root.join(SYSTEM_PROFILES).join(format!("{id}.yaml")))
        .is_ok_and(|text| text.lines().any(|l| l.trim_end() == "wip: true"))
}

/// A game argument (or a `files` source) with the profile's environment (its options) in it:
/// `{NAME}` the value of `NAME`, `{NAME.width}` and `{NAME.height}` the two sides of a
/// `WIDTHxHEIGHT` value (a resolution option: Unity's `-screen-width {WAL_RESOLUTION.width}`).
/// Unknown names stay as they are.
pub fn expand_env(arg: &str, env: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = arg;
    while let Some(start) = rest.find('{') {
        let Some(len) = rest[start..].find('}') else { break };
        let name = &rest[start + 1..start + len];
        let (key, part) = match name.rsplit_once('.') {
            Some((k, p @ ("width" | "height"))) => (k, Some(p)),
            _ => (name, None),
        };
        let value = env.get(key).and_then(|v| match part {
            None => Some(v.clone()),
            Some(p) => v.split_once(['x', 'X']).map(|(w, h)| if p == "width" { w } else { h }.trim().to_string()),
        });
        out.push_str(&rest[..start]);
        match value {
            Some(v) => out.push_str(&v),
            None => out.push_str(&rest[start..=start + len]),
        }
        rest = &rest[start + len + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
impl Profile {
    /// A profile of the defaults and `yaml` (tests).
    pub fn test_load(yaml: &str) -> Profile {
        let mut v: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
        merge(&mut v, serde_yaml_ng::from_str(yaml).unwrap());
        Profile::from_value(v, Path::new("/x"), "test/game", vec![]).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batocera_settings_only_on_batocera() {
        let shipped = || serde_yaml_ng::from_str::<Value>(include_str!("../../../tools/batocera/launcher-openarcadeloader.yaml")).unwrap();
        let profile = |batocera| -> Profile {
            let mut value = defaults_value();
            merge(&mut value, machine_settings(shipped(), batocera));
            merge(&mut value, serde_yaml_ng::from_str("{system: none}").unwrap());
            serde_yaml_ng::from_value(value).unwrap()
        };
        let batocera = profile(true);
        assert_eq!(batocera.runners_dir, Path::new("/userdata/system/wine/custom"));
        assert_eq!(batocera.squashfs_saves, Path::new("/userdata/saves"));
        assert!(!batocera.runner_install);
        let desktop = profile(false);
        assert_eq!(desktop.runners_dir, Path::new("wine-runners"));
        assert_eq!(desktop.squashfs_saves, Path::new("saves"));
        assert!(desktop.runner_install);
        let defaults: Value = defaults_value();
        assert_eq!(Some(desktop.runner.as_str()), defaults.get("runner").and_then(Value::as_str));
        assert_eq!(desktop.payloads_dir, Path::new("payloads"));
        // the Linux loader's: Batocera's 32-bit folders and sockets there only, ALSA everywhere
        assert_eq!(batocera.linuxloader.library_path[0], "/lib32/pulseaudio");
        assert_eq!(batocera.linuxloader.env["XDG_RUNTIME_DIR"], "/var/run");
        assert_eq!(desktop.linuxloader.library_path[0], "runtimes/linux32");
        assert_eq!(desktop.linuxloader.env.keys().collect::<Vec<_>>(), ["SDL_AUDIODRIVER", "SDL_AUDIO_DRIVER"]);
        // a user's own folder is kept
        let own = machine_settings(serde_yaml_ng::from_str("{runners_dir: /opt/wine, runner_install: false}").unwrap(), false);
        assert_eq!(own.as_mapping().unwrap().len(), 2);
    }

    #[test]
    fn args_expand_env() {
        let env: BTreeMap<String, String> = [("WAL_RESOLUTION".to_string(), "1280x720".to_string())].into();
        assert_eq!(expand_env("{WAL_RESOLUTION.width}", &env), "1280");
        assert_eq!(expand_env("{WAL_RESOLUTION.height}", &env), "720");
        assert_eq!(expand_env("-res={WAL_RESOLUTION}", &env), "-res=1280x720");
        assert_eq!(expand_env("{OTHER}", &env), "{OTHER}");
        assert_eq!(expand_env("-screen-width", &env), "-screen-width");
    }

    #[test]
    fn option_args_follow_their_option() {
        let args = |water: &str| {
            Profile::test_load(&format!("{{system: typex, args: [-ac], env: {{WAL_X: '{water}'}}, option_args: {{WAL_X: [+water, '0'], WAL_UNSET: [-no]}}}}")).args
        };
        assert_eq!(args("0"), ["-ac"]);
        assert_eq!(args("1"), ["-ac", "+water", "0"]);
    }

    #[test]
    fn local_settings_over_the_package() {
        let root = tmp("local");
        std::fs::write(root.join("launcher.yaml"), "{payloads_dir: a, squashfs_saves: b}").unwrap();
        std::fs::write(root.join("launcher.local.yaml"), "{squashfs_saves: c}").unwrap();
        let p = Profile::without_game(&root).unwrap();
        assert_eq!((p.payloads_dir.as_path(), p.squashfs_saves.as_path()), (Path::new("a"), Path::new("c")));
        assert_eq!(p.sources.len(), 2);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn exit_combo_of_the_gui() {
        let root = tmp("exit-combo");
        let dir = root.join(SYSTEM_PROFILES).join("test");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plain.yaml"), "{system: test}").unwrap();
        std::fs::write(root.join("launcher.local.yaml"), "{input: {exit_combo: [guide]}}").unwrap();
        let combo = |id: &str| Layers::load(id, &root).unwrap().profile(&root).unwrap().input.exit_combo;
        assert_eq!(combo("test/plain"), ["guide"]);
        crate::exit_combo::save(&root, Some(&["l3".to_string(), "r2".to_string()])).unwrap();
        assert_eq!(combo("test/plain"), ["l3", "r2"]);
        crate::exit_combo::save(&root, None).unwrap();
        assert_eq!(combo("test/plain"), ["guide"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The exit combo quits every game: no system profile has its own or turns it off.
    #[test]
    fn no_system_profile_changes_the_exit_combo() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(SYSTEM_PROFILES);
        for system in std::fs::read_dir(dir).unwrap().flatten().filter(|d| d.path().is_dir()) {
            for file in std::fs::read_dir(system.path()).unwrap().flatten().map(|f| f.path()) {
                if file.extension().is_some_and(|e| e == "yaml") {
                    let profile = read_yaml(&file).unwrap();
                    assert!(profile.get("input").and_then(|i| i.get("exit_combo")).is_none(), "{}", file.display());
                }
            }
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wal-profile-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Every system profile's `tricks` are preinstalled in the shared prefix (`prefix_tricks`),
    /// unless the profile has its own prefix.
    #[test]
    fn shared_prefix_has_every_trick() {
        let defaults: Value = serde_yaml_ng::from_str(DEFAULTS).unwrap();
        let shared: Vec<String> = serde_yaml_ng::from_value(defaults["prefix_tricks"].clone()).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(SYSTEM_PROFILES);
        let mut missing = Vec::new();
        for system in std::fs::read_dir(&root).unwrap().flatten().filter(|e| e.path().is_dir()) {
            for file in std::fs::read_dir(system.path()).unwrap().flatten() {
                if file.path().extension().is_none_or(|e| e != "yaml") {
                    continue;
                }
                let v = read_yaml(&file.path()).unwrap();
                if v.get("prefix").is_some() {
                    continue;
                }
                let tricks: Vec<String> = v.get("tricks").map(|t| serde_yaml_ng::from_value(t.clone()).unwrap()).unwrap_or_default();
                for t in tricks.iter().filter(|t| !shared.contains(t)) {
                    missing.push(format!("{}: {t}", file.path().display()));
                }
            }
        }
        assert!(missing.is_empty(), "tricks missing from defaults.yaml prefix_tricks: {missing:#?}");
    }

    /// Every game names its action buttons or axes in `controls`: the GUI has no mapping row
    /// for the others (issue #129).
    #[test]
    fn every_game_names_its_buttons() {
        // no action button (frogger: its lever only), or inputs not known yet / not the virtual
        // stick's
        const WITHOUT: [&str; 6] = [
            "alls/eiketsu-taisen",
            "arcadepc/mario-party-challenge-world",
            "arcadepc/monopoly-hot-property",
            "globalvr/madden-nfl-season-2",
            "rawthrills/frogger",
            "unis/duo-drive",
        ];
        const PANEL: [&str; 9] = ["up", "down", "left", "right", "start", "coin", "service", "test", "card"];
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut missing = Vec::new();
        for id in game_ids(&root).unwrap() {
            let v = read_yaml(&root.join(SYSTEM_PROFILES).join(format!("{id}.yaml"))).unwrap();
            let controls: BTreeMap<String, String> =
                v.get("controls").map(|c| serde_yaml_ng::from_value(c.clone()).unwrap()).unwrap_or_default();
            let named = controls.iter().any(|(k, l)| !PANEL.contains(&k.as_str()) && !l.eq_ignore_ascii_case("none"));
            if !named && !WITHOUT.contains(&id.as_str()) {
                missing.push(id);
            }
        }
        assert!(missing.is_empty(), "games without action buttons in `controls`: {missing:#?}");
    }

    /// A `wip: true` profile loads, but is not in the GUI's list.
    #[test]
    fn wip_games_are_not_listed() {
        let root = tmp("wip");
        let dir = root.join(SYSTEM_PROFILES).join("test");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("done.yaml"), "system: test\n").unwrap();
        std::fs::write(dir.join("later.yaml"), "system: test\nwip: true\n").unwrap();
        assert_eq!(game_ids(&root).unwrap(), ["test/done", "test/later"]);
        assert_eq!(listed_game_ids(&root).unwrap(), ["test/done"]);
        assert!(Layers::load("later", &root).unwrap().profile(&root).unwrap().wip);
        std::fs::remove_dir_all(&root).unwrap();
        // the shipped profiles: the text check agrees with the YAML
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for id in game_ids(&root).unwrap() {
            let v = read_yaml(&root.join(SYSTEM_PROFILES).join(format!("{id}.yaml"))).unwrap();
            assert_eq!(v.get("wip").and_then(Value::as_bool).unwrap_or(false), is_wip(&root, &id), "{id}");
        }
    }

    /// Every game is listed under a named arcade system in the GUI's filter: a Linux loader
    /// game's profile gives its `platform`.
    #[test]
    fn every_game_has_a_platform() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut missing = Vec::new();
        for id in game_ids(&root).unwrap() {
            let v = read_yaml(&root.join(SYSTEM_PROFILES).join(format!("{id}.yaml"))).unwrap();
            let system = id.split('/').next().unwrap();
            if platform_name(v.get("platform").and_then(Value::as_str).unwrap_or(system)).is_none() {
                missing.push(id);
            }
        }
        assert!(missing.is_empty(), "games without a named `platform`: {missing:#?}");
    }

    /// Every system profile's `input.wheel` table compiles (its shifter gears among its
    /// sources).
    #[test]
    fn wheel_tables_compile() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(SYSTEM_PROFILES);
        let mut bad = Vec::new();
        let mut gears = 0;
        for system in std::fs::read_dir(&root).unwrap().flatten().filter(|e| e.path().is_dir()) {
            for file in std::fs::read_dir(system.path()).unwrap().flatten() {
                if file.path().extension().is_none_or(|e| e != "yaml") {
                    continue;
                }
                let v = read_yaml(&file.path()).unwrap();
                let Some(wheel) = v.get("input").and_then(|i| i.get("wheel")) else { continue };
                let table: MapTable = serde_yaml_ng::from_value(wheel.clone()).unwrap();
                gears += table.keys().any(|k| k.starts_with("gear")) as usize;
                if let Err(e) = crate::mapping::compile(&table, crate::mapping::parse_pad_source) {
                    bad.push(format!("{}: {e:#}", file.path().display()));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
        assert!(gears >= 7, "the H shifter games' gears");
    }

    /// Every verb of the profiles is installed by the launcher (`wine/tricks.rs`): no
    /// winetricks.
    #[test]
    #[cfg(unix)]
    fn launcher_installs_every_trick() {
        let defaults: Value = serde_yaml_ng::from_str(DEFAULTS).unwrap();
        let mut verbs: Vec<String> = serde_yaml_ng::from_value(defaults["prefix_tricks"].clone()).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(SYSTEM_PROFILES);
        for system in std::fs::read_dir(&root).unwrap().flatten().filter(|e| e.path().is_dir()) {
            for file in std::fs::read_dir(system.path()).unwrap().flatten() {
                if file.path().extension().is_none_or(|e| e != "yaml") {
                    continue;
                }
                let v = read_yaml(&file.path()).unwrap();
                for key in ["tricks", "prefix_tricks"] {
                    if let Some(t) = v.get(key) {
                        verbs.extend(serde_yaml_ng::from_value::<Vec<String>>(t.clone()).unwrap());
                    }
                }
            }
        }
        let unknown: Vec<&String> = verbs.iter().filter(|v| !crate::wine::tricks::known(v)).collect();
        assert!(unknown.is_empty(), "verbs the launcher cannot install: {unknown:?}");
    }

    #[test]
    fn dump_selects_profile_and_exe() {
        let dir = tmp("dump");
        std::fs::create_dir_all(dir.join("systemprofiles/nesica")).unwrap();
        std::fs::create_dir_all(dir.join("userprofiles/nesica")).unwrap();
        std::fs::write(
            dir.join("systemprofiles/nesica/game.yaml"),
            "system: nesica\nnative_map: {b5: btn6}\ninput: {gamepad: {a: b1}}\n",
        )
        .unwrap();
        std::fs::write(dir.join("userprofiles/nesica/game.yaml"), "input: {gamepad: {x: none}}\n").unwrap();
        let dump = dir.join("My Game");
        std::fs::create_dir_all(dump.join("bin")).unwrap();
        std::fs::write(dump.join("bin/Game.exe"), "").unwrap();
        std::fs::write(dump.join("game.windowsloader"), "# comment\nbin\\Game.exe\n").unwrap();

        let p = Profile::load(dump.to_str().unwrap(), Some(&dir), &[]).unwrap();
        assert_eq!(p.id, "nesica/game");
        let exe = dump.join("bin/Game.exe");
        let expected = if cfg!(windows) { exe.display().to_string() } else { format!("Z:{}", exe.display()) }.replace('/', "\\");
        assert_eq!(p.exe, expected);
        assert_eq!(p.exe_depth, 1);
        assert_eq!(p.sources.len(), 2);
        assert_eq!(p.native_map["b5"], "btn6");
        assert_eq!(p.input.gamepad["a"], "b1");
        assert_eq!(p.input.gamepad["x"], "none");
        assert_eq!(p.input.gamepad["y"], "b2"); // default kept
        assert_eq!(p.graphics, Graphics::Wine);

        // the file itself, and the profile alone by id
        let p2 = Profile::load(dump.join("game.windowsloader").to_str().unwrap(), Some(&dir), &[]).unwrap();
        assert_eq!(p2.exe, p.exe);
        let p3 = Profile::load("game", Some(&dir), &[]).unwrap();
        // extra layers (--profile) are merged last
        std::fs::write(dir.join("extra.yaml"), "reshade: false\n").unwrap();
        let p4 = Profile::load("game", Some(&dir), &[dir.join("extra.yaml")]).unwrap();
        assert!(!p4.reshade && p3.reshade);
        assert_eq!((p3.id.as_str(), p3.exe.as_str()), ("nesica/game", ""));
        assert!(Profile::load("nesica/game", Some(&dir), &[]).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn game_options() {
        let yaml = r#"
system: test
env:
  WAL_X_FFB_MODE: custom
  WAL_X_FFB_STEER: "25"
options:
  - title: Force feedback
    options:
      - key: WAL_X_FFB_MODE
        label: Effect type
        kind: choice
        choices: [real, custom]
      - key: WAL_X_FFB_STEER
        label: Steer
        kind: number
        min: 0
        max: 100
        description: the steer strength
      - key: WAL_X_TRACE
        label: Trace
        kind: bool
  - options:
      - key: WAL_X_DEVICE
"#;
        let mut v: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
        merge(&mut v, serde_yaml_ng::from_str(yaml).unwrap());
        let p = Profile::from_value(v, Path::new("/x"), "test/game", vec![]).unwrap();
        // the common group (the volume) first
        assert_eq!(p.options.len(), 3);
        assert_eq!(p.options[0].title.as_deref(), Some("Common"));
        assert_eq!(p.options[1].title.as_deref(), Some("Force feedback"));
        assert_eq!(p.options[2].title, None);
        let [mode, steer, trace] = p.options[1].options.as_slice() else {
            panic!("options");
        };
        assert_eq!(mode.kind, OptionKind::Choice);
        assert_eq!(mode.choices, vec!["real".to_string(), "custom".to_string()]);
        assert_eq!((steer.kind, steer.min, steer.max), (OptionKind::Number, Some(0), Some(100)));
        assert_eq!((trace.kind, trace.label.as_deref()), (OptionKind::Bool, Some("Trace")));
        // the kind defaults to a text field (the untitled group's option)
        let [device] = p.options[2].options.as_slice() else {
            panic!("options");
        };
        assert_eq!(device.kind, OptionKind::Text);
        // a profile without an options key has the common volume alone
        let mut v: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
        merge(&mut v, serde_yaml_ng::from_str("system: test\n").unwrap());
        let p = Profile::from_value(v, Path::new("/x"), "test/game", vec![]).unwrap();
        assert_eq!(common_keys(&p), [VOLUME_ENV, SCALING_ENV, "WAL_FSR_SHARPNESS", SHADER_ENV, "WAL_CRT_LINES", "WAL_SHADER_FILE", OUTPUTS, OUTPUTS_PORT, "WAL_OUTPUTS_RECOIL_ON", "WAL_OUTPUTS_RECOIL_OFF", "WAL_OUTPUTS_DAMAGED"]);
        assert_eq!(p.env.get(VOLUME_ENV).map(String::as_str), Some("100"));
    }

    const OUTPUTS: &str = crate::net_outputs::ENV;
    const OUTPUTS_PORT: &str = crate::net_outputs::PORT_ENV;

    /// The keys of the profile's Common group (first), without the Windows-only vsync option.
    fn common_keys(p: &Profile) -> Vec<&str> {
        assert_eq!(p.options[0].title.as_deref(), Some("Common"));
        p.options[0].options.iter().map(|o| o.key.as_str()).filter(|k| *k != VSYNC_ENV).collect()
    }

    #[test]
    fn shader_switch() {
        let env = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>();
        assert!(!shader_on(&env(&[])));
        assert!(!shader_on(&env(&[(SHADER_ENV, "0"), ("WAL_SHADER_FILE", "")])));
        assert!(shader_on(&env(&[(SHADER_ENV, "crt")])));
        assert!(shader_on(&env(&[(SHADER_ENV, "0"), ("WAL_SHADER_FILE", "my.hlsl")])));
        assert!(shader_on(&env(&[(SCALING_ENV, "fsr"), (SHADER_ENV, "0")])));
        assert!(shader_on(&env(&[(SCALING_ENV, "0"), (SHADER_ENV, "crt")])));
    }

    #[test]
    fn files_expand_env() {
        let mut v: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
        let yaml = "system: test\nenv: {WAL_A: \"16:9\"}\nfiles: {a.cfg: \"files/a-{WAL_A}.cfg\", b.dll: \"{dump}/b.dll\"}\n";
        merge(&mut v, serde_yaml_ng::from_str(yaml).unwrap());
        let p = Profile::from_value(v, Path::new("/x"), "test/game", vec![]).unwrap();
        assert_eq!(p.files["a.cfg"], PathBuf::from("files/a-16:9.cfg"));
        assert_eq!(p.files["b.dll"], PathBuf::from("{dump}/b.dll"));
    }

    #[test]
    fn common_crosshair_option() {
        let load = |yaml: &str| {
            let mut v: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
            merge(&mut v, serde_yaml_ng::from_str(yaml).unwrap());
            Profile::from_value(v, Path::new("/x"), "test/game", vec![]).unwrap()
        };
        // a game setting the crosshair default gets the common option first
        let p = load("system: test\nenv: {WAL_CROSSHAIR: \"1\"}\noptions: [{title: Game, options: [{key: WAL_X}]}]\n");
        assert_eq!(p.options.len(), 2);
        assert_eq!(p.options[0].title.as_deref(), Some("Common"));
        assert_eq!((p.options[0].options[0].key.as_str(), p.options[0].options[0].kind), (CROSSHAIR_ENV, OptionKind::Bool));
        // declared by the game itself (its own label): not added again
        let p = load("system: test\nenv: {WAL_CROSSHAIR: \"1\"}\noptions: [{options: [{key: WAL_CROSSHAIR, label: Pointer, kind: bool}]}]\n");
        assert_eq!(p.options.len(), 2);
        assert_eq!(common_keys(&p), [VOLUME_ENV, SCALING_ENV, "WAL_FSR_SHARPNESS", SHADER_ENV, "WAL_CRT_LINES", "WAL_SHADER_FILE", OUTPUTS, OUTPUTS_PORT, "WAL_OUTPUTS_RECOIL_ON", "WAL_OUTPUTS_RECOIL_OFF", "WAL_OUTPUTS_DAMAGED"]);
        assert_eq!(p.options[1].options[0].label.as_deref(), Some("Pointer"));
        // a game without crosshairs: the volume alone
        assert_eq!(common_keys(&load("system: test\n")), [VOLUME_ENV, SCALING_ENV, "WAL_FSR_SHARPNESS", SHADER_ENV, "WAL_CRT_LINES", "WAL_SHADER_FILE", OUTPUTS, OUTPUTS_PORT, "WAL_OUTPUTS_RECOIL_ON", "WAL_OUTPUTS_RECOIL_OFF", "WAL_OUTPUTS_DAMAGED"]);
    }

    #[test]
    fn common_ffb_strength_option() {
        let load = |yaml: &str| {
            let mut v: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
            merge(&mut v, serde_yaml_ng::from_str(yaml).unwrap());
            Profile::from_value(v, Path::new("/x"), "test/game", vec![]).unwrap()
        };
        let gains = |p: &Profile| {
            let f = p.input.ffb;
            [f.gain, f.gain_constant, f.gain_spring, f.gain_damper, f.gain_vibration]
        };
        // a game with a wheel: shown, full strength by default
        let p = load("system: typex\ncontrols: {lx: Wheel}\n");
        assert!(common_keys(&p).contains(&FFB_ENV));
        assert_eq!(gains(&p), [100; 5]);
        // reduced: over each effect's own gain; the overall one (kept by the wheel) untouched
        let p = load("system: typex\nenv: {WAL_FFB_STRENGTH: \"40\"}\ninput: {ffb: {gain_spring: 50}}\n");
        assert_eq!(gains(&p), [100, 40, 20, 40, 40]);
        let p = load("system: typex\nenv: {WAL_FFB_STRENGTH: \"0\"}\n");
        assert_eq!(gains(&p), [100, 0, 0, 0, 0]);
        // no wheel, no force feedback: not shown
        assert!(!common_keys(&load("system: typex\ncontrols: {lx: Gun aim (x)}\n")).contains(&FFB_ENV));
        assert!(!common_keys(&load("system: typex\ncontrols: {lx: none, b1: Punch}\n")).contains(&FFB_ENV));
    }

    #[test]
    fn stretch_43_games() {
        let root = std::env::temp_dir().join(format!("wal-stretch43-{}", std::process::id()));
        let write = |rel: &str, text: &str| {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("systemprofiles/typex/old.yaml", "system: typex\nfour_three: true\nenv: {WAL_WINDOW_SIZE: aspect}\n");
        write("systemprofiles/typex/wide.yaml", "system: typex\n");
        let load = |id: &str| Layers::load(id, &root).unwrap().profile(&root).unwrap();
        let get = |p: &Profile, key: &str| p.env.get(key).cloned();
        let kept = |p: &Profile| {
            assert_eq!(get(p, KEEP_ASPECT_ENV).as_deref(), Some("1"));
            assert_eq!(get(p, STRETCH_43_ENV), None);
            assert_eq!(get(p, "WAL_WINDOW_SIZE").as_deref(), Some("aspect"));
        };
        let stretched = |p: &Profile| {
            assert_eq!(get(p, KEEP_ASPECT_ENV).as_deref(), Some("0"));
            assert_eq!(get(p, STRETCH_43_ENV).as_deref(), Some("1"));
            assert_eq!(get(p, "WAL_WINDOW_SIZE").as_deref(), Some("picture"));
        };
        kept(&load("old"));
        assert!(common_keys(&load("old")).contains(&KEEP_ASPECT_ENV));
        // the setting: every 4:3 game, no other; a game's own choice wins both ways
        write("userprofiles/settings.yaml", "stretch_43: true\n");
        stretched(&load("old"));
        assert_eq!(get(&load("wide"), KEEP_ASPECT_ENV), None);
        assert!(!common_keys(&load("wide")).contains(&KEEP_ASPECT_ENV));
        write("userprofiles/typex/old.yaml", "env: {WAL_KEEP_ASPECT_RATIO: '1'}\n");
        kept(&load("old"));
        write("userprofiles/settings.yaml", "stretch_43: false\n");
        write("userprofiles/typex/old.yaml", "env: {WAL_KEEP_ASPECT_RATIO: '0'}\n");
        stretched(&load("old"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn stretch_43_linux_only_game() {
        let base = |yaml: &str, windows: bool| {
            let mut v: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
            merge(&mut v, serde_yaml_ng::from_str(yaml).unwrap());
            four_three_default(&mut v, true, windows);
            Profile::from_value(v, Path::new("/x"), "test/game", vec![]).unwrap()
        };
        let linux_only = "system: globalvr\nfour_three: true\nfour_three_windows: false\n";
        assert!(common_keys(&base(linux_only, false)).contains(&KEEP_ASPECT_ENV));
        assert_eq!(base(linux_only, false).env.get(STRETCH_43_ENV).map(String::as_str), Some("1"));
        assert!(!common_keys(&base(linux_only, true)).contains(&KEEP_ASPECT_ENV));
        assert_eq!(base(linux_only, true).env.get(STRETCH_43_ENV), None);
        assert_eq!(base("system: globalvr\nfour_three: true\n", true).env.get(STRETCH_43_ENV).map(String::as_str), Some("1"));
    }

    #[test]
    fn common_free_play_option() {
        let load = |yaml: &str| {
            let mut v: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
            merge(&mut v, serde_yaml_ng::from_str(yaml).unwrap());
            Profile::from_value(v, Path::new("/x"), "test/game", vec![]).unwrap()
        };
        // on by default, shown for the systems able to set it, with the crosshairs in one group
        let p = load("system: konami\nenv: {WAL_CROSSHAIR: \"1\"}\n");
        assert_eq!(p.env.get(FREEPLAY_ENV).map(String::as_str), Some("1"));
        assert_eq!(p.options.len(), 1);
        let keys: Vec<&str> = p.options[0].options.iter().map(|o| o.key.as_str()).filter(|k| *k != VSYNC_ENV).collect();
        assert_eq!(keys, [CROSSHAIR_ENV, FREEPLAY_ENV, VOLUME_ENV, SCALING_ENV, "WAL_FSR_SHARPNESS", SHADER_ENV, "WAL_CRT_LINES", "WAL_SHADER_FILE", OUTPUTS, OUTPUTS_PORT, "WAL_OUTPUTS_RECOIL_ON", "WAL_OUTPUTS_RECOIL_OFF", "WAL_OUTPUTS_DAMAGED"]);
        // another system: not shown
        assert_eq!(common_keys(&load("system: typex\n")), [VOLUME_ENV, SCALING_ENV, "WAL_FSR_SHARPNESS", SHADER_ENV, "WAL_CRT_LINES", "WAL_SHADER_FILE", OUTPUTS, OUTPUTS_PORT, "WAL_OUTPUTS_RECOIL_ON", "WAL_OUTPUTS_RECOIL_OFF", "WAL_OUTPUTS_DAMAGED"]);
    }

    #[test]
    fn common_link_options() {
        let load = |yaml: &str| {
            let mut v: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
            merge(&mut v, serde_yaml_ng::from_str(yaml).unwrap());
            Profile::from_value(v, Path::new("/x"), "test/game", vec![]).unwrap()
        };
        // a game able to link: off by default, its number found, the master found on the network
        let p = load("system: typex\nenv: {WAL_LINK: \"0\"}\n");
        assert_eq!(common_keys(&p), [LINK_ENV, CABINET_ENV, LINK_MASTER_ENV, VOLUME_ENV, SCALING_ENV, "WAL_FSR_SHARPNESS", SHADER_ENV, "WAL_CRT_LINES", "WAL_SHADER_FILE", OUTPUTS, OUTPUTS_PORT, "WAL_OUTPUTS_RECOIL_ON", "WAL_OUTPUTS_RECOIL_OFF", "WAL_OUTPUTS_DAMAGED"]);
        assert_eq!(p.env.get(CABINET_ENV).map(String::as_str), Some("auto"));
        assert_eq!(p.env.get(LINK_MASTER_ENV).map(String::as_str), Some(""));
        // another game: not shown
        assert_eq!(common_keys(&load("system: typex\n")), [VOLUME_ENV, SCALING_ENV, "WAL_FSR_SHARPNESS", SHADER_ENV, "WAL_CRT_LINES", "WAL_SHADER_FILE", OUTPUTS, OUTPUTS_PORT, "WAL_OUTPUTS_RECOIL_ON", "WAL_OUTPUTS_RECOIL_OFF", "WAL_OUTPUTS_DAMAGED"]);
        // a game reading the cabinets' count at its start: shown too
        let p = load("system: ringedge\nenv: {WAL_LINK: \"0\", WAL_LINK_CABINETS: \"2\"}\n");
        assert_eq!(common_keys(&p), [LINK_ENV, CABINET_ENV, LINK_CABINETS_ENV, LINK_MASTER_ENV, VOLUME_ENV, SCALING_ENV, "WAL_FSR_SHARPNESS", SHADER_ENV, "WAL_CRT_LINES", "WAL_SHADER_FILE", OUTPUTS, OUTPUTS_PORT, "WAL_OUTPUTS_RECOIL_ON", "WAL_OUTPUTS_RECOIL_OFF", "WAL_OUTPUTS_DAMAGED"]);
    }

    #[test]
    fn splitscreen_seats() {
        let yaml = |players: u8| format!("system: arcadepc\nsplitscreen: true\nenv: {{WAL_SPLITSCREEN: overlay, WAL_SPLITSCREEN_PLAYERS: \"{players}\"}}\nsplitscreen_playerless: [1]\nsplitscreen_seats: 2\nsplitscreen_seats_args: [/multidisplay]\nsplitscreen_seats_env: {{A: b}}\n");
        let p = |n: u8| {
            let mut v: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
            merge(&mut v, serde_yaml_ng::from_str(&yaml(n)).unwrap());
            Profile::from_value(v, Path::new("/x"), "test/game", vec![]).unwrap()
        };
        // 1 player: the center and a satellite with one screen; 2: one with both; 4: two
        assert_eq!([1, 2, 4].map(|n| crate::split::players(&p(n))), [2, 2, 3]);
        assert_eq!(crate::split::seats_of(&p(1), 2), Some((0, 1)));
        assert_eq!([2, 3].map(|n| crate::split::seats_of(&p(4), n)), [Some((0, 2)), Some((2, 2))]);
        let mut s = p(4);
        crate::split::apply(&mut s, 3);
        assert_eq!((s.args.clone(), s.env.get("A").cloned()), (vec!["/multidisplay".to_string()], Some("b".into())));
        let mut s = p(1);
        crate::split::apply(&mut s, 2);
        assert!(s.args.is_empty() && !s.env.contains_key("A"));
    }

    #[test]
    fn common_splitscreen_option() {
        let load = |yaml: &str| {
            let mut v: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
            merge(&mut v, serde_yaml_ng::from_str(yaml).unwrap());
            Profile::from_value(v, Path::new("/x"), "test/game", vec![]).unwrap()
        };
        // a game able to run split: off by default, shown
        let p = load("system: typex\nsplitscreen: true\nenv: {WAL_LINK: \"0\"}\nsplitscreen_env: {all: {C: d}, \"2\": {A: b}}\n");
        assert!(common_keys(&p).contains(&crate::split::ENV));
        assert_eq!(crate::split::mode(&p), None);
        assert_eq!(p.splitscreen_env["2"].get("A").map(String::as_str), Some("b"));
        // on: instance 2 on the next port, cabinet 2, a prefix of its own, its own env
        let mut p = load("system: typex\nsplitscreen: true\nenv: {WAL_SPLITSCREEN: \"vertical\"}\nsplitscreen_env: {all: {C: d}, \"2\": {A: b}}\n");
        assert_eq!(crate::split::mode(&p), Some("vertical"));
        crate::split::apply(&mut p, 2);
        assert_eq!(p.port, 33701);
        assert_eq!(p.env.get(CABINET_ENV).map(String::as_str), Some("2"));
        assert_eq!(p.env.get("A").map(String::as_str), Some("b"));
        assert_eq!(p.env.get("C").map(String::as_str), Some("d"));
        let mut p1 = load("system: typex\nsplitscreen: true\nenv: {WAL_SPLITSCREEN: \"vertical\"}\nsplitscreen_env: {all: {C: d}, \"2\": {A: b}}\n");
        crate::split::apply(&mut p1, 1);
        assert_eq!(p1.env.get("A"), None);
        assert_eq!(p1.env.get("C").map(String::as_str), Some("d"));
        assert_eq!(p.prefix, Path::new("wine-prefix/full-split2"));
        assert_eq!(p.prefix_archive, Path::new("wine-prefix/full"));
        // Mario Party: the center (instance 1, its own executable and command line, no player)
        // beside the satellites, played by players 1 and 2
        let yaml = "system: arcadepc\nsplitscreen: true\nenv: {WAL_SPLITSCREEN: \"vertical\"}\nsplitscreen_exe: {\"1\": 'MPR\\MPRCenter.exe'}\nsplitscreen_args: {\"1\": [/multidisplay]}\nsplitscreen_playerless: [1]\n";
        let mut c = load(yaml);
        c.exe = r"Z:\g\mpr\MPR\MPRSatellite.exe".into();
        c.exe_depth = 1;
        crate::split::apply(&mut c, 1);
        assert_eq!(c.exe, r"Z:\g\mpr\MPR\MPRCenter.exe");
        assert_eq!(c.args, ["/multidisplay"]);
        let mut s2 = load(yaml);
        s2.exe = r"Z:\g\mpr\MPR\MPRSatellite.exe".into();
        s2.exe_depth = 1;
        crate::split::apply(&mut s2, 2);
        assert_eq!(s2.exe, r"Z:\g\mpr\MPR\MPRSatellite.exe");
        assert!(s2.args.is_empty());
        assert_eq!([1, 2, 3].map(|n| crate::split::player_of(&c, n)), [None, Some(0), Some(1)]);
        let mut f = wal_protocol::InputFrame::default();
        f.players[0].buttons = 7;
        assert_eq!(crate::split::player_frame(&c, f, Some(1)).players[0].buttons, 0);
        assert_eq!(crate::split::player_frame(&c, f, Some(2)).players[0].buttons, 7);
        // the game's own 2 player mode: its settings under the user's, one instance
        let yaml = "system: typex\nenv: {A: \"1\", B: \"1\"}\nsplitscreen_own: {env: {A: \"2\", B: \"2\"}, gamescope: {enabled: true}}\n";
        let own = |user: &str| {
            let mut base: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
            merge(&mut base, serde_yaml_ng::from_str(yaml).unwrap());
            Profile::from_value(merge_layers(base, vec![serde_yaml_ng::from_str(user).unwrap()]), Path::new("/x"), "test/game", vec![]).unwrap()
        };
        for (user, a, b, on) in [
            ("{}", "1", "1", false),
            ("env: {WAL_SPLITSCREEN: \"off\"}", "1", "1", false),
            ("env: {WAL_SPLITSCREEN: \"vertical\"}", "2", "2", true),
            ("env: {WAL_SPLITSCREEN: \"horizontal\", B: \"3\"}", "2", "3", true),
        ] {
            let p = own(user);
            assert_eq!((p.env["A"].as_str(), p.env["B"].as_str(), p.gamescope.enabled), (a, b, on), "{user}");
            assert_eq!((crate::split::mode(&p), crate::split::own(&p)), (None, on));
            assert!(common_keys(&p).contains(&crate::split::ENV) && !common_keys(&p).contains(&crate::split::PLAYERS_ENV));
        }
        // another game: not shown
        assert!(!common_keys(&load("system: typex\n")).contains(&crate::split::ENV));
        // the option set for every game (Batocera): only a game able to run split runs split
        assert_eq!(crate::split::mode(&load("system: typex\nenv: {WAL_SPLITSCREEN: \"vertical\"}\n")), None);
    }

    /// An option's settings: between the game's profile and the user's, only when it is on; not
    /// taken for the user's changes.
    #[test]
    fn option_settings_layer() {
        let layers = |user: &str| {
            let mut base: Value = serde_yaml_ng::from_str(DEFAULTS).expect("valid defaults.yaml");
            merge(&mut base, serde_yaml_ng::from_str("{system: typex, env: {PRO: \"0\", A: \"1\", B: \"1\"}, option_settings: {PRO: {env: {A: \"2\", B: \"2\"}, input: {keyboard: {p1: {KEY_V: ry}}}}}}").unwrap());
            Layers { id: "test/game".into(), base, sources: vec![], user: serde_yaml_ng::from_str(user).unwrap(), user_path: "/none".into() }
        };
        for (user, a, b, on) in [
            ("{}", "1", "1", false),
            ("env: {PRO: \"0\"}", "1", "1", false),
            ("env: {PRO: \"1\"}", "2", "2", true),
            ("env: {PRO: \"1\", B: \"3\"}", "2", "3", true),
        ] {
            let l = layers(user);
            let (p, reference) = (l.profile(Path::new("/x")).unwrap(), l.base_profile(Path::new("/x")).unwrap());
            assert_eq!((p.env["A"].as_str(), p.env["B"].as_str()), (a, b), "{user}");
            for p in [&p, &reference] {
                assert_eq!(p.input.keyboard["p1"].get("KEY_V").is_some_and(|v| v == "ry"), on, "{user}");
            }
        }
    }

    #[test]
    fn keyboard_follows_gamepad_table() {
        let profile = |yaml: &str| {
            let mut v = defaults_value();
            merge(&mut v, serde_yaml_ng::from_str(yaml).unwrap());
            Profile::from_value(v, Path::new("/x"), "test/game", vec![]).unwrap()
        };
        let p = profile("system: test\ninput:\n  gamepad: {x: b1, y: b3, a: b2, b: b4, l1: none, l2: none}\n  keyboard: {p1: {KEY_Z: b8, KEY_V: b8}}\n");
        let k = &p.input.keyboard["p1"];
        assert_eq!(k["KEY_LEFTCTRL"], "b1"); // top 1 = x: b1
        assert_eq!(k["KEY_LEFTALT"], "b3"); // top 2 = y
        assert_eq!(k["KEY_SPACE"], "b3"); // top 3 = r1, default
        assert_eq!(k["KEY_C"], "none"); // top 4 = l1
        assert_eq!(k["KEY_LEFTSHIFT"], "b2"); // bottom 1 = a
        assert_eq!(k["KEY_Z"], "b8"); // set by the profile: kept
        assert_eq!(k["KEY_V"], "b8"); // set by the profile to its default: kept (l2: none)
        assert_eq!(k["KEY_X"], "b7"); // bottom 3 = r2, default
        assert_eq!(p.input.keyboard["p2"]["KEY_W"], "b2"); // player 2's bottom 1
        // a racing table (a trigger as a pedal): the keyboard's own defaults
        let p = profile("system: test\ninput:\n  gamepad: {a: b4, r2: accel}\n");
        assert_eq!(p.input.keyboard["p1"]["KEY_LEFTSHIFT"], "b5");
        assert_eq!(p.input.keyboard["p1"]["KEY_C"], "b4");
    }

    #[test]
    fn dump_errors() {
        let dir = tmp("errors");
        std::fs::create_dir_all(dir.join("systemprofiles/nesica")).unwrap();
        std::fs::create_dir_all(dir.join("systemprofiles/typex")).unwrap();
        std::fs::write(dir.join("systemprofiles/nesica/twin.yaml"), "system: nesica\n").unwrap();
        std::fs::write(dir.join("systemprofiles/typex/twin.yaml"), "system: typex\n").unwrap();
        let dump = dir.join("dump");
        std::fs::create_dir_all(&dump).unwrap();
        assert!(Profile::load(dump.to_str().unwrap(), Some(&dir), &[]).is_err()); // no file
        std::fs::write(dump.join("game.exe"), "").unwrap();
        std::fs::write(dump.join("twin.windowsloader"), "game.exe\n").unwrap();
        assert!(Profile::load(dump.to_str().unwrap(), Some(&dir), &[]).is_err()); // ambiguous id
        std::fs::write(dump.join("twin.windowsloader"), "../game.exe\n").unwrap();
        assert!(Dump::find(dump.to_str().unwrap()).is_err()); // outside the dump
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn linux_loader_dump() {
        let dir = tmp("linuxdump");
        std::fs::create_dir_all(dir.join("systemprofiles/linuxloader")).unwrap();
        std::fs::create_dir_all(dir.join("systemprofiles/nesica")).unwrap();
        std::fs::write(dir.join("systemprofiles/linuxloader/hod4.yaml"), "system: linuxloader\n").unwrap();
        std::fs::write(dir.join("systemprofiles/nesica/win.yaml"), "system: nesica\n").unwrap();
        let dump = dir.join("dump");
        std::fs::create_dir_all(dump.join("elf")).unwrap();
        std::fs::write(dump.join("hod4.linuxloader"), "elf/hod4M.elf\n").unwrap();
        let d = Dump::find(dump.to_str().unwrap()).unwrap().unwrap();
        assert!(d.linux);
        assert_eq!(d.exe, PathBuf::from("elf/hod4M.elf"));
        let p = Profile::load(dump.to_str().unwrap(), Some(&dir), &[]).unwrap();
        assert_eq!((p.system.as_str(), p.exe_depth), ("linuxloader", 1));
        // each loader's own file: a Linux loader game's .windowsloader, a Windows game's
        // .linuxloader refused
        std::fs::rename(dump.join("hod4.linuxloader"), dump.join("hod4.windowsloader")).unwrap();
        assert!(Profile::load(dump.to_str().unwrap(), Some(&dir), &[]).is_err());
        std::fs::remove_file(dump.join("hod4.windowsloader")).unwrap();
        std::fs::write(dump.join("win.linuxloader"), "elf/hod4M.elf\n").unwrap();
        assert!(Profile::load(dump.to_str().unwrap(), Some(&dir), &[]).is_err());
        // one dump file per dump, of either kind
        std::fs::write(dump.join("hod4.windowsloader"), "elf/hod4M.elf\n").unwrap();
        assert!(Dump::find(dump.to_str().unwrap()).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
