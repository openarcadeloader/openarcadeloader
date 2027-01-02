//! Frontend window (`arcade-loader` without a game): every supported game, its controls
//! mapped per device (keyboard, gamepad, wheel, lightgun) into its user profile, its dump folder, and
//! its launch.

mod bindings;
mod calibration;
mod capture;
mod exit_combo;
// Wine prefixes: Linux only (the Windows launcher runs the games without one)
#[cfg(unix)]
mod prefixes;
mod virtual_pads;
// the games' runtime DLLs: Windows only (Linux: the Wine prefixes' verbs)
#[cfg(windows)]
mod runtimes;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use eframe::egui;
use serde_yaml_ng::Value;

use crate::config::{self, DUMP_EXT, Dump, dump_ext, is_dump_ext, GameOption, Layers, MapTable, OptionKind, Profile, SETTINGS, USER_PROFILES};
use crate::squashfs::{self, DumpFile};
use crate::mapping::RawKey;
use crate::eamuse_card;
use crate::exe_index;
use crate::nesica_card::{self, Card};
use crate::pad_layout::{self, Kind as LayoutKind, Layout, Settings as LayoutSettings};
use crate::players::{self, Priority, Unit};
use crate::virtual_pad::{self, VirtualPads};
use crate::wheels::{self, Calibration, Wheels};
use bindings::{Captured, Device, Row, RowKind};
use calibration::{Step, Wizard};
use capture::InputEvent;

/// `userprofiles/` file of the games' dumps: `<system>/<game>: <folder or SquashFS image>`.
const GAMEDIRS: &str = "gamedirs.yaml";
/// The window's size.
const WINDOW: [f32; 2] = [1100.0, 720.0];
/// The interface's smallest scale on a small screen: its texts still readable.
const MIN_ZOOM: f32 = 0.75;

/// The interface's scale on a screen smaller than the window, `None` on the others.
fn small_screen_zoom(monitor: egui::Vec2) -> Option<f32> {
    let fit = (monitor.x / WINDOW[0]).min(monitor.y / WINDOW[1]);
    (fit > 0.0 && fit < 1.0).then(|| fit.max(MIN_ZOOM))
}

#[cfg(test)]
mod small_screen_tests {
    use eframe::egui;

    #[test]
    fn smaller_on_a_small_screen_only() {
        let zoom = |w, h| super::small_screen_zoom(egui::vec2(w, h));
        assert_eq!(zoom(640.0, 480.0), Some(super::MIN_ZOOM));
        assert_eq!(zoom(1920.0, 1080.0), None);
        assert_eq!(zoom(1280.0, 720.0), None);
        assert_eq!(zoom(0.0, 0.0), None);
    }
}

const LOG_LINES: usize = 400;
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(10);

pub fn run(root: &Path) -> Result<()> {
    let root = root.to_path_buf();
    let title = window_title(&root);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(&title)
            .with_app_id("windows-arcade-loader")
            .with_inner_size(WINDOW),
        ..Default::default()
    };
    eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let wake = ctx.clone();
            Ok(Box::new(App::new(root, capture::start(move || wake.request_repaint()), ctx)))
        }),
    )
    .map_err(|e| anyhow::anyhow!("GUI: {e}"))
}

/// The window's title, with the version of the release package (its `VERSION` file; a source tree
/// has none).
fn window_title(root: &Path) -> String {
    let version = std::fs::read_to_string(root.join("VERSION")).unwrap_or_default();
    format!("Open Arcade Loader {}", version.trim()).trim_end().to_string()
}

struct Game {
    /// `<system>/<game>`.
    id: String,
    name: String,
    system: String,
    /// The arcade system it is listed under (`config::platform_name`).
    platform: String,
}

impl Game {
    fn slug(&self) -> &str {
        self.id.rsplit('/').next().unwrap_or(&self.id)
    }
}

/// The selected game's profile.
struct Selected {
    layers: Layers,
    profile: Profile,
}

/// The game page's tab: one of the input mapping tables, or the game's own options.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tab {
    Keyboard,
    Gamepad,
    Wheel,
    Gun,
    Players,
    Options,
}

impl Tab {
    /// The tab's mapping table (Options has none).
    fn device(self) -> Option<Device> {
        match self {
            Tab::Keyboard => Some(Device::Keyboard),
            Tab::Gamepad => Some(Device::Gamepad),
            Tab::Wheel => Some(Device::Wheel),
            Tab::Gun => Some(Device::Gun),
            Tab::Players | Tab::Options => None,
        }
    }
}

/// A connected SDL device.
struct Connected {
    name: String,
    /// Its name in the virtual gamepads (`virtual_pad::device_key`).
    key: String,
    guid: String,
    /// evdev node (the frontend's player order).
    path: Option<String>,
    is_pad: bool,
    /// SDL knows it as a wheel.
    is_wheel: bool,
    axes: Vec<i32>,
}

/// Waiting for an input to bind to a row.
struct Capture {
    device: Device,
    row: Row,
    /// The row's other inputs removed (set), else one more (add).
    replace: bool,
    started: Instant,
    /// Gun / mouse positions when the capture started.
    gun_rest: Vec<[i32; 2]>,
}

/// A lightgun or a mouse aiming like one (the launcher's order without a priority list).
struct Pointer {
    name: String,
    /// USB `vendor:product` (the priority list's id).
    id: String,
    is_gun: bool,
    pos: [i32; 2],
    offscreen: bool,
}

/// What a game's dump setting gives.
enum DumpState {
    NotSet,
    /// A folder without the game's `.windowsloader`.
    NoFile,
    /// Its image being read.
    Checking,
    /// `target`: what `run` gets (the `.windowsloader` file or the image).
    Ready { target: PathBuf, exe: String },
    Error(String),
}

type ImageResult = Result<Vec<DumpFile>, String>;

/// SquashFS images' `.windowsloader` files, read in a worker thread.
struct Images {
    results: HashMap<PathBuf, Option<ImageResult>>,
    requests: std::sync::mpsc::Sender<PathBuf>,
    done: Receiver<(PathBuf, ImageResult)>,
}

impl Images {
    fn new(ctx: egui::Context) -> Images {
        let (requests, todo) = std::sync::mpsc::channel::<PathBuf>();
        let (finished, done) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for image in todo {
                let r = squashfs::dump_files(&image).map_err(|e| format!("{e:#}"));
                if finished.send((image, r)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Images { results: HashMap::new(), requests, done }
    }

    /// The image's files, once read (asked to the worker the first time).
    fn get(&mut self, image: &Path) -> Option<&ImageResult> {
        while let Ok((path, r)) = self.done.try_recv() {
            self.results.insert(path, Some(r));
        }
        if !self.results.contains_key(image) {
            self.results.insert(image.to_path_buf(), None);
            let _ = self.requests.send(image.to_path_buf());
        }
        self.results.get(image).and_then(Option::as_ref)
    }
}

struct Running {
    child: Child,
    game: String,
}

struct App {
    root: PathBuf,
    /// The window fitted to a small screen ([`App::fit_screen`]), or the screen large enough.
    screen_fitted: bool,
    games: Vec<Game>,
    filter: String,
    /// Only the games whose dump folder is set and holds their `.windowsloader` file, saved in
    /// [`SETTINGS`].
    installed_only: bool,
    /// Only the starred games, saved in [`SETTINGS`].
    favourites_only: bool,
    /// The starred games' ids, saved in [`SETTINGS`].
    favourites: BTreeSet<String>,
    /// Only the games of these arcade systems (empty: all), saved in [`SETTINGS`].
    platforms: BTreeSet<String>,
    /// The version folder chosen per game in a merged image (none: the newest), saved in
    /// [`SETTINGS`].
    versions: BTreeMap<String, String>,
    /// Launch with debug logs (`--debug`), this session only.
    debug_logs: bool,
    /// Every game launched without its bezel artwork (`--no-bezel`), saved in [`SETTINGS`].
    no_bezel: bool,
    /// The 4:3 games stretched to the screen unless their own option says otherwise
    /// ([`config::stretch_43_setting`]), saved in [`SETTINGS`].
    stretch_43: bool,
    selected: Option<usize>,
    game: Option<Selected>,
    gamedirs: BTreeMap<String, PathBuf>,
    tab: Tab,
    /// The Options tab's text fields' drafts, until Enter or the field loses the focus.
    option_buffers: BTreeMap<String, String>,
    /// Keyboard tab: player 1-4.
    kb_player: usize,
    capture: Option<Capture>,
    inputs: Receiver<InputEvent>,
    keyboards: Option<usize>,
    devices: BTreeMap<u32, Connected>,
    /// Lightguns and mice (None: not read yet).
    pointers: Option<Vec<Pointer>>,
    status: String,
    running: Option<Running>,
    log: Arc<Mutex<Vec<String>>>,
    show_log: bool,
    /// When Esc last cancelled a capture: that press does not also close the window.
    esc_cancel: Option<Instant>,
    images: Images,
    /// Wheel calibrations (`wheels.rs`), the calibration window and its wizard.
    calibrations: Wheels,
    show_wheels: bool,
    wizard: Option<Wizard>,
    /// The last gamepad button a calibrated wheel pressed (the window's test).
    wheel_pressed: Option<&'static str>,
    /// The virtual gamepads (`virtual_pad.rs`), their window, its editor and the devices'
    /// raw inputs now.
    virtual_pads: VirtualPads,
    show_virtual: bool,
    pad_editor: Option<virtual_pads::PadEditor>,
    virtual_raw: HashMap<u64, virtual_pad::RawState>,
    /// The NESiCA card window (`nesica_card.rs`): the card edited, and as saved.
    show_card: bool,
    card: Card,
    card_saved: Option<Card>,
    /// The e-Amusement card window (`eamuse_card.rs`): the card edited, and as saved.
    show_eamuse: bool,
    eamuse: eamuse_card::Card,
    eamuse_saved: Option<eamuse_card::Card>,
    /// The players window (`players.rs`): the priority list and its selected entry.
    show_players: bool,
    priority: Priority,
    priority_selected: Option<usize>,
    /// The lightguns' and mice's priority list and its selected entry.
    pointer_priority: Priority,
    pointer_selected: Option<usize>,
    /// The button layout window (`pad_layout.rs`): the machine's gamepad layouts, the
    /// controller edited (None: every controller's layout).
    show_layout: bool,
    /// The "Exit shortcut" window.
    exit_combo: exit_combo::ExitCombo,
    pad_layout: LayoutSettings,
    layout_target: Option<String>,
    /// The gamepad of the last captured input (its own layout).
    last_pad: Option<u32>,
    /// The panel position waiting for its gamepad button, and the panel button held.
    layout_pick: Option<usize>,
    layout_pressed: Option<&'static str>,
    /// The Wine prefixes window (`prefixes.rs`), opened at start when one is missing.
    #[cfg(unix)]
    prefixes: prefixes::Prefixes,
    /// The runtimes window (`runtimes.rs`), opened at start while DLLs are downloaded.
    #[cfg(windows)]
    runtimes: runtimes::RuntimesWindow,
    /// A folder scan running (its result).
    scanning: Option<Receiver<ScanResult>>,
    /// Scanned folders that are one of several versions of a game, waiting for the user's choice.
    variants: Vec<exe_index::Found>,
    /// The executable of the game being launched, checked against the index (its MD5): the
    /// game's index and the worker's result.
    exe_check: Option<(usize, Receiver<Option<exe_index::Check>>)>,
    /// A game whose executable is not a known version: the user's go-ahead awaited.
    exe_warning: Option<(usize, exe_index::Check)>,
    /// The launcher did not start the game, its dongle answers missing: its message shown.
    answers_missing: bool,
    /// Launch targets started anyway (unknown executable): not asked again.
    exe_accepted: std::collections::HashSet<PathBuf>,
}

impl App {
    /// A screen smaller than the window (a 640x480 CRT, issue #215): the window full
    /// screen, its interface smaller. Once, when the screen's size is known.
    fn fit_screen(&mut self, ctx: &egui::Context) {
        if self.screen_fitted {
            return;
        }
        let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) else { return };
        self.screen_fitted = true;
        let Some(zoom) = small_screen_zoom(monitor) else { return };
        ctx.set_zoom_factor(ctx.zoom_factor() * zoom);
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
    }

    fn new(root: PathBuf, inputs: Receiver<InputEvent>, ctx: egui::Context) -> App {
        let mut status = String::new();
        let mut games = Vec::new();
        let mut profiles = Vec::new();
        match config::listed_game_ids(&root) {
            Ok(ids) => {
                for id in ids {
                    let profile = Layers::load(&id, &root).and_then(|l| l.profile(&root));
                    let (name, system, platform) = match &profile {
                        Ok(p) => (
                            p.name.clone().unwrap_or_else(|| id.clone()),
                            p.system.clone(),
                            p.platform.clone().unwrap_or_else(|| p.system.clone()),
                        ),
                        Err(_) => {
                            let system = id.split('/').next().unwrap_or("").to_string();
                            (id.clone(), system.clone(), system)
                        }
                    };
                    if let Ok(p) = profile {
                        profiles.push((id.clone(), p));
                    }
                    games.push(Game { id, name, system, platform });
                }
            }
            Err(e) => status = format!("{e:#}"),
        }
        #[cfg(unix)]
        let prefixes = prefixes::Prefixes::new(&root, &profiles.iter().map(|(id, p)| (id.clone(), p)).collect::<Vec<_>>());
        #[cfg(windows)]
        let runtimes = {
            let dir = profiles.first().map_or_else(|| root.join("runtimes"), |(_, p)| p.path(std::path::Path::new("runtimes")));
            runtimes::RuntimesWindow::new(dir, &profiles.iter().map(|(_, p)| p).collect::<Vec<_>>())
        };
        drop(profiles);
        games.sort_by_key(|g| g.name.to_lowercase());
        let Settings { no_bezel, stretch_43, installed_only, favourites_only, favourites, mut platforms, versions } = read_settings(&root);
        // one no game has any more would hide every game, unlisted
        platforms.retain(|p| games.iter().any(|g| g.platform == *p));
        let gamedirs = read_gamedirs(&root).unwrap_or_else(|e| {
            status = format!("{e:#}");
            BTreeMap::new()
        });
        let calibrations = wheels::load(&root).unwrap_or_else(|e| {
            status = format!("{e:#}");
            Wheels::new()
        });
        let virtual_pads = virtual_pad::load(&root).unwrap_or_else(|e| {
            status = format!("{e:#}");
            VirtualPads::new()
        });
        let card_saved = nesica_card::load(&root).unwrap_or_else(|e| {
            status = format!("{e:#}");
            None
        });
        let card = card_saved.clone().unwrap_or_else(|| Card { card_id: nesica_card::DEFAULT_ID.into(), player_name: String::new() });
        let eamuse_saved = eamuse_card::load(&root).unwrap_or_else(|e| {
            status = format!("{e:#}");
            None
        });
        let priority = players::load(&root).unwrap_or_else(|e| {
            status = format!("{e:#}");
            Priority::new()
        });
        let pointer_priority = players::load_pointers(&root).unwrap_or_else(|e| {
            status = format!("{e:#}");
            Priority::new()
        });
        let pad_layout = pad_layout::load(&root).unwrap_or_else(|e| {
            status = format!("{e:#}");
            LayoutSettings::default()
        });
        let eamuse = eamuse_saved.clone().unwrap_or_else(|| eamuse_card::Card { card_id: eamuse_card::DEFAULT_ID.into(), ..Default::default() });
        App {
            root,
            screen_fitted: false,
            games,
            filter: String::new(),
            installed_only,
            favourites_only,
            favourites,
            platforms,
            versions,
            debug_logs: false,
            no_bezel,
            stretch_43,
            selected: None,
            game: None,
            gamedirs,
            tab: Tab::Gamepad,
            option_buffers: BTreeMap::new(),
            kb_player: 1,
            capture: None,
            inputs,
            keyboards: None,
            devices: BTreeMap::new(),
            pointers: None,
            status,
            running: None,
            log: Arc::new(Mutex::new(Vec::new())),
            show_log: false,
            esc_cancel: None,
            images: Images::new(ctx),
            calibrations,
            show_wheels: false,
            wizard: None,
            wheel_pressed: None,
            virtual_pads,
            show_virtual: false,
            pad_editor: None,
            virtual_raw: HashMap::new(),
            show_card: false,
            card,
            card_saved,
            show_eamuse: false,
            eamuse,
            eamuse_saved,
            show_players: false,
            priority,
            priority_selected: None,
            pointer_priority,
            pointer_selected: None,
            show_layout: false,
            exit_combo: Default::default(),
            pad_layout,
            layout_target: None,
            last_pad: None,
            layout_pick: None,
            layout_pressed: None,
            #[cfg(unix)]
            prefixes,
            #[cfg(windows)]
            runtimes,
            scanning: None,
            variants: Vec::new(),
            exe_check: None,
            exe_warning: None,
            answers_missing: false,
            exe_accepted: Default::default(),
        }
    }

    fn select(&mut self, index: usize) {
        self.selected = Some(index);
        self.capture = None;
        // the previous game's text drafts are its (the profile still loaded), then forgotten
        self.commit_option_buffers();
        self.option_buffers.clear();
        let id = &self.games[index].id;
        match Layers::load(id, &self.root).and_then(|layers| Ok(Selected { profile: layers.profile(&self.root)?, layers })) {
            Ok(sel) => {
                self.game = Some(sel);
            }
            Err(e) => {
                self.game = None;
                self.status = format!("{e:#}");
            }
        }
    }

    // ---- mapping tables ----

    /// The edited table's path in the profile.
    fn table_path(&self, device: Device) -> Option<Vec<String>> {
        Some(match device {
            Device::Keyboard => vec!["input".into(), "keyboard".into(), format!("p{}", self.kb_player)],
            Device::Gamepad => vec!["input".into(), "gamepad".into()],
            Device::Wheel => vec!["input".into(), "wheel".into()],
            Device::Gun => vec!["input".into(), "gun".into()],
        })
    }

    /// The button layout moving the gamepad table's buttons (None: the table as written, a
    /// trigger as a pedal or the reference layout).
    fn layout_view(&self, device: Device) -> Option<Layout> {
        self.layout_view_for(device, None)
    }

    /// The same for a gamepad's input (its own layout, if any).
    fn layout_view_for(&self, device: Device, pad: Option<u32>) -> Option<Layout> {
        let layout = pad.map_or(&self.pad_layout.all, |id| self.pad_layout.for_device(&self.controller_name(id)));
        let on = self.game.as_ref().is_some_and(|s| s.profile.input.pad_layout);
        (device == Device::Gamepad && on && layout.applies(&self.table(device))).then(|| layout.clone())
    }

    /// The table in use (all the layers merged).
    fn table(&self, device: Device) -> MapTable {
        let Some(sel) = &self.game else { return MapTable::new() };
        let input = &sel.profile.input;
        match device {
            Device::Keyboard => input.keyboard.get(&format!("p{}", self.kb_player)).cloned().unwrap_or_default(),
            Device::Gamepad => input.gamepad.clone(),
            Device::Wheel => crate::mapping::wheel_table(&input.gamepad, &input.wheel),
            Device::Gun => input.gun.clone(),
        }
    }

    /// Edits a table: the user layer gets what then differs from the system profile.
    fn edit(&mut self, device: Device, f: impl FnOnce(&mut MapTable)) {
        let Some(path) = self.table_path(device) else { return };
        let mut table = self.table(device);
        f(&mut table);
        let Some(sel) = &mut self.game else { return };
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        let mut base = bindings::table_at(&sel.layers.base_in_use(), &path);
        if device == Device::Keyboard {
            // the system profile's keys as resolved (its panel keys following its gamepad table)
            base = sel
                .layers
                .base_profile(&self.root)
                .ok()
                .and_then(|p| p.input.keyboard.get(path[2]).cloned())
                .unwrap_or_default();
        }
        if device == Device::Wheel {
            // the wheel's defaults: the gamepad mapping in use
            base = crate::mapping::wheel_table(&sel.profile.input.gamepad, &base);
        }
        let diff = bindings::diff(&base, &table);
        bindings::set_at(&mut sel.layers.user, &path, bindings::table_value(&diff));
        self.save_user();
    }

    /// Sets (None: removes) a value of the user layer.
    fn set_user(&mut self, path: &[&str], value: Option<Value>) {
        if let Some(sel) = &mut self.game {
            bindings::set_at(&mut sel.layers.user, path, value);
            self.save_user();
        }
    }

    /// Writes the user profile and reloads the game's profile.
    fn save_user(&mut self) {
        let Some(sel) = &mut self.game else { return };
        let result = (|| -> Result<()> {
            let path = &sel.layers.user_path;
            let empty = sel.layers.user.as_mapping().is_none_or(|m| m.is_empty());
            if empty {
                if path.exists() {
                    std::fs::remove_file(path)?;
                }
            } else {
                std::fs::create_dir_all(path.parent().context("user profile directory")?)?;
                let text = serde_yaml_ng::to_string(&sel.layers.user)?;
                std::fs::write(path, format!("# {} - user overrides (written by the launcher GUI)\n{text}", sel.layers.id))
                    .with_context(|| format!("writing {}", path.display()))?;
            }
            sel.profile = sel.layers.profile(&self.root)?;
            Ok(())
        })();
        self.status = match result {
            Ok(()) => format!("saved {}", sel.layers.user_path.display()),
            Err(e) => format!("{e:#}"),
        };
    }

    // ---- inputs ----

    fn start_capture(&mut self, device: Device, row: Row, replace: bool) {
        let gun_rest = self.pointers.iter().flatten().map(|p| p.pos).collect();
        self.capture = Some(Capture { device, row, replace, started: Instant::now(), gun_rest });
    }

    /// The calibration of a connected device.
    fn calibration(&self, id: u32) -> Option<&Calibration> {
        wheels::find(&self.calibrations, &self.devices.get(&id)?.name)
    }

    /// A calibrated wheel's or a virtual gamepad's inputs as a gamepad's (its own SDL gamepad events dropped): None
    /// for the other devices' events.
    fn as_pad(&mut self, ev: &InputEvent) -> Option<Vec<InputEvent>> {
        let (id, raw, value) = match *ev {
            InputEvent::PadButton { id, .. } | InputEvent::PadAxis { id, .. } => {
                return (self.calibration(id).is_some() || self.virtual_of(id).is_some()).then(Vec::new);
            }
            InputEvent::JoyButton { id, index, down } => (id, RawKey::JoyButton(index), down as i32),
            InputEvent::JoyAxis { id, index, value } => (id, RawKey::JoyAxis(index), value),
            InputEvent::JoyHat { id, index, bits } => (id, RawKey::JoyHat(index), bits as i32),
            _ => return None,
        };
        if let Some(pad) = self.virtual_of(id) {
            return Some(self.virtual_events(pad, id, raw, value));
        }
        let named = self.calibration(id)?.named(raw, value);
        let mut out = Vec::new();
        for (name, value) in named {
            if matches!(raw, RawKey::JoyAxis(_)) {
                out.push(InputEvent::PadAxis { id, name, value });
            } else {
                if value != 0 {
                    self.wheel_pressed = Some(name);
                }
                out.push(InputEvent::PadButton { id, name, down: value != 0 });
            }
        }
        Some(out)
    }

    /// The calibration wizard's device: its inputs go to the wizard (true: taken).
    fn wizard_input(&mut self, ev: &InputEvent) -> bool {
        let Some(w) = &mut self.wizard else { return false };
        match *ev {
            InputEvent::JoyAxis { id, index, value } if id == w.id => w.axis_moved(index, value),
            InputEvent::JoyButton { id, index, down: true } if id == w.id => w.pressed(format!("button{index}")),
            InputEvent::JoyHat { id, index, bits } if id == w.id && bits != 0 => w.pressed(calibration::hat_source(index, bits)),
            InputEvent::JoyButton { id, .. } | InputEvent::JoyHat { id, .. } if id == w.id => {}
            InputEvent::PadButton { id, .. } | InputEvent::PadAxis { id, .. } if id == w.id => {}
            _ => return false,
        }
        true
    }

    fn poll_inputs(&mut self) {
        while let Ok(ev) = self.inputs.try_recv() {
            let taken = self.wizard_input(&ev) || self.pad_editor_input(&ev);
            let pad = if taken { None } else { self.as_pad(&ev) };
            let mut caught = None;
            if !taken {
                caught = self.capture.as_ref().and_then(|c| self.captured(c, &ev));
                // a device read as a gamepad: not its own SDL gamepad events
                if let Some(pad) = &pad {
                    if matches!(ev, InputEvent::PadButton { .. } | InputEvent::PadAxis { .. }) {
                        caught = None;
                    }
                    caught = caught.or_else(|| pad.iter().find_map(|p| self.capture.as_ref().and_then(|c| self.captured(c, p))));
                }
            }
            if caught.is_some() {
                let from = pad.as_ref().and_then(|p| p.first()).unwrap_or(&ev);
                if let InputEvent::PadButton { id, .. } | InputEvent::PadAxis { id, .. } = from {
                    self.last_pad = Some(*id);
                }
            }
            if !taken && self.exit_combo.waiting() {
                match &pad {
                    Some(events) => events.iter().for_each(|e| self.exit_combo_input(e)),
                    None => self.exit_combo_input(&ev),
                }
            } else if !taken && self.show_layout && self.capture.is_none() {
                match &pad {
                    Some(events) => events.iter().for_each(|e| self.layout_input(e)),
                    None => self.layout_input(&ev),
                }
            }
            match ev {
                InputEvent::Keyboards(n) => self.keyboards = Some(n),
                InputEvent::Added { id, name, guid, path, is_pad, is_wheel, axes } => {
                    let key = virtual_pad::device_key(&name, self.devices.values().map(|d| d.key.as_str()));
                    self.virtual_raw.clear();
                    self.devices.insert(id, Connected { name, key, guid, path, is_pad, is_wheel, axes });
                }
                InputEvent::Removed(id) => {
                    self.devices.remove(&id);
                    self.virtual_raw.clear();
                }
                InputEvent::Pointers(ref found) => {
                    self.pointers = Some(
                        found
                            .iter()
                            .map(|(name, id, is_gun)| Pointer { name: name.clone(), id: id.clone(), is_gun: *is_gun, pos: [0, 0], offscreen: false })
                            .collect(),
                    );
                }
                InputEvent::GunAxis { index, axis, value } => {
                    if let Some(p) = self.pointers.as_mut().and_then(|p| p.get_mut(index)) {
                        p.pos[axis as usize & 1] = value;
                    }
                }
                InputEvent::GunOffscreen { index, offscreen } => {
                    if let Some(p) = self.pointers.as_mut().and_then(|p| p.get_mut(index)) {
                        p.offscreen = offscreen;
                    }
                }
                InputEvent::JoyAxis { id, index, value } => {
                    if let Some(d) = self.devices.get_mut(&id) {
                        if let Some(slot) = d.axes.get_mut(index as usize) {
                            *slot = value;
                        }
                    }
                }
                InputEvent::Key(code, true) if code == crate::keys::KEY_ESC && (self.capture.is_some() || self.exit_combo.waiting()) => {
                    self.capture = None;
                    self.exit_combo.cancel();
                    self.status = "cancelled".into();
                    self.esc_cancel = Some(Instant::now());
                    continue;
                }
                _ => {}
            }
            if let Some(c) = caught {
                self.bind(c);
            }
        }
        self.exit_combo_poll();
        if self.capture.as_ref().is_some_and(|c| c.started.elapsed() > CAPTURE_TIMEOUT) {
            self.capture = None;
            self.status = "no input pressed: cancelled".into();
        }
    }

    /// The input an event gives to the capture, once pressed far enough.
    fn captured(&self, c: &Capture, ev: &InputEvent) -> Option<Captured> {
        let threshold = if c.row.kind == RowKind::Analog { 8000 } else { 16000 };
        match (c.device, ev) {
            (Device::Keyboard, InputEvent::Key(code, true)) if *code != crate::keys::KEY_ESC => {
                Some(Captured::Key(*code))
            }
            // gamepads in the Gamepad tab, calibrated wheels (their inputs as a gamepad's) in the Wheel tab
            (Device::Gamepad | Device::Wheel, InputEvent::PadButton { id, name, down: true })
                if (c.device == Device::Wheel) == self.calibration(*id).is_some() =>
            {
                Some(Captured::PadButton(name))
            }
            (Device::Gamepad | Device::Wheel, InputEvent::PadAxis { id, name, value })
                if value.abs() > threshold && (c.device == Device::Wheel) == self.calibration(*id).is_some() =>
            {
                Some(Captured::PadAxis(name, *value))
            }
            (Device::Gun, InputEvent::GunKey { code, down: true }) => Some(Captured::Key(*code)),
            (Device::Gun, InputEvent::GunOffscreen { offscreen: true, .. }) if c.row.kind != RowKind::Analog => {
                Some(Captured::GunOffscreen)
            }
            (Device::Gun, InputEvent::GunWheel { dir }) if c.row.kind != RowKind::Analog => Some(Captured::GunWheel(*dir)),
            // aiming: the axis moved far from where it was
            (Device::Gun, InputEvent::GunAxis { index, axis, value }) if c.row.kind == RowKind::Analog => {
                let rest = c.gun_rest.get(*index).map_or(0, |p| p[*axis as usize & 1]);
                ((value - rest).abs() > threshold).then_some(Captured::GunAxis(*axis))
            }
            _ => None,
        }
    }

    fn bind(&mut self, c: Captured) {
        let Some(cap) = &self.capture else { return };
        let Some((src, dst)) = bindings::binding(c, &cap.row) else {
            self.status = format!("{} needs an axis (a stick or the wheel): keep waiting", cap.row.label);
            return;
        };
        let cap = self.capture.take().expect("capture");
        let shown = bindings::source_label(cap.device, &src);
        let src = match self.layout_view_for(cap.device, self.last_pad) {
            // the button pressed is the layout's: the table gets the reference one at its place
            Some(layout) => {
                let reference = layout.to_reference(&src);
                let mut trial = self.table(cap.device);
                bindings::assign(&mut trial, cap.device, &cap.row, &reference, &dst, cap.replace);
                if layout.applies(&trial) { reference } else { src }
            }
            None => src,
        };
        self.edit(cap.device, |t| bindings::assign(t, cap.device, &cap.row, &src, &dst, cap.replace));
        self.status = format!("{}: {}  ({})", cap.row.label, shown, self.status);
    }

    // ---- dumps and launch ----

    /// The game's dump (folder or image) and whether it can be launched.
    fn dump_state(&mut self, game: usize) -> DumpState {
        let g = &self.games[game];
        let slug = g.slug().to_string();
        let Some(path) = self.gamedirs.get(&g.id).cloned() else { return DumpState::NotSet };
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(squashfs::EXT)) {
            if !path.is_file() {
                return DumpState::Error(format!("{} not found", path.display()));
            }
            return match self.images.get(&path) {
                None => DumpState::Checking,
                Some(Err(e)) => DumpState::Error(e.clone()),
                Some(Ok(files)) => match self
                    .versions
                    .get(&g.id)
                    .and_then(|v| files.iter().find(|f| f.id.eq_ignore_ascii_case(&slug) && f.key() == v))
                    .or_else(|| squashfs::newest(files.iter().filter(|f| f.id.eq_ignore_ascii_case(&slug))))
                {
                    // an image holding several games or versions: the chosen one of this game (else
                    // the newest), `<image>#<folder>`
                    Some(f) if files.len() > 1 => DumpState::Ready { target: PathBuf::from(format!("{}#{}", path.display(), f.key())), exe: f.exe.clone() },
                    Some(f) => DumpState::Ready { target: path, exe: f.exe.clone() },
                    None if files.is_empty() => DumpState::Error(format!("no .{DUMP_EXT} file at this image's root")),
                    None => DumpState::Error(format!(
                        "this image has no {slug}.{DUMP_EXT} (it has: {})",
                        files.iter().map(|f| format!("{}.{DUMP_EXT}", f.id)).collect::<Vec<_>>().join(", ")
                    )),
                },
            };
        }
        let file = path.join(format!("{slug}.{}", dump_ext(&g.system)));
        if !file.is_file() {
            return DumpState::NoFile;
        }
        match Dump::find(&file.to_string_lossy()) {
            Ok(Some(d)) => DumpState::Ready { target: file, exe: d.exe.display().to_string() },
            Ok(None) => DumpState::NoFile,
            Err(e) => DumpState::Error(format!("{e:#}")),
        }
    }

    fn set_gamedir(&mut self, id: &str, dir: Option<PathBuf>) {
        match dir {
            Some(d) => {
                // read again (the image may have changed)
                self.images.results.remove(&d);
                self.gamedirs.insert(id.to_string(), d)
            }
            None => self.gamedirs.remove(id),
        };
        if let Err(e) = write_gamedirs(&self.root, &self.gamedirs) {
            self.status = format!("{e:#}");
        }
    }

    /// Finds the dumps under a folder, in a worker thread (see [`scan_dir`]).
    fn scan(&mut self, dir: &Path, ctx: &egui::Context) {
        if self.scanning.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (root, dir, ctx) = (self.root.clone(), dir.to_path_buf(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(scan_dir(&root, &dir));
            ctx.request_repaint();
        });
        self.scanning = Some(rx);
    }

    /// The scan's result once done: the games' dumps set.
    fn poll_scan(&mut self) {
        let Some(rx) = &self.scanning else { return };
        let r = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.scanning = None;
                return;
            }
        };
        self.scanning = None;
        for (image, files) in r.images {
            self.images.results.insert(image, Some(files));
        }
        let mut count = 0;
        for (stem, target) in &r.found {
            let games: Vec<String> = self.games.iter().filter(|g| g.slug() == stem).map(|g| g.id.clone()).collect();
            for id in games {
                self.gamedirs.insert(id, target.clone());
                count += 1;
            }
        }
        let mut status = format!("{count} games found under {}", r.dir.display());
        if r.written > 0 {
            status += &format!(" ({} recognised from their executable, .{DUMP_EXT} written)", r.written);
        }
        if !r.variants.is_empty() {
            status += &format!("; {} with several versions: choose", r.variants.len());
        }
        if let Some(e) = r.errors.first() {
            status += &format!("; {} errors: {e}", r.errors.len());
        }
        self.variants.extend(r.variants);
        if let Err(e) = write_gamedirs(&self.root, &self.gamedirs) {
            status = format!("{e:#}");
        }
        for e in &r.errors {
            self.log.lock().expect("log").push(format!("scan: {e}"));
        }
        self.status = status;
    }

    /// The first scanned folder with several versions: the user chooses its game.
    fn variants_window(&mut self, ctx: &egui::Context) {
        let Some(f) = self.variants.first().cloned() else { return };
        let mut chosen: Option<Option<String>> = None;
        egui::Window::new("Which version is this game?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(
            ctx,
            |ui| {
                ui.label(format!("{}", f.root.display()));
                ui.label(format!(
                    "Its executable ({}) is the same in these versions: choose the one this folder holds.",
                    f.exe
                ));
                ui.add_space(6.0);
                for game in &f.games {
                    let names: Vec<String> = self.games.iter().filter(|g| g.slug() == game).map(|g| format!("{} ({})", g.name, g.id)).collect();
                    let label = if names.is_empty() { game.clone() } else { names.join(", ") };
                    if ui.button(label).clicked() {
                        chosen = Some(Some(game.clone()));
                    }
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Skip").on_hover_text("leave this folder unset").clicked() {
                        chosen = Some(None);
                    }
                    if self.variants.len() > 1 {
                        ui.label(format!("{} more to choose", self.variants.len() - 1));
                    }
                });
            },
        );
        let Some(choice) = chosen else { return };
        self.variants.remove(0);
        let Some(game) = choice else { return };
        if let Err(e) = write_dump_file(&self.root, &f.root, &game, &f.exe) {
            self.status = e;
            return;
        }
        let ids: Vec<String> = self.games.iter().filter(|g| g.slug() == game).map(|g| g.id.clone()).collect();
        for id in &ids {
            self.gamedirs.insert(id.clone(), f.root.clone());
        }
        self.status = match write_gamedirs(&self.root, &self.gamedirs) {
            Ok(()) => format!("{game}: {} (.{DUMP_EXT} written)", f.root.display()),
            Err(e) => format!("{e:#}"),
        };
    }

    /// The game started once its executable is checked: a version the index does not know asks
    /// the user first (the profile may not fit it).
    fn launch(&mut self, game: usize) {
        let DumpState::Ready { target, .. } = self.dump_state(game) else { return };
        if self.exe_check.is_some() {
            return;
        }
        if self.exe_accepted.contains(&target) {
            return self.start(game);
        }
        let (send, recv) = std::sync::mpsc::channel();
        let (root, id) = (self.root.clone(), self.games[game].id.clone());
        std::thread::spawn(move || {
            // unreadable: no warning, the launcher's log says why
            let _ = send.send(exe_index::check_target(&root, &id, &target).ok().flatten());
        });
        self.status = format!("{}: checking its executable…", self.games[game].name);
        self.exe_check = Some((game, recv));
    }

    fn poll_exe_check(&mut self, ctx: &egui::Context) {
        let Some((game, recv)) = &self.exe_check else { return };
        let game = *game;
        match recv.try_recv() {
            Ok(check) => {
                self.exe_check = None;
                match check {
                    Some(c) if !c.matches() => self.exe_warning = Some((game, c)),
                    _ => self.start(game),
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.exe_check = None;
                self.start(game);
            }
        }
    }

    /// The executable is not a known version: start anyway, or not.
    fn exe_warning_window(&mut self, ctx: &egui::Context) {
        let Some((game, check)) = self.exe_warning.clone() else { return };
        let mut answer: Option<bool> = None;
        egui::Window::new("⚠ Unknown game version").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(
            ctx,
            |ui| {
                ui.label(format!(
                    "{}: this dump's executable is not a version the loader was made and tested for. \
                     The game may not start, or show errors (I/O board, dongle, network...).",
                    self.games[game].name
                ));
                ui.add_space(6.0);
                ui.monospace(format!("{}\nsize {}\nmd5  {}", check.exe, check.size, check.md5));
                ui.add_space(4.0);
                ui.label("Known versions:");
                for e in &check.known {
                    ui.monospace(format!("size {}\nmd5  {}", e.size, e.md5));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("▶ Continue anyway").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(false);
                    }
                });
            },
        );
        let Some(go) = answer else { return };
        self.exe_warning = None;
        if go {
            if let DumpState::Ready { target, .. } = self.dump_state(game) {
                self.exe_accepted.insert(target);
            }
            self.start(game);
        } else {
            self.status = format!("{}: not started (unknown executable version)", self.games[game].name);
        }
    }

    /// The launcher's message (its log's last error): the game's dongle answers are missing.
    fn answers_window(&mut self, ctx: &egui::Context) {
        if !self.answers_missing {
            return;
        }
        let text = {
            let log = self.log.lock().expect("log");
            log.iter().rev().find_map(|l| l.strip_prefix("error: ")).unwrap_or("The game's dongle answers are missing.").to_string()
        };
        let mut close = false;
        egui::Window::new("⚠ Game not started").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width(520.0);
            ui.label(text);
            ui.add_space(6.0);
            close = ui.button("OK").clicked();
        });
        if close {
            self.answers_missing = false;
        }
    }

    fn start(&mut self, game: usize) {
        let DumpState::Ready { target: file, .. } = self.dump_state(game) else { return };
        // a Linux loader game uses no Wine prefix nor runtime: it starts anyway
        let wine_game = self.games[game].system != crate::linuxloader::SYSTEM;
        #[cfg(unix)]
        if wine_game && self.prefixes.busy() {
            self.status = "a Wine prefix is being set up: launch when it is done".into();
            self.prefixes.open = true;
            return;
        }
        #[cfg(windows)]
        if wine_game && self.runtimes.busy() {
            self.status = "the games' runtimes are being downloaded: launch when it is done".into();
            self.runtimes.open = true;
            return;
        }
        let g = &self.games[game];
        let result = (|| -> Result<Child> {
            let exe = std::env::current_exe()?;
            let mut cmd = Command::new(exe);
            // the game stops with the window, even when the GUI is killed or crashes (the
            // launcher stops wine on SIGTERM)
            #[cfg(unix)]
            unsafe {
                std::os::unix::process::CommandExt::pre_exec(&mut cmd, || {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    Ok(())
                });
            }
            let mut child = cmd
                .arg("run")
                .arg(&file)
                .arg("--root")
                .arg(&self.root)
                .args(self.debug_logs.then_some("--debug"))
                .args(self.no_bezel.then_some("--no-bezel"))
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .context("starting the launcher")?;
            // Windows: the launcher (and its game) ends with the window, even a killed one
            #[cfg(windows)]
            {
                static JOB: std::sync::OnceLock<Option<crate::process::Job>> = std::sync::OnceLock::new();
                if let Some(job) = JOB.get_or_init(|| crate::process::Job::new().ok()) {
                    job.adopt(&child);
                }
                // the GUI has the foreground: the launcher may give it to the game (focus.rs)
                unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id()) };
            }
            let mut log = self.log.lock().expect("log");
            log.clear();
            log.push(format!("$ arcade-loader run {}", file.display()));
            drop(log);
            for out in [child.stdout.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|e| Box::new(e) as _)]
                .into_iter()
                .flatten()
            {
                let log = self.log.clone();
                std::thread::spawn(move || {
                    for line in BufReader::new(out).lines().map_while(Result::ok) {
                        let mut log = log.lock().expect("log");
                        log.push(line);
                        if log.len() > LOG_LINES {
                            log.remove(0);
                        }
                    }
                });
            }
            Ok(child)
        })();
        match result {
            Ok(child) => {
                self.status = format!("{} started", g.name);
                self.running = Some(Running { child, game: g.name.clone() });
            }
            Err(e) => self.status = format!("{e:#}"),
        }
    }

    fn stop(&mut self) {
        if let Some(r) = &self.running {
            // the launcher stops the game on SIGTERM (wineserver -k)
            terminate(&r.child);
            self.status = format!("stopping {}", r.game);
        }
    }

    fn poll_running(&mut self, ctx: &egui::Context) {
        let Some(r) = &mut self.running else { return };
        match r.child.try_wait() {
            Ok(Some(status)) => {
                self.status = format!("{} exited ({status})", r.game);
                if status.code() == Some(crate::linuxloader::MissingAnswers::EXIT) {
                    self.status = format!("{}: not started (dongle answers missing)", r.game);
                    self.answers_missing = true;
                } else if !status.success() {
                    self.show_log = true;
                }
                self.running = None;
            }
            Ok(None) => ctx.request_repaint_after(Duration::from_millis(500)),
            Err(e) => {
                self.status = format!("{e}");
                self.running = None;
            }
        }
    }

    // ---- game options ----

    /// The option's value in use (the merged profile's environment, empty when unset).
    fn option_value(&self, key: &str) -> String {
        self.game
            .as_ref()
            .and_then(|sel| sel.profile.env.get(key))
            .cloned()
            .unwrap_or_default()
    }

    /// The option's value in the game's default (without the user layer).
    fn option_base(&self, key: &str) -> Option<String> {
        self.game
            .as_ref()?
            .layers
            .base
            .get("env")
            .and_then(|e| e.get(key))
            .and_then(Value::as_str)
            .map(str::to_string)
    }

    /// The option differs from the game's default (the user layer sets it).
    fn option_modified(&self, key: &str) -> bool {
        self.game
            .as_ref()
            .and_then(|sel| sel.layers.user.get("env"))
            .is_some_and(|e| e.get(key).is_some())
    }

    /// Sets (None: removes) the option in the user layer, when it differs from the game's
    /// default.
    fn set_option(&mut self, key: &str, value: Option<String>) {
        let store = value.filter(|v| self.option_base(key).as_deref() != Some(v.as_str()));
        self.set_user(&["env", key], store.map(Value::String));
    }

    /// A text field's draft, committed (saved when it differs from the value in use).
    fn commit_option_buffer(&mut self, key: &str) {
        let Some(buf) = self.option_buffers.get(key).cloned() else { return };
        let buf = buf.trim();
        if buf == self.option_value(key) {
            return;
        }
        self.set_option(key, Some(buf.to_string()));
        self.option_buffers.insert(key.to_string(), buf.to_string());
    }

    /// Every text field's draft committed (leaving the Options tab or the game).
    fn commit_option_buffers(&mut self) {
        for key in self.option_buffers.keys().cloned().collect::<Vec<_>>() {
            self.commit_option_buffer(&key);
        }
    }

    /// The option back to the game's default (removed from the user layer).
    fn reset_option(&mut self, key: &str) {
        self.option_buffers.remove(key);
        self.set_option(key, None);
    }

    /// Every declared option back to the game's default.
    fn reset_all_options(&mut self) {
        let Some(sel) = &mut self.game else { return };
        let keys: Vec<String> =
            sel.profile.options.iter().flat_map(|g| g.options.iter()).map(|o| o.key.clone()).collect();
        if let Some(env) = sel.layers.user.get_mut("env").and_then(Value::as_mapping_mut) {
            for key in &keys {
                env.remove(&Value::String(key.clone()));
            }
        }
        self.option_buffers.clear();
        self.save_user();
    }

    /// The game's own options (the system profile's `options`), its environment variables.
    fn options_page(&mut self, ui: &mut egui::Ui) {
        let Some(sel) = &self.game else { return };
        let options = sel.profile.options.clone();
        ui.label(
            "The game's own options (its environment variables). Changes are saved to your profile \
             and apply from the next launch.",
        );
        let mut reset_all = false;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let mut first = true;
            for (group_index, group) in options.iter().enumerate() {
                if group.options.is_empty() {
                    continue;
                }
                if !first {
                    ui.add_space(8.0);
                }
                first = false;
                if let Some(title) = &group.title {
                    ui.strong(title);
                }
                egui::Grid::new(("game-options", group_index)).num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    for opt in &group.options {
                        // The label in a row as tall as the controls, so it sits level with them.
                        let label = ui.horizontal(|ui| ui.label(opt.label.as_deref().unwrap_or(&opt.key))).inner;
                        label.on_hover_text(option_hover(opt));
                        ui.horizontal(|ui| {
                            self.option_control(ui, opt);
                            if self.option_modified(&opt.key) {
                                ui.weak("·");
                                if ui.small_button("↺").on_hover_text("reset to the game's default").clicked() {
                                    self.reset_option(&opt.key);
                                }
                            }
                        });
                        ui.end_row();
                    }
                });
            }
            ui.add_space(10.0);
            if ui.button("Reset all to the game's defaults").clicked() {
                reset_all = true;
            }
        });
        if reset_all {
            self.reset_all_options();
        }
    }

    /// One option's control (its value: the merged profile's environment variable).
    fn option_control(&mut self, ui: &mut egui::Ui, opt: &GameOption) {
        let current = self.option_value(&opt.key);
        match opt.kind {
            OptionKind::Bool => {
                let mut on = matches!(current.as_str(), "1" | "true" | "on");
                if ui.checkbox(&mut on, "").changed() {
                    self.set_option(&opt.key, Some(if on { "1".into() } else { "0".into() }));
                }
            }
            OptionKind::Number => {
                let (min, max) = (opt.min.unwrap_or(0), opt.max.unwrap_or(i32::MAX));
                let mut value: i32 = current.parse().unwrap_or(min).clamp(min, max);
                let changed = if let (Some(min), Some(max)) = (opt.min, opt.max) {
                    ui.add_sized([180.0, ui.spacing().interact_size.y], egui::Slider::new(&mut value, min..=max)).changed()
                } else {
                    ui.add(egui::DragValue::new(&mut value)).changed()
                };
                if changed {
                    self.set_option(&opt.key, Some(value.to_string()));
                }
            }
            OptionKind::Choice => {
                let selected = if opt.choices.contains(&current) { current.clone() } else { "…".to_string() };
                egui::ComboBox::from_id_salt(format!("option-{}", opt.key))
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        for c in &opt.choices {
                            if ui.selectable_label(current == *c, c).clicked() {
                                self.set_option(&opt.key, Some(c.clone()));
                            }
                        }
                    });
            }
            OptionKind::Text => {
                let buf = self.option_buffers.entry(opt.key.clone()).or_insert_with(|| current.clone());
                let edit = ui
                    .add(egui::TextEdit::singleline(buf).desired_width(240.0).font(egui::TextStyle::Monospace))
                    .on_hover_text(opt.key.clone());
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                if edit.lost_focus() || (enter && edit.has_focus()) {
                    self.commit_option_buffer(&opt.key);
                }
            }
        }
    }

    /// The global settings, saved when one is changed.
    fn save_settings(&mut self) {
        let settings = Settings {
            no_bezel: self.no_bezel,
            stretch_43: self.stretch_43,
            installed_only: self.installed_only,
            favourites_only: self.favourites_only,
            favourites: self.favourites.clone(),
            platforms: self.platforms.clone(),
            versions: self.versions.clone(),
        };
        self.status = match write_settings(&self.root, &settings) {
            Ok(()) => format!("saved {}", self.root.join(USER_PROFILES).join(SETTINGS).display()),
            Err(e) => format!("{e:#}"),
        };
    }

    /// The open game's profile read again (a global setting changed its defaults).
    fn reload_game(&mut self) {
        let Some(sel) = &mut self.game else { return };
        match Layers::load(&sel.layers.id, &self.root).and_then(|layers| Ok((layers.profile(&self.root)?, layers))) {
            Ok((profile, layers)) => (sel.profile, sel.layers) = (profile, layers),
            Err(e) => self.status = format!("{e:#}"),
        }
    }

    /// Stars the game, or removes its star.
    fn toggle_favourite(&mut self, id: &str) {
        if !self.favourites.remove(id) {
            self.favourites.insert(id.to_string());
        }
        self.save_settings();
    }

    // ---- UI ----

    fn game_list(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("🔍");
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("search").desired_width(f32::INFINITY));
        });
        let installed: Vec<bool> =
            (0..self.games.len()).map(|i| matches!(self.dump_state(i), DumpState::Ready { .. })).collect();
        ui.horizontal(|ui| {
            if ui.checkbox(&mut self.installed_only, "Installed only").changed() {
                self.save_settings();
            }
            let listed = self.games.iter().filter(|g| self.platform_listed(g)).count();
            let count = self.games.iter().zip(&installed).filter(|(g, i)| **i && self.platform_listed(g)).count();
            ui.weak(format!("{count} / {listed} installed"));
        });
        ui.horizontal(|ui| {
            if ui.checkbox(&mut self.favourites_only, "Favourites only").changed() {
                self.save_settings();
            }
            let count = self.games.iter().filter(|g| self.favourites.contains(&g.id) && self.platform_listed(g)).count();
            ui.weak(format!("{count} ★"));
        });
        self.platform_filter(ui);
        ui.separator();
        let filter = self.filter.to_lowercase();
        let mut clicked = None;
        let mut starred = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for (i, g) in self.games.iter().enumerate() {
                if !filter.is_empty() && !g.name.to_lowercase().contains(&filter) && !g.id.contains(&filter) {
                    continue;
                }
                let ready = installed[i];
                if self.installed_only && !ready {
                    continue;
                }
                if !self.platform_listed(g) {
                    continue;
                }
                let favourite = self.favourites.contains(&g.id);
                if self.favourites_only && !favourite {
                    continue;
                }
                let text = egui::RichText::new(format!("{} {}", if ready { "▶" } else { "  " }, g.name));
                ui.horizontal(|ui| {
                    if star_button(ui, favourite, 14.0).clicked() {
                        starred = Some(g.id.clone());
                    }
                    let r = ui.selectable_label(self.selected == Some(i), text).on_hover_text(format!("{} ({})", g.id, g.system));
                    if r.clicked() {
                        clicked = Some(i);
                    }
                });
            }
        });
        if let Some(id) = starred {
            self.toggle_favourite(&id);
        }
        if let Some(i) = clicked {
            self.select(i);
        }
    }

    /// Whether the systems menu lists the game's arcade system.
    fn platform_listed(&self, game: &Game) -> bool {
        self.platforms.is_empty() || self.platforms.contains(&game.platform)
    }

    /// The game list's "By system" menu: one or several arcade systems.
    fn platform_filter(&mut self, ui: &mut egui::Ui) {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for g in &self.games {
            *counts.entry(&g.platform).or_default() += 1;
        }
        let label = |p: &str| config::platform_name(p).map_or_else(|| p.to_string(), String::from);
        let mut list: Vec<(String, String, usize)> = counts.into_iter().map(|(p, n)| (label(p), p.to_string(), n)).collect();
        list.sort_by_key(|(name, ..)| name.to_lowercase());
        let shown = match self.platforms.len() {
            0 => "All systems".to_string(),
            1 => self.platforms.iter().map(|p| label(p)).collect(),
            n => format!("{n} systems"),
        };
        let mut changed = false;
        egui::ComboBox::from_id_salt("platforms")
            .selected_text(shown)
            .width(ui.available_width())
            .height(500.0)
            // several can be ticked before it closes
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                if ui.selectable_label(self.platforms.is_empty(), "All systems").clicked() {
                    self.platforms.clear();
                    changed = true;
                }
                for (name, platform, count) in list {
                    let mut on = self.platforms.contains(&platform);
                    if ui.checkbox(&mut on, format!("{name} ({count})")).changed() {
                        if on {
                            self.platforms.insert(platform);
                        } else {
                            self.platforms.remove(&platform);
                        }
                        changed = true;
                    }
                }
            });
        if changed {
            self.save_settings();
        }
    }

    fn game_page(&mut self, ui: &mut egui::Ui, index: usize) {
        let (name, id, system) = {
            let g = &self.games[index];
            (g.name.clone(), g.id.clone(), g.system.clone())
        };
        ui.horizontal(|ui| {
            if star_button(ui, self.favourites.contains(&id), 20.0).clicked() {
                self.toggle_favourite(&id);
            }
            ui.heading(&name);
            ui.label(egui::RichText::new(format!("{system} · {id}")).weak());
        });
        ui.add_space(4.0);
        self.dump_section(ui, index);
        ui.add_space(8.0);
        if self.game.is_none() {
            ui.colored_label(ui.visuals().error_fg_color, "profile error (see the status bar)");
            return;
        }
        let has_options = self
            .game
            .as_ref()
            .is_some_and(|sel| sel.profile.options.iter().any(|g| !g.options.is_empty()));
        ui.horizontal_wrapped(|ui| {
            let tabs = [
                (Tab::Keyboard, "⌨ Keyboard"),
                (Tab::Gamepad, "🎮 Gamepad"),
                (Tab::Wheel, "🚗 Wheel"),
                (Tab::Gun, "🔫 Lightgun"),
                (Tab::Players, "👥 Players"),
            ];
            for (t, label) in tabs {
                if ui.selectable_label(self.tab == t, egui::RichText::new(label).size(16.0)).clicked() {
                    self.commit_option_buffers();
                    self.tab = t;
                    self.capture = None;
                }
            }
            if has_options
                && ui
                    .selectable_label(self.tab == Tab::Options, egui::RichText::new("⚙ Options").size(16.0))
                    .on_hover_text("the game's own options")
                    .clicked()
            {
                self.commit_option_buffers();
                self.tab = Tab::Options;
                self.capture = None;
            }
        });
        ui.separator();
        match self.tab {
            Tab::Keyboard => {
                ui.horizontal(|ui| {
                    ui.label("Player");
                    for p in 1..=wal_protocol::MAX_PLAYERS {
                        if ui.selectable_label(self.kb_player == p, p.to_string()).clicked() {
                            self.kb_player = p;
                            self.capture = None;
                        }
                    }
                    if self.keyboards == Some(0) {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            "no keyboard readable in /dev/input (add your user to the input group)",
                        );
                    }
                });
            }
            Tab::Gamepad => {
                // the controllers in player order, as this game reads them
                let pads: Vec<String> = self
                    .units(true)
                    .iter()
                    .filter(|(_, u)| self.unit_is_pad(u))
                    .map(|(p, u)| format!("P{} {}", p + 1, self.unit_name(u)))
                    .collect();
                ui.label(if pads.is_empty() {
                    "No gamepad connected. This mapping applies to every gamepad (👥 Players: their order).".into()
                } else {
                    format!("Every gamepad (👥 Players: their order): {}", pads.join(", "))
                });
                let note = if self.layout_view(Device::Gamepad).is_some() {
                    let own = if self.pad_layout.devices.is_empty() { "" } else { " (controllers with their own layout differ)" };
                    format!("Buttons shown in every controller's {} layout{own} (🎮 Button layout).", layout_name(&self.pad_layout.all))
                } else if !self.game.as_ref().is_some_and(|s| s.profile.input.pad_layout) {
                    "This game's buttons are physical choices: the button layout does not apply to it.".to_string()
                } else if self.pad_layout.all.slots() != pad_layout::REFERENCE {
                    "The triggers are pedals here: the button layout does not apply to this game.".to_string()
                } else {
                    String::new()
                };
                if !note.is_empty() {
                    ui.weak(note);
                }
                self.raw_devices(ui);
                self.virtual_hint(ui);
            }
            Tab::Wheel => {
                let wheels: Vec<&str> = self
                    .devices
                    .values()
                    .filter(|d| wheels::find(&self.calibrations, &d.name).is_some())
                    .map(|d| d.name.as_str())
                    .collect();
                ui.label(
                    "Every calibrated wheel (🚗 Wheel calibration). Its defaults are this game's gamepad mapping \
                     (wheel = left stick X, gas = RT, brake = LT, clutch = right stick down); changes here are for the wheel only.",
                );
                if wheels.is_empty() {
                    ui.weak("No calibrated wheel connected.");
                } else {
                    ui.label(format!("Connected: {}", wheels.join(", ")));
                }
            }
            Tab::Gun => self.gun_header(ui),
            Tab::Players | Tab::Options => {}
        }
        if self.tab == Tab::Options {
            self.options_page(ui);
            return;
        }
        if self.tab == Tab::Players {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.players_ui(ui, true));
            return;
        }
        ui.add_space(4.0);
        self.mapping_table(ui);
    }

    fn dump_section(&mut self, ui: &mut egui::Ui, index: usize) {
        let g = &self.games[index];
        let (id, slug, name) = (g.id.clone(), g.slug().to_string(), g.name.clone());
        // the game's dump file: `.linuxloader` for a Linux loader game
        let ext = dump_ext(&g.system);
        let path = self.gamedirs.get(&id).cloned();
        let is_image = path.as_ref().is_some_and(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(squashfs::EXT)));
        let state = self.dump_state(index);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(if is_image { "Game image:" } else { "Game folder:" });
                match &path {
                    Some(d) => ui.monospace(d.display().to_string()),
                    None => ui.weak("not set"),
                };
            });
            ui.horizontal_wrapped(|ui| {
                let start = path.as_ref().and_then(|d| d.parent()).map(Path::to_path_buf);
                if ui.button("📂 Choose folder…").clicked() {
                    let mut dialog = rfd::FileDialog::new().set_title(format!("Game folder of {name}"));
                    if let Some(d) = &start {
                        dialog = dialog.set_directory(d);
                    }
                    if let Some(d) = dialog.pick_folder() {
                        self.choose_folder(&id, &slug, ext, d);
                    }
                }
                if ui.button("Choose image…").on_hover_text("the dump packed as a SquashFS image (.squashfs)").clicked() {
                    let mut dialog = rfd::FileDialog::new()
                        .set_title(format!("SquashFS image of {name}"))
                        .add_filter("SquashFS image", &[squashfs::EXT]);
                    if let Some(d) = &start {
                        dialog = dialog.set_directory(d);
                    }
                    if let Some(f) = dialog.pick_file() {
                        self.set_gamedir(&id, Some(f));
                    }
                }
                if path.is_some() && ui.button("Clear").clicked() {
                    self.set_gamedir(&id, None);
                }
                if matches!(state, DumpState::NoFile) && ui.button("Choose the game executable…").clicked() {
                    self.pick_exe(&id, &slug, ext);
                }
                ui.separator();
                let ready = matches!(state, DumpState::Ready { .. });
                match &self.running {
                    Some(r) => {
                        ui.label(format!("▶ {} running", r.game));
                        if ui.button("⏹ Stop").clicked() {
                            self.stop();
                        }
                    }
                    None => {
                        let launch = ui.add_enabled(ready, egui::Button::new(egui::RichText::new("▶ Launch").strong().size(16.0)));
                        if launch.clicked() {
                            self.launch(index);
                        }
                        ui.checkbox(&mut self.debug_logs, "Debug logs")
                            .on_hover_text("Wine's errors, DXVK's messages and the game's own debug messages in the game's log (logs folder)");
                        if ui
                            .checkbox(&mut self.no_bezel, "No bezel")
                            .on_hover_text("Every game: its bezel artwork replaced by black (saved)")
                            .changed()
                        {
                            self.save_settings();
                        }
                    }
                }
            });
            match &state {
                DumpState::NotSet => ui.weak(format!(
                    "The dump folder holding {slug}.{ext}, or its SquashFS image (Scan finds them in a folder)."
                )),
                DumpState::NoFile => ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!(
                        "No {slug}.{ext} in this folder and no known version of the game's executable found in it: \
                         choose the game executable to create it."
                    ),
                ),
                DumpState::Checking => ui.weak("reading the image…"),
                DumpState::Ready { exe, .. } if is_image => {
                    // a merged image: its games (each with its own writes)
                    let merged = match path.as_ref().and_then(|p| self.images.get(p)) {
                        Some(Ok(files)) if squashfs::is_merged(files) => {
                            format!(" · merged image: {} games ({})", files.len(), files.iter().map(|f| f.key()).collect::<Vec<_>>().join(", "))
                        }
                        _ => String::new(),
                    };
                    ui.weak(format!("✔ {slug}.{ext} in the image: {exe} (mounted with an overlay for its writes){merged}"))
                }
                DumpState::Ready { exe, .. } => ui.weak(format!("✔ {exe}")),
                DumpState::Error(e) => ui.colored_label(ui.visuals().error_fg_color, e),
            };
            // a merged image holding several versions of this game: the one to launch (saved)
            let keys = match path.as_ref().and_then(|p| self.images.get(p)) {
                Some(Ok(files)) if is_image => squashfs::game_versions(files, &slug),
                _ => Vec::new(),
            };
            if keys.len() > 1 {
                // (a pin on the newest is the same as following it)
                let chosen = self.versions.get(&id).filter(|v| keys.contains(v) && **v != keys[0]).cloned();
                let newest = format!("{} (newest)", keys[0]);
                let mut pick: Option<Option<String>> = None;
                ui.horizontal(|ui| {
                    ui.label("Version:");
                    egui::ComboBox::from_id_salt(format!("version-{id}"))
                        .selected_text(chosen.clone().unwrap_or_else(|| newest.clone()))
                        .width(460.0)
                        .show_ui(ui, |ui| {
                            // the newest once: following it (no pin) is the default
                            if ui.selectable_label(chosen.is_none(), &newest).clicked() {
                                pick = Some(None);
                            }
                            for k in keys.iter().skip(1) {
                                if ui.selectable_label(chosen.as_deref() == Some(k.as_str()), k).clicked() {
                                    pick = Some(Some(k.clone()));
                                }
                            }
                        });
                });
                if let Some(p) = pick {
                    match p {
                        Some(k) => self.versions.insert(id.clone(), k),
                        None => self.versions.remove(&id),
                    };
                    self.save_settings();
                }
            }
        });
    }

    /// The game's folder chosen: without its `<slug>.windowsloader` (`.linuxloader`), the game's
    /// executable looked for in it (`exe_index`, as the scan does) and the file written; the
    /// dump root found (the folder or one below it) becomes the game's folder.
    fn choose_folder(&mut self, id: &str, slug: &str, ext: &str, dir: PathBuf) {
        if dir.join(format!("{slug}.{ext}")).is_file() {
            return self.set_gamedir(id, Some(dir));
        }
        let index = match exe_index::load(&self.root) {
            Ok(i) => i,
            Err(e) => {
                self.set_gamedir(id, Some(dir));
                self.status = format!("{e:#}");
                return;
            }
        };
        // this game's executables only: the user named the game (another game's own
        // executable in the folder is not this one's)
        let index: Vec<exe_index::Entry> = index.into_iter().filter(|e| e.game.eq_ignore_ascii_case(slug)).collect();
        let found = exe_index::identify(&dir, &index).into_iter().find(|f| f.games.iter().any(|g| g.eq_ignore_ascii_case(slug)));
        // else a folder inside the dump: the root is above it
        let found = found.or_else(|| {
            let (root, exe) = exe_index::find_root_above(&index, slug, &dir)?;
            Some(exe_index::Found { root, games: vec![slug.to_string()], exe: exe.to_string_lossy().replace('\\', "/") })
        });
        let Some(f) = found else {
            return self.set_gamedir(id, Some(dir));
        };
        match write_dump_file(&self.root, &f.root, slug, &f.exe) {
            Ok(()) => {
                self.set_gamedir(id, Some(f.root.clone()));
                self.status = format!("{slug}: {} recognised ({slug}.{ext} written)", f.exe);
            }
            Err(e) => {
                self.set_gamedir(id, Some(dir));
                self.status = e;
            }
        }
    }

    /// Writes `<slug>.windowsloader` (`ext`: `.linuxloader` for a Linux loader game), the
    /// executable's path in the dump. The dialog opens in the folder of the game's executable
    /// (the index's), and a file that is not a known version of it is said.
    fn pick_exe(&mut self, id: &str, slug: &str, ext: &str) {
        let Some(dir) = self.gamedirs.get(id).cloned() else { return };
        let known: Vec<exe_index::Entry> =
            exe_index::load(&self.root).unwrap_or_default().into_iter().filter(|e| e.game.eq_ignore_ascii_case(slug)).collect();
        // the deepest folder of an indexed executable's path that the dump has
        let start = known
            .iter()
            .filter_map(|e| {
                let mut d = dir.clone();
                for part in e.exe.split('/').collect::<Vec<_>>().split_last()?.1 {
                    let next = d.join(part);
                    if !next.is_dir() {
                        break;
                    }
                    d = next;
                }
                Some(d)
            })
            .max_by_key(|d| d.components().count())
            .unwrap_or_else(|| dir.clone());
        let dialog = rfd::FileDialog::new().set_directory(&start);
        // an ELF has no extension of its own
        let dialog = if ext == DUMP_EXT { dialog.add_filter("Windows executable", &["exe", "EXE"]) } else { dialog };
        let Some(exe) = dialog.pick_file() else {
            return;
        };
        let Ok(rel) = exe.strip_prefix(&dir) else {
            self.status = format!("{} is not in the game folder {}", exe.display(), dir.display());
            return;
        };
        // the folder chosen is inside the dump: its root above it becomes the game's folder
        let above = exe_index::root_above(&known, slug, &dir, rel);
        let (dir, rel) = match &above {
            Some((root, rel)) => {
                self.set_gamedir(id, Some(root.clone()));
                (root.clone(), rel.as_path())
            }
            None => (dir.clone(), rel),
        };
        let file = dir.join(format!("{slug}.{ext}"));
        let rel = rel.to_string_lossy().replace('\\', "/");
        self.status = match std::fs::write(&file, format!("{rel}\n")) {
            Ok(()) => match exe_index::check_file(&self.root, id, &exe, &rel) {
                Ok(c) if !c.matches() => format!(
                    "wrote {}, but {rel} is not the game's executable the loader knows: {} (expected {})",
                    file.display(),
                    c.line(),
                    known.iter().map(|e| e.exe.as_str()).collect::<Vec<_>>().join(", ")
                ),
                _ => format!("wrote {}", file.display()),
            },
            Err(e) => format!("writing {}: {e}", file.display()),
        };
    }

    fn gun_header(&mut self, ui: &mut egui::Ui) {
        let Some(sel) = &self.game else { return };
        let enabled = sel.profile.input.guns_enabled;
        let base = sel.layers.base.get("input").and_then(|i| i.get("guns_enabled")).and_then(Value::as_bool).unwrap_or(false);
        ui.label(
            "Every lightgun, then every mouse aiming like one (players in device order: guns first, \
             or the order of 🎮 Players). \
             Aim = the gun position (x / y), pointing off screen = a gun aiming outside the screen.",
        );
        let mut on = enabled;
        ui.checkbox(&mut on, "Lightguns and mice read in this game");
        if on != enabled {
            // the user layer only when it differs from the game's default
            self.set_user(&["input", "guns_enabled"], (on != base).then_some(Value::Bool(on)));
        }
        match &self.pointers {
            None => {
                ui.weak("looking for lightguns and mice…");
            }
            Some(p) if p.is_empty() => {
                ui.weak("No lightgun or mouse readable in /dev/input (add your user to the input group).");
            }
            Some(pointers) => {
                for (i, p) in self.pointer_order(true).into_iter().map(|(player, i)| (player, &pointers[i])) {
                    ui.horizontal(|ui| {
                        ui.label(format!("P{} {} {}", i + 1, if p.is_gun { "🔫" } else { "🖱" }, p.name));
                        for (axis, v) in ["x", "y"].iter().zip(p.pos) {
                            ui.add(egui::ProgressBar::new((v as f32 + 32768.0) / 65535.0).desired_width(70.0).text(*axis));
                        }
                        if p.offscreen {
                            ui.weak("off screen");
                        }
                    });
                }
            }
        }
    }

    /// The game's own raw joystick mappings (`input.devices` of its user profile: written by
    /// hand, or by the GUI before the virtual gamepads): they go before a virtual gamepad.
    fn raw_devices(&mut self, ui: &mut egui::Ui) {
        let Some(sel) = &self.game else { return };
        let devices = sel.layers.user.get("input").and_then(|i| i.get("devices")).and_then(Value::as_mapping);
        let names: Vec<String> = devices.into_iter().flat_map(|m| m.keys()).filter_map(|k| k.as_str().map(String::from)).collect();
        for name in names {
            ui.horizontal(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, format!("{name} has its own joystick mapping in this game."));
                if ui
                    .button("Remove")
                    .on_hover_text("then read as in the other games: a gamepad, a virtual gamepad or a calibrated wheel")
                    .clicked()
                {
                    self.set_user(&["input", "devices", &name], None);
                }
            });
        }
    }

    fn mapping_table(&mut self, ui: &mut egui::Ui) {
        let Some(device) = self.tab.device() else { return };
        let Some(sel) = &self.game else { return };
        let rows = bindings::rows(&sel.profile, device);
        let table = self.table(device);
        // gamepad: the physical buttons of the machine's layout
        let view = self.layout_view(device);
        let label = |src: &str| bindings::source_label(device, &view.as_ref().map_or_else(|| src.to_string(), |l| l.to_physical(src)));
        // gamepad: the left stick on the d-pad's directions, the d-pad on the steering (as the
        // launcher adds them)
        let mut auto: MapTable = match device {
            Device::Gamepad | Device::Wheel => crate::mapping::stick_dpad(&table, |t| sel.profile.uses(t)).into_iter().collect(),
            _ => MapTable::new(),
        };
        if device == Device::Gamepad {
            auto.extend(crate::mapping::dpad_steering(&table, |t| sel.profile.uses(t)));
        }
        let mut action: Option<Action> = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Grid::new("mapping").num_columns(3).striped(true).spacing([16.0, 6.0]).show(ui, |ui| {
                for row in &rows {
                    ui.label(egui::RichText::new(&row.label).strong());
                    ui.horizontal_wrapped(|ui| {
                        let bound = bindings::bound(&table, device, row);
                        let automatic = bindings::bound(&auto, device, row);
                        if bound.is_empty() && automatic.is_empty() {
                            ui.weak("—");
                        }
                        for (src, _) in automatic {
                            let hint = if src.starts_with("dp") {
                                "automatic: the d-pad steers too, for the controllers without a stick, while the game \
                                 has no other use for it (map the d-pad to something else to free it)"
                            } else {
                                "automatic: the left stick follows the d-pad while it drives nothing the game uses \
                                 (map the stick to something else to free it)"
                            };
                            let text = format!("{} (auto)", label(&src));
                            ui.add_enabled(
                                false,
                                egui::Button::new(egui::RichText::new(text).size(15.0))
                                    .wrap_mode(egui::TextWrapMode::Extend)
                                    .min_size(egui::vec2(150.0, 28.0)),
                            )
                            .on_disabled_hover_text(hint);
                        }
                        for (src, inverted) in bound {
                            let mut text = label(&src);
                            if inverted && row.kind == RowKind::Analog {
                                text += " (inverted)";
                            }
                            let chip = ui
                                .add(
                                    egui::Button::new(egui::RichText::new(format!("{text}   ✖")).size(15.0))
                                        .wrap_mode(egui::TextWrapMode::Extend)
                                        .min_size(egui::vec2(150.0, 28.0)),
                                )
                                .on_hover_text(format!("{src}: remove"));
                            if chip.clicked() {
                                action = Some(Action::Remove(row.clone(), src));
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        let waiting = self.capture.as_ref().is_some_and(|c| c.row == *row && c.device == device);
                        if waiting {
                            let what = match (device, row.kind) {
                                (Device::Keyboard, _) => "press a key",
                                (Device::Gun, RowKind::Analog) => "aim the gun across the screen",
                                (Device::Gun, _) => "pull the trigger or press a gun button",
                                (_, RowKind::Analog) => "move the axis (right / down)",
                                (_, RowKind::Pedal) => "press the pedal / trigger",
                                _ => "press a button",
                            };
                            ui.colored_label(ui.visuals().warn_fg_color, format!("{what}… (Esc cancels)"));
                            if ui.small_button("Cancel").clicked() {
                                action = Some(Action::Cancel);
                            }
                        } else {
                            if ui.button("Replace…").on_hover_text("remove this control's inputs, then bind the one you press").clicked() {
                                action = Some(Action::Capture(row.clone(), true));
                            }
                            if ui.button("Add…").on_hover_text("keep this control's inputs and bind one more").clicked() {
                                action = Some(Action::Capture(row.clone(), false));
                            }
                        }
                    });
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Reset to the game's defaults").clicked() {
                    action = Some(Action::Reset);
                }
            });
        });
        match action {
            Some(Action::Remove(row, src)) => self.edit(device, |t| bindings::unbind(t, device, &row, &src)),
            Some(Action::Capture(row, replace)) => self.start_capture(device, row, replace),
            Some(Action::Cancel) => self.capture = None,
            Some(Action::Reset) => {
                if let Some(path) = self.table_path(device) {
                    let path: Vec<&str> = path.iter().map(String::as_str).collect();
                    self.set_user(&path, None);
                }
            }
            None => {}
        }
    }
}

// ---- button layout ----

fn layout_name(layout: &Layout) -> &'static str {
    match layout.layout {
        LayoutKind::Modern => "modern",
        LayoutKind::Classic => "classic",
        LayoutKind::Custom => "custom",
    }
}

/// A panel button's colors (Xbox face colors): fill, text.
fn panel_colors(button: &str) -> Option<(egui::Color32, egui::Color32)> {
    use egui::Color32;
    Some(match button {
        "a" => (Color32::from_rgb(0x3c, 0xa0, 0x3c), Color32::WHITE),
        "b" => (Color32::from_rgb(0xc8, 0x32, 0x32), Color32::WHITE),
        "x" => (Color32::from_rgb(0x2d, 0x6e, 0xd2), Color32::WHITE),
        "y" => (Color32::from_rgb(0xe6, 0xbe, 0x28), Color32::BLACK),
        _ => return None,
    })
}

impl App {
    fn layout_window(&mut self, ctx: &egui::Context) {
        if !self.show_layout {
            return;
        }
        let mut open = true;
        egui::Window::new("🎮 Button layout").open(&mut open).default_width(560.0).show(ctx, |ui| self.layout_ui(ui));
        if !open {
            self.show_layout = false;
            self.layout_pick = None;
        }
    }

    fn save_layout(&mut self) {
        let whose = self.layout_target.as_ref().map_or("every controller's".to_string(), |n| format!("'{n}'"));
        let name = self.target_layout().map_or("", layout_name);
        self.status = match pad_layout::save(&self.root, &self.pad_layout) {
            Ok(()) => format!("saved {whose} button layout {name}"),
            Err(e) => format!("{e:#}"),
        };
    }

    /// The layout the window edits: every controller's, or the chosen controller's own (None:
    /// that controller has none).
    fn target_layout(&self) -> Option<&Layout> {
        match &self.layout_target {
            None => Some(&self.pad_layout.all),
            Some(n) => self.pad_layout.devices.get(n),
        }
    }

    fn target_layout_mut(&mut self) -> Option<&mut Layout> {
        match &self.layout_target {
            None => Some(&mut self.pad_layout.all),
            Some(n) => self.pad_layout.devices.get_mut(n),
        }
    }

    /// A gamepad press while the window is open: shown on the panel, and given to the position
    /// waiting for one (from the chosen controller only, when one is chosen).
    fn layout_input(&mut self, ev: &InputEvent) {
        let (id, name, down) = match ev {
            InputEvent::PadButton { id, name, down } => (*id, *name, *down),
            InputEvent::PadAxis { id, name: name @ ("l2" | "r2"), value } => (*id, *name, *value > 16000),
            _ => return,
        };
        if self.calibration(id).is_some() {
            return;
        }
        if let Some(target) = &self.layout_target {
            let pad = self.controller_name(id).to_ascii_lowercase();
            if !pad.contains(&target.to_ascii_lowercase()) {
                return;
            }
        }
        let Some(button) = pad_layout::canonical(name) else { return };
        if down {
            self.layout_pressed = Some(button);
            if let Some(i) = self.layout_pick {
                if let Some(layout) = self.target_layout_mut() {
                    layout.assign(i, button);
                    self.layout_pick = None;
                    self.save_layout();
                }
            }
        } else if self.layout_pressed == Some(button) {
            self.layout_pressed = None;
        }
    }

    fn layout_ui(&mut self, ui: &mut egui::Ui) {
        ui.label(
            "The gamepad buttons playing the arcade panel's 8 buttons, in every game. The games' mappings \
             are made for the panel's positions (button 1 top left, button 5 bottom left): they follow \
             the layout. A game using the triggers as pedals keeps them as pedals.",
        );
        ui.add_space(6.0);

        // the controller: every one, or one with its own layout
        let mut connected: Vec<String> = self
            .units(true)
            .iter()
            .filter(|(_, u)| self.unit_is_pad(u))
            .map(|(_, u)| self.unit_name(u))
            .filter(|n| self.pad_layout.device_entry(n).is_none())
            .collect();
        connected.dedup();
        let shown = self.layout_target.clone().unwrap_or_else(|| "All controllers".into());
        let before_target = self.layout_target.clone();
        ui.horizontal(|ui| {
            ui.label("Controller:");
            egui::ComboBox::from_id_salt("layout_target").selected_text(shown).width(320.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.layout_target, None, "All controllers");
                for name in self.pad_layout.devices.keys() {
                    ui.selectable_value(&mut self.layout_target, Some(name.clone()), format!("{name} (own layout)"));
                }
                for name in &connected {
                    ui.selectable_value(&mut self.layout_target, Some(name.clone()), format!("{name} (connected)"));
                }
            });
        });
        if self.layout_target != before_target {
            self.layout_pick = None;
        }
        match self.layout_target.clone() {
            None => {
                let own = self.pad_layout.devices.len();
                ui.weak(if own == 0 {
                    "Every controller uses this layout.".to_string()
                } else {
                    format!("Every controller uses this layout, except the {own} with their own.")
                });
            }
            Some(name) if self.pad_layout.devices.contains_key(&name) => {
                ui.horizontal(|ui| {
                    ui.weak(format!("Controllers whose name contains \"{name}\" use this layout."));
                    if ui.button("Remove").on_hover_text("this controller uses every controller's layout again").clicked() {
                        self.pad_layout.devices.remove(&name);
                        self.layout_target = None;
                        self.layout_pick = None;
                        self.save_layout();
                    }
                });
            }
            Some(name) => {
                ui.horizontal(|ui| {
                    ui.weak("This controller uses every controller's layout.");
                    if ui.button("Give it its own layout").clicked() {
                        self.pad_layout.devices.insert(name.clone(), self.pad_layout.all.clone());
                        self.save_layout();
                    }
                });
            }
        }
        ui.add_space(6.0);

        // the layout: editable when the target has one, else every controller's shown
        let editable = self.target_layout().is_some();
        let mut layout = self.target_layout().unwrap_or(&self.pad_layout.all).clone();
        let original = layout.clone();
        let mut pick = self.layout_pick.filter(|_| editable);
        ui.add_enabled_ui(editable, |ui| {
            ui.horizontal(|ui| {
                ui.radio_value(&mut layout.layout, LayoutKind::Modern, "Modern").on_hover_text("top X Y R1 L1, bottom A B R2 L2");
                ui.radio_value(&mut layout.layout, LayoutKind::Classic, "Classic")
                    .on_hover_text("top X Y R1 R2, bottom A B L1 L2");
                ui.radio_value(&mut layout.layout, LayoutKind::Custom, "Custom")
                    .on_hover_text("your own: click a panel button, then press the gamepad button or choose it below");
            });
            if layout.layout != original.layout {
                pick = None;
            }
            ui.add_space(10.0);
            let slots = layout.slots();
            let mut clicked = None;
            for (row, title) in [(0, "Top row"), (1, "Bottom row")] {
                ui.horizontal(|ui| {
                    ui.add_sized([90.0, 64.0], egui::Label::new(title));
                    for col in 0..4 {
                        let i = row * 4 + col;
                        let button = slots[i];
                        ui.vertical(|ui| {
                            let mut text = egui::RichText::new(pad_layout::label(button)).size(22.0).strong();
                            let fill = panel_colors(button);
                            if let Some((_, fg)) = fill {
                                text = text.color(fg);
                            }
                            let mut b = egui::Button::new(text).min_size(egui::vec2(60.0, 60.0)).corner_radius(30.0);
                            if let Some((bg, _)) = fill {
                                b = b.fill(bg);
                            }
                            if pick == Some(i) {
                                b = b.stroke(egui::Stroke::new(4.0, ui.visuals().warn_fg_color));
                            } else if self.layout_pressed == Some(button) {
                                b = b.stroke(egui::Stroke::new(4.0, ui.visuals().selection.stroke.color));
                            }
                            let hover = format!("panel button {}: choose its gamepad button", i + 1);
                            if ui.add(b).on_hover_text(hover).clicked() {
                                clicked = Some(i);
                            }
                            ui.add_sized([60.0, 14.0], egui::Label::new(egui::RichText::new(format!("{}", i + 1)).weak()));
                        });
                        ui.add_space(6.0);
                    }
                });
            }
            if let Some(i) = clicked {
                pick = if pick == Some(i) { None } else { Some(i) };
            }
            ui.add_space(8.0);
            if let Some(i) = pick {
                ui.colored_label(ui.visuals().warn_fg_color, format!("Panel button {}: press a gamepad button, or choose:", i + 1));
                ui.horizontal(|ui| {
                    for b in pad_layout::REFERENCE {
                        if ui.selectable_label(slots[i] == b, egui::RichText::new(pad_layout::label(b)).size(16.0)).clicked() {
                            layout.assign(i, b);
                            pick = None;
                        }
                    }
                    if ui.small_button("Cancel").clicked() {
                        pick = None;
                    }
                });
            } else {
                ui.weak("Click a panel button to change its gamepad button (a custom layout is made from this one).");
            }
        });
        self.layout_pick = pick;
        if layout != original {
            if let Some(slot) = self.target_layout_mut() {
                *slot = layout;
            }
            self.save_layout();
        }
    }
}

// ---- wheel calibration ----

impl App {
    fn wheels_window(&mut self, ctx: &egui::Context) {
        if !self.show_wheels {
            return;
        }
        let mut open = true;
        egui::Window::new("🚗 Wheel calibration").open(&mut open).default_width(620.0).show(ctx, |ui| {
            if self.wizard.is_some() {
                self.wizard_ui(ui);
            } else {
                self.wheels_list(ui);
            }
        });
        if !open {
            self.show_wheels = false;
            self.wizard = None;
        }
    }

    fn players_window(&mut self, ctx: &egui::Context) {
        if !self.show_players {
            return;
        }
        let mut open = true;
        egui::Window::new("🎮 Players").open(&mut open).default_width(560.0).vscroll(true).show(ctx, |ui| self.players_ui(ui, false));
        if !open {
            self.show_players = false;
        }
    }

    fn save_priority(&mut self) {
        self.status = match players::save(&self.root, &self.priority) {
            Ok(()) => "saved the player priority".into(),
            Err(e) => format!("{e:#}"),
        };
    }

    /// The controllers in player order (0 first), as the launcher gives them: in the selected
    /// game (`game`: its own Players list first, its own joystick mappings), else in every game.
    fn units(&self, game: bool) -> Vec<(usize, Unit<u32>)> {
        let input = self.game.as_ref().filter(|_| game).map(|s| &s.profile.input);
        let config = |d: &Connected| {
            let name = d.name.to_ascii_lowercase();
            input.and_then(|i| i.devices.iter().find(|(m, _)| name.contains(&m.to_ascii_lowercase())).map(|(_, c)| c))
        };
        let present: Vec<_> = self
            .devices
            .iter()
            .map(|(id, d)| players::Present {
                device: players::Device { key: *id, guid: d.guid.clone(), path: d.path.clone() },
                name: d.key.clone(),
                joins: config(d).is_none() && self.calibration(*id).is_none(),
            })
            .collect();
        let own = input.map_or(&[][..], |i| &i.players);
        let mut taken: Vec<(usize, bool)> = Vec::new();
        let mut out = Vec::new();
        for (unit, pin) in players::plan(&present, &self.virtual_pads, [own, &self.priority], &players::frontend_order()) {
            let (wheel, player) = match &unit {
                Unit::Virtual(..) => (false, None),
                Unit::Device(id) => {
                    let d = &self.devices[id];
                    let c = config(d);
                    // a joystick nothing makes a controller of is not read
                    if !d.is_pad && c.is_none() && self.calibration(*id).is_none() {
                        continue;
                    }
                    let wheel = d.is_wheel || !self.unit_is_pad(&unit);
                    (wheel, c.and_then(|c| c.player).map(|p| p.saturating_sub(1)))
                }
            };
            let player = pin.or(player).unwrap_or_else(|| players::next_player(wheel, &taken));
            taken.push((player, wheel));
            out.push((player, unit));
        }
        // the pinned ones were given their player first; stable
        out.sort_by_key(|(p, _)| *p);
        out
    }

    /// Whether the Gamepad tab's mapping drives a controller.
    fn unit_is_pad(&self, unit: &Unit<u32>) -> bool {
        match unit {
            Unit::Virtual(..) => true,
            Unit::Device(id) => self.devices.get(id).is_some_and(|d| d.is_pad) && self.calibration(*id).is_none(),
        }
    }

    fn unit_name(&self, unit: &Unit<u32>) -> String {
        match unit {
            Unit::Virtual(i, _) => self.virtual_pads[*i].name.clone(),
            Unit::Device(id) => self.devices.get(id).map(|d| d.name.clone()).unwrap_or_default(),
        }
    }

    /// The virtual gamepad using a device now (in the selected game).
    fn virtual_of(&self, id: u32) -> Option<usize> {
        self.units(true).into_iter().find_map(|(_, u)| match u {
            Unit::Virtual(i, members) if members.contains(&id) => Some(i),
            _ => None,
        })
    }

    /// The name a device plays under: its virtual gamepad's, else its own.
    fn controller_name(&self, id: u32) -> String {
        self.virtual_of(id).map_or_else(|| self.unit_name(&Unit::Device(id)), |i| self.virtual_pads[i].name.clone())
    }

    /// A Players list: the selected game's own (`own`) or every game's; the gamepads' or the
    /// lightguns' and mice's (`guns`).
    fn player_list(&self, own: bool, guns: bool) -> Priority {
        let game = self.game.as_ref().map(|s| &s.profile.input);
        match (own, guns) {
            (true, false) => game.map(|i| i.players.clone()).unwrap_or_default(),
            (true, true) => game.map(|i| i.pointers.clone()).unwrap_or_default(),
            (false, false) => self.priority.clone(),
            (false, true) => self.pointer_priority.clone(),
        }
    }

    fn set_player_list(&mut self, own: bool, guns: bool, list: Priority) {
        self.virtual_raw.clear();
        if own {
            let value = (!list.is_empty()).then(|| serde_yaml_ng::to_value(&list).expect("list"));
            self.set_user(&["input", if guns { "pointers" } else { "players" }], value);
        } else if guns {
            self.pointer_priority = list;
            self.status = save_pointer_priority(&self.root, &self.pointer_priority);
        } else {
            self.priority = list;
            self.save_priority();
        }
    }

    /// A Players list and what can be added to it: (id, name, detail).
    fn player_list_ui(&mut self, ui: &mut egui::Ui, own: bool, guns: bool, connected: &[(String, String, String)]) {
        let mut list = self.player_list(own, guns);
        let mut changed = false;
        let count = |guid: &str| connected.iter().filter(|(g, _, d)| g.eq_ignore_ascii_case(guid) && !d.contains("not connected")).count();
        let empty = match (own, guns) {
            (true, _) => "Empty: the order of every game.",
            (false, false) => "Empty: the frontend's order.",
            (false, true) => "Empty: guns, then mice, in device order.",
        };
        let selected = if guns { &mut self.pointer_selected } else { &mut self.priority_selected };
        ui.push_id((own, guns), |ui| {
            if let Some(edit) = priority_list(ui, &list, selected, count, empty) {
                match edit {
                    ListEdit::Move(i, to) => {
                        let entry = list.remove(i);
                        list.insert(to, entry);
                        *selected = Some(to);
                    }
                    ListEdit::Remove(i) => {
                        list.remove(i);
                        *selected = None;
                    }
                    ListEdit::Pin(i, player) => list[i].player = player,
                }
                changed = true;
            }
            if own && !list.is_empty() && ui.button("Use the order of every game").on_hover_text("empties this game's list").clicked() {
                list.clear();
                *selected = None;
                changed = true;
            }
            ui.add_space(8.0);
            ui.strong("Available");
            if connected.is_empty() {
                ui.weak(if guns { "No lightgun or mouse found." } else { "No gamepad connected." });
            }
            let mut seen: HashMap<String, usize> = HashMap::new();
            for (guid, name, detail) in connected {
                // the n-th device of its id is listed when its id has more than n entries
                let nth = *seen.entry(guid.to_ascii_lowercase()).and_modify(|n| *n += 1).or_insert(0);
                let listed = list.iter().filter(|p| p.guid.eq_ignore_ascii_case(guid)).count() > nth;
                ui.horizontal(|ui| {
                    ui.label(name).on_hover_text(guid);
                    if !detail.is_empty() {
                        ui.weak(detail);
                    }
                    if listed {
                        ui.weak("in the list");
                    } else if ui.button("➕ Add").clicked() {
                        list.push(players::Pad::new(guid.clone(), name.trim_start_matches(['🔫', '🖱', ' ']).to_string()));
                        changed = true;
                    }
                });
            }
        });
        if changed {
            self.set_player_list(own, guns, list);
        }
    }

    /// The pointers' players (0 first) and indices, in player order: the selected game's list
    /// (`own`), every game's, then the launcher's order.
    fn pointer_order(&self, own: bool) -> Vec<(usize, usize)> {
        let devices: Vec<_> =
            self.pointers.iter().flatten().enumerate().map(|(i, p)| players::Device { key: i, guid: p.id.clone(), path: None }).collect();
        let lists = [if own { self.player_list(true, true) } else { Priority::new() }, self.pointer_priority.clone()].concat();
        players::assign(&devices, &lists)
    }

    /// The Players window (every game's lists), or a game's Players tab (`own`).
    fn players_ui(&mut self, ui: &mut egui::Ui, own: bool) {
        ui.strong(if own { "Gamepads and virtual gamepads, in this game" } else { "Gamepads and virtual gamepads" });
        ui.label(if own {
            "This game's own order: the connected ones of this list go first, P1, P2... then those of every \
             game's list (🎮 Input devices, Players). A virtual gamepad listed here plays in this game, even when it is \
             not in every game's list."
        } else {
            "By default the players follow the frontend's order (Batocera's controller settings). \
             The connected devices of this list go first, in its order: P1, P2... the others follow. \
             Two identical gamepads (same id) take their entries in the frontend's order. \
             A wheel is always P1, the first gamepad with it. A game may have its own order: its Players tab."
        });
        ui.label(
            "\"Auto\" takes the next free player. P1, P2... pins the device: always that player, even when the \
             others are not connected.",
        );
        ui.add_space(6.0);
        let mut available: Vec<(String, String, String)> = Vec::new();
        for pad in &self.virtual_pads {
            let devices = pad.devices();
            let there = devices.iter().all(|k| self.devices.values().any(|d| d.key == *k));
            let list = devices.into_iter().collect::<Vec<_>>().join(" + ");
            available.push((pad.entry(), pad.name.clone(), format!("({list}{})", if there { "" } else { ": not connected" })));
        }
        // a joystick no game reads alone is only a virtual gamepad's: listed, it would keep it from it
        for (id, d) in &self.devices {
            if d.is_pad || self.calibration(*id).is_some() {
                available.push((d.guid.clone(), d.name.clone(), String::new()));
            }
        }
        self.player_list_ui(ui, own, false, &available);

        ui.add_space(8.0);
        ui.strong(if own { "Players in this game now" } else { "Players in a game now" });
        if players::frontend_order().is_empty() {
            ui.weak("(the frontend's order is unknown here: the others in their connection order)");
        }
        let mut by_player: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for (p, unit) in self.units(own) {
            by_player.entry(p).or_default().push(self.unit_name(&unit));
        }
        for (p, names) in by_player {
            ui.label(format!("P{}: {}", p + 1, names.join(" + ")));
        }

        ui.add_space(12.0);
        ui.separator();
        ui.strong(if own { "Lightguns and mice, in this game" } else { "Lightguns and mice" });
        ui.label(if own {
            "This game's own order, before every game's."
        } else {
            "By default the lightguns first, then the mice, in device order (a keyboard's mouse part is left out, a wireless receiver's mouse is last). \
             The connected devices of this list go first, in its order: P1, P2... the others follow. \
             Two identical devices (same USB id) take their entries in device order."
        });
        ui.add_space(6.0);
        let icon = |p: &Pointer| if p.is_gun { "🔫" } else { "🖱" };
        let guns: Vec<_> =
            self.pointers.iter().flatten().map(|p| (p.id.clone(), format!("{} {}", icon(p), p.name), String::new())).collect();
        self.player_list_ui(ui, own, true, &guns);
        ui.add_space(8.0);
        ui.strong(if own { "Players in this game now" } else { "Players in a game now" });
        let pointers = self.pointers.as_deref().unwrap_or_default();
        for (player, i) in self.pointer_order(own) {
            ui.label(format!("P{}: {} {}", player + 1, icon(&pointers[i]), pointers[i].name));
        }
    }

    fn card_window(&mut self, ctx: &egui::Context) {
        if !self.show_card {
            return;
        }
        let mut open = true;
        egui::Window::new("🎫 NESiCA card").open(&mut open).default_width(460.0).show(ctx, |ui| {
            ui.label(
                "The card of every NESiCA game and of Half-Life 2: Survivor. The games with the \
                 option \"Insert the card automatically\" insert it by themselves when it is saved \
                 here; else insert it with the card button, F4. Each game registers a new card \
                 once, in the game, and keeps its own progress on it. A new card id starts over in \
                 every game.",
            );
            ui.add_space(8.0);
            egui::Grid::new("card").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Player name");
                ui.add(egui::TextEdit::singleline(&mut self.card.player_name).char_limit(nesica_card::NAME_MAX).hint_text("the game's own"))
                    .on_hover_text("shown by the games whose card has a name (Fighting EX Layer); empty: the game's (NO-NAME)");
                ui.end_row();
                ui.label("Card id");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.card.card_id).char_limit(16).font(egui::TextStyle::Monospace));
                    if ui.button("🔄 New card").on_hover_text("a new card id: no progress in any game").clicked() {
                        self.card.card_id = nesica_card::new_id();
                    }
                });
                ui.end_row();
            });
            let valid = nesica_card::valid_id(&self.card.card_id);
            if !valid {
                ui.colored_label(ui.visuals().error_fg_color, "the card id is 16 digits");
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let changed = self.card_saved.as_ref() != Some(&self.card);
                if ui.add_enabled(valid && changed, egui::Button::new("💾 Save")).clicked() {
                    self.status = match nesica_card::save(&self.root, &self.card) {
                        Ok(()) => {
                            self.card_saved = Some(self.card.clone());
                            "saved the NESiCA card".into()
                        }
                        Err(e) => format!("{e:#}"),
                    };
                }
                if changed && let Some(saved) = &self.card_saved {
                    if ui.button("Undo").clicked() {
                        self.card = saved.clone();
                    }
                }
                if self.card_saved.is_none() {
                    ui.label(format!("not saved: the games use card {}", nesica_card::DEFAULT_ID));
                }
            });
        });
        if !open {
            self.show_card = false;
        }
    }

    fn eamuse_window(&mut self, ctx: &egui::Context) {
        if !self.show_eamuse {
            return;
        }
        let mut open = true;
        egui::Window::new("🎫 e-Amusement card").open(&mut open).default_width(460.0).show(ctx, |ui| {
            ui.label(
                "The card every Konami game reads (inserted or touched with the card input, F4). \
                 With a PIN, the loader's e-Amusement server registers the card with it: the game \
                 only asks the PIN (Metal Gear Arcade's reader types it, START touches the card). \
                 Each game keeps its own progress on it. A new card id starts over in every game. \
                 Player 2's card is for games with a reader per player (Hello! Pop'n Music), \
                 inserted with player 2's card input.",
            );
            ui.add_space(8.0);
            egui::Grid::new("eamuse").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Card id");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.eamuse.card_id).char_limit(16).font(egui::TextStyle::Monospace));
                    if ui.button("🔄 New card").on_hover_text("a new card id: no progress in any game").clicked() {
                        self.eamuse.card_id = eamuse_card::new_id();
                    }
                });
                ui.end_row();
                ui.label("PIN");
                ui.add(egui::TextEdit::singleline(&mut self.eamuse.pin).char_limit(4).font(egui::TextStyle::Monospace).hint_text("none"))
                    .on_hover_text("4 digits: the card registered with this PIN; empty: registered on the game's screens");
                ui.end_row();
                ui.label("Player 2 card id");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.eamuse.card2_id).char_limit(16).font(egui::TextStyle::Monospace).hint_text("none"))
                        .on_hover_text("player 2's card, in player 2's reader (games with a reader per player); empty: none");
                    if ui.button("🔄 New card").on_hover_text("a new card id for player 2").clicked() {
                        self.eamuse.card2_id = eamuse_card::new_id();
                    }
                });
                ui.end_row();
                ui.label("Player 2 PIN");
                ui.add(egui::TextEdit::singleline(&mut self.eamuse.pin2).char_limit(4).font(egui::TextStyle::Monospace).hint_text("none"))
                    .on_hover_text("4 digits: player 2's card registered with this PIN");
                ui.end_row();
            });
            let card2_ok = self.eamuse.card2_id.is_empty() || eamuse_card::valid_id(&self.eamuse.card2_id);
            let valid = eamuse_card::valid_id(&self.eamuse.card_id)
                && eamuse_card::valid_pin(&self.eamuse.pin)
                && card2_ok
                && eamuse_card::valid_pin(&self.eamuse.pin2)
                && !self.eamuse.card2_id.eq_ignore_ascii_case(&self.eamuse.card_id);
            if !eamuse_card::valid_id(&self.eamuse.card_id) || !card2_ok {
                ui.colored_label(ui.visuals().error_fg_color, "a card id is 16 hex digits (e.g. E004010027104B1D)");
            }
            if !eamuse_card::valid_pin(&self.eamuse.pin) || !eamuse_card::valid_pin(&self.eamuse.pin2) {
                ui.colored_label(ui.visuals().error_fg_color, "a PIN is 4 digits");
            }
            if self.eamuse.card2_id.eq_ignore_ascii_case(&self.eamuse.card_id) {
                ui.colored_label(ui.visuals().error_fg_color, "player 2's card must differ from player 1's");
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let changed = self.eamuse_saved.as_ref() != Some(&self.eamuse);
                if ui.add_enabled(valid && changed, egui::Button::new("💾 Save")).clicked() {
                    self.status = match eamuse_card::save(&self.root, &self.eamuse) {
                        Ok(()) => {
                            self.eamuse_saved = Some(self.eamuse.clone());
                            "saved the e-Amusement card".into()
                        }
                        Err(e) => format!("{e:#}"),
                    };
                }
                if changed && let Some(saved) = &self.eamuse_saved {
                    if ui.button("Undo").clicked() {
                        self.eamuse = saved.clone();
                    }
                }
                if self.eamuse_saved.is_none() {
                    ui.label(format!("not saved: the games use card {}", eamuse_card::DEFAULT_ID));
                }
            });
        });
        if !open {
            self.show_eamuse = false;
        }
    }

    fn save_calibrations(&mut self) {
        self.status = match wheels::save(&self.root, &self.calibrations) {
            Ok(()) => "saved the wheel calibrations".into(),
            Err(e) => format!("{e:#}"),
        };
    }

    fn wheels_list(&mut self, ui: &mut egui::Ui) {
        ui.label(
            "A calibrated wheel is read as a gamepad in every game: steering = left stick X, gas = RT (R2), \
             brake = LT (L2), clutch = right stick down, its buttons as the gamepad buttons you choose, \
             at the gamepad's full ranges. Each game's Wheel tab maps it (by default as its gamepad).",
        );
        ui.add_space(6.0);
        let mut start = None;
        let mut forget = None;
        let mut shifter = None;
        if self.devices.is_empty() {
            ui.weak("No wheel or joystick connected.");
        }
        for (id, d) in &self.devices {
            let cal = wheels::find(&self.calibrations, &d.name);
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.strong(&d.name);
                    match cal {
                        Some(_) => ui.colored_label(egui::Color32::from_rgb(80, 180, 80), "✔ calibrated"),
                        None if d.is_pad => ui.weak("(gamepad)"),
                        None => ui.weak("not calibrated"),
                    };
                    let text = if cal.is_some() { "Calibrate again…" } else { "Calibrate…" };
                    if ui.button(text).clicked() {
                        start = Some((*id, d.name.clone(), d.axes.clone()));
                    }
                    if let Some(cal) = cal {
                        let text = if cal.buttons.contains_key("gear1") { "Shifter again…" } else { "Shifter…" };
                        if ui
                            .button(text)
                            .on_hover_text("An H shifter plugged into the wheel: its gears, the rest of the calibration kept.")
                            .clicked()
                        {
                            shifter = Some((*id, d.name.clone(), d.axes.clone(), cal.clone()));
                        }
                    }
                    if cal.is_some() && ui.button("Forget").clicked() {
                        forget = Some(d.name.clone());
                    }
                });
                if let Some(cal) = cal {
                    calibration_test(ui, cal, &d.axes, self.wheel_pressed);
                }
            });
        }
        let offline: Vec<String> = self
            .calibrations
            .keys()
            .filter(|n| !self.devices.values().any(|d| d.name.eq_ignore_ascii_case(n)))
            .cloned()
            .collect();
        for n in offline {
            ui.horizontal(|ui| {
                ui.label(format!("{n} (calibrated, not connected)"));
                if ui.button("Forget").clicked() {
                    forget = Some(n.clone());
                }
            });
        }
        if let Some((id, name, axes)) = start {
            self.capture = None;
            self.wizard = Some(Wizard::new(id, name, &axes));
        }
        if let Some((id, name, axes, cal)) = shifter {
            self.capture = None;
            self.wizard = Some(Wizard::shifter(id, name, &axes, cal));
        }
        if let Some(n) = forget {
            self.calibrations.remove(&n);
            self.save_calibrations();
        }
    }

    fn wizard_ui(&mut self, ui: &mut egui::Ui) {
        let Some(w) = &self.wizard else { return };
        let axes = self.devices.get(&w.id).map(|d| d.axes.clone()).unwrap_or_default();
        ui.strong(&w.name);
        if !self.devices.contains_key(&w.id) {
            ui.colored_label(ui.visuals().error_fg_color, "disconnected");
        }
        ui.add_space(4.0);
        ui.label(egui::RichText::new(w.instruction()).size(16.0));
        if !w.note.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &w.note);
        }
        let mut rotation = None;
        if matches!(w.step, Step::Start | Step::Left | Step::Right) {
            ui.horizontal(|ui| {
                ui.label("Wheel rotation, stop to stop (degrees):");
                let mut r = w.cal.rotation.unwrap_or(900);
                if ui.add(egui::DragValue::new(&mut r).range(90..=2520).speed(10)).changed() {
                    rotation = Some(r);
                }
            })
            .response
            .on_hover_text(
                "As the wheel is set (its driver or software may lock it to less). The games steer over \
                 their cabinet's lock (270 degrees unless the game's profile says otherwise): full lock \
                 that far, the rest of the turn held there.",
            );
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (i, v) in axes.iter().enumerate() {
                ui.label(format!("Axis {i}"));
                ui.add(egui::ProgressBar::new((*v as f32 + 32768.0) / 65535.0).desired_width(70.0));
            }
        });
        if w.cal != Calibration::default() {
            ui.add_space(4.0);
            calibration_test(ui, &w.cal, &axes, None);
            if !w.cal.buttons.is_empty() {
                let list: Vec<String> = w.cal.buttons.iter().map(|(p, s)| format!("{} = {}", p, bindings::joy_label(s))).collect();
                ui.weak(list.join(", "));
            }
        }
        ui.add_space(6.0);
        let step = w.step;
        if let (Some(r), Some(w)) = (rotation, &mut self.wizard) {
            w.cal.rotation = Some(r);
        }
        let mut done = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            let Some(w) = &mut self.wizard else { return };
            match step {
                Step::Done => done = ui.button(egui::RichText::new("Save").strong()).clicked(),
                Step::Button(_) => {
                    if ui.button("Skip").clicked() {
                        w.skip();
                    }
                }
                Step::Start => {
                    if ui.button("Next").clicked() {
                        w.next();
                    }
                }
                _ => {
                    if ui.button("Next").clicked() {
                        w.next();
                    }
                    if ui.button("Skip").clicked() {
                        w.skip();
                    }
                }
            }
            cancel = ui.button("Cancel").clicked();
        });
        if done {
            if let Some(w) = self.wizard.take() {
                self.calibrations.insert(w.name, w.cal);
                self.save_calibrations();
            }
        } else if cancel {
            self.wizard = None;
        }
    }
}

/// A calibration's gamepad values for the axes now: steering, pedals, the last button.
fn calibration_test(ui: &mut egui::Ui, cal: &Calibration, axes: &[i32], pressed: Option<&str>) {
    let raw = |axis: u8| axes.get(axis as usize).copied().unwrap_or(0);
    ui.horizontal_wrapped(|ui| {
        if let Some(s) = cal.steering {
            let v = s.value(raw(s.axis));
            ui.label("Steering");
            ui.add(egui::ProgressBar::new((v as f32 + 32768.0) / 65535.0).desired_width(120.0).text(v.to_string()));
        }
        for (label, pedal) in [("Gas", cal.gas), ("Brake", cal.brake), ("Clutch", cal.clutch)] {
            if let Some(p) = pedal {
                let v = p.value(raw(p.axis));
                ui.label(label);
                ui.add(egui::ProgressBar::new(v as f32 / 32767.0).desired_width(90.0).text(v.to_string()));
            }
        }
        if let Some(name) = pressed {
            ui.label(format!("last button: {}", bindings::source_label(Device::Gamepad, name)));
        }
    });
}

/// The window closed: the running game stops with it.
impl Drop for App {
    fn drop(&mut self) {
        let Some(r) = &mut self.running else { return };
        eprintln!("gui: stopping {}", r.game);
        terminate(&r.child);
        // the launcher kills wine (wineserver -k) and exits
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if !matches!(r.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = r.child.kill();
    }
}

/// Asks a running launcher to stop its game and exit: SIGTERM (Linux), its stop event (Windows).
fn terminate(child: &Child) {
    #[cfg(unix)]
    let _ = Command::new("kill").args(["-TERM", &child.id().to_string()]).status();
    #[cfg(windows)]
    crate::process::request_stop(child.id());
}

enum Action {
    Remove(Row, String),
    Capture(Row, bool),
    Cancel,
    Reset,
}

/// An option's hover text: its environment variable, and its description when it has one.
fn option_hover(opt: &GameOption) -> String {
    match &opt.description {
        Some(d) => format!("{}\n\n{d}", opt.key),
        None => opt.key.clone(),
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.fit_screen(ctx);
        self.poll_inputs();
        self.poll_running(ctx);
        self.poll_exe_check(ctx);
        #[cfg(unix)]
        self.prefixes.poll(ctx);
        #[cfg(windows)]
        self.runtimes.poll(ctx);
        self.poll_scan();
        if self.capture.is_some() || self.show_layout || self.exit_combo.waiting() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Open Arcade Loader");
                ui.separator();
                let scan = ui
                    .add_enabled(self.scanning.is_none(), egui::Button::new("🔎 Scan a folder of dumps…"))
                    .on_hover_text(format!(
                        "set the games' dumps from a folder: dump folders with their .{DUMP_EXT} file, SquashFS \
                         images, and game folders without the file (one per game), recognised from their \
                         executable (its .{DUMP_EXT} file written there)"
                    ));
                if scan.clicked() {
                    if let Some(dir) = rfd::FileDialog::new().set_title("Folder of game dumps").pick_folder() {
                        self.scan(&dir, ui.ctx());
                    }
                }
                if self.scanning.is_some() {
                    ui.spinner();
                    ui.label("scanning…");
                }
                ui.toggle_value(&mut self.show_log, "📄 Game log");
                #[cfg(unix)]
                ui.toggle_value(&mut self.prefixes.open, "🍷 Wine prefixes")
                    .on_hover_text("the Wine prefixes the games run in: unpack or install a missing one");
                #[cfg(windows)]
                ui.toggle_value(&mut self.runtimes.open, "📦 Runtimes")
                    .on_hover_text("the DLLs the games use that Windows lacks, downloaded into the loader's runtimes folder");
                ui.menu_button("🎮 Input devices", |ui| {
                    ui.toggle_value(&mut self.show_wheels, "🚗 Wheel calibration")
                        .on_hover_text("calibrate a wheel and its pedals: then read as a gamepad in every game");
                    ui.toggle_value(&mut self.show_virtual, "🕹 Virtual gamepads")
                        .on_hover_text("gamepads made of the controls of one or several joysticks");
                    ui.toggle_value(&mut self.show_layout, "🎮 Button layout")
                        .on_hover_text("the gamepad's 8 arcade buttons: modern, classic or your own layout, in every game");
                    ui.toggle_value(&mut self.show_players, "🎮 Players")
                        .on_hover_text("which gamepad is player 1, 2...: a priority list over the frontend's order");
                    self.exit_combo_toggle(ui);
                });
                ui.menu_button("🎫 Cards", |ui| {
                    ui.toggle_value(&mut self.show_card, "🎫 NESiCA card")
                        .on_hover_text("your player card in every NESiCA game: player name and card id");
                    ui.toggle_value(&mut self.show_eamuse, "🎫 e-Amusement card")
                        .on_hover_text("your player card in every Konami game: card id and PIN");
                });
                ui.separator();
                if ui
                    .checkbox(&mut self.stretch_43, "Stretch 4:3 games")
                    .on_hover_text(
                        "Every 4:3 game the loader can stretch: its picture over the whole screen, no black bars \
                         (saved). A game's own \"Keep aspect ratio\", in its Options tab, wins.",
                    )
                    .changed()
                {
                    self.save_settings();
                    self.reload_game();
                }
            });
        });
        // Esc (window focused, no game running, no input awaited) quits, as Exit
        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape))
            && self.capture.is_none()
            && !self.exit_combo.waiting()
            && self.running.is_none()
            && self.esc_cancel.is_none_or(|t| t.elapsed() > Duration::from_millis(500));
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let exit = ui.button(egui::RichText::new("Exit").size(16.0)).on_hover_text("quit the launcher (Esc); a running game stops");
                    if exit.clicked() || esc {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
            });
        });
        if self.show_log {
            egui::Panel::bottom("log").resizable(true).default_size(200.0).show(ui, |ui| {
                egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink(false).show(ui, |ui| {
                    for line in self.log.lock().expect("log").iter() {
                        ui.monospace(line);
                    }
                });
            });
        }
        #[cfg(unix)]
        self.prefixes.window(ui.ctx());
        #[cfg(windows)]
        self.runtimes.window(ui.ctx());
        self.variants_window(ui.ctx());
        self.exe_warning_window(ui.ctx());
        self.answers_window(ui.ctx());
        self.wheels_window(ui.ctx());
        self.virtual_window(ui.ctx());
        self.players_window(ui.ctx());
        self.layout_window(ui.ctx());
        self.exit_combo_window(ui.ctx());
        self.card_window(ui.ctx());
        self.eamuse_window(ui.ctx());
        // (narrower on a small screen: the game's page needs the width)
        let list = if ui.ctx().zoom_factor() < 1.0 { 200.0 } else { 320.0 };
        egui::Panel::left("games").resizable(true).default_size(list).show(ui, |ui| self.game_list(ui));
        egui::CentralPanel::default().show(ui, |ui| match self.selected {
            Some(i) => self.game_page(ui, i),
            None => {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| {
                    ui.heading(format!("{} games", self.games.len()));
                    ui.label("Choose a game on the left to map its controls and set its dump folder.");
                });
            }
        });
    }
}

/// A game's favourite star: filled when it is one.
fn star_button(ui: &mut egui::Ui, favourite: bool, size: f32) -> egui::Response {
    let star = egui::RichText::new(if favourite { "★" } else { "☆" }).size(size);
    let star = if favourite { star.color(ui.visuals().warn_fg_color) } else { star.weak() };
    ui.add(egui::Button::new(star).frame(false))
        .on_hover_text(if favourite { "remove from the favourites" } else { "add to the favourites" })
}

/// The GUI's global settings ([`SETTINGS`]).
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Settings {
    #[serde(default)]
    no_bezel: bool,
    #[serde(default)]
    stretch_43: bool,
    #[serde(default)]
    installed_only: bool,
    #[serde(default)]
    favourites_only: bool,
    /// `<system>/<game>` ids.
    #[serde(default)]
    favourites: BTreeSet<String>,
    /// The arcade systems listed (empty: all).
    #[serde(default)]
    platforms: BTreeSet<String>,
    /// `<system>/<game>` -> the version folder chosen in a merged image (none: the newest).
    #[serde(default)]
    versions: BTreeMap<String, String>,
}

fn read_settings(root: &Path) -> Settings {
    let path = root.join(USER_PROFILES).join(SETTINGS);
    std::fs::read_to_string(&path).ok().and_then(|t| serde_yaml_ng::from_str::<Option<Settings>>(&t).ok().flatten()).unwrap_or_default()
}

fn write_settings(root: &Path, settings: &Settings) -> Result<()> {
    let path = root.join(USER_PROFILES).join(SETTINGS);
    std::fs::create_dir_all(root.join(USER_PROFILES))?;
    let text = serde_yaml_ng::to_string(settings)?;
    std::fs::write(&path, format!("# Launcher GUI settings\n{text}")).with_context(|| format!("writing {}", path.display()))
}

fn read_gamedirs(root: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let path = root.join(USER_PROFILES).join(GAMEDIRS);
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let dirs: Option<BTreeMap<String, PathBuf>> =
        serde_yaml_ng::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(dirs.unwrap_or_default())
}

fn write_gamedirs(root: &Path, dirs: &BTreeMap<String, PathBuf>) -> Result<()> {
    let path = root.join(USER_PROFILES).join(GAMEDIRS);
    std::fs::create_dir_all(root.join(USER_PROFILES))?;
    let text = serde_yaml_ng::to_string(dirs)?;
    std::fs::write(&path, format!("# Game dump folders (launcher GUI): <system>/<game>: <folder>\n{text}"))
        .with_context(|| format!("writing {}", path.display()))
}

/// A folder scan's dumps.
struct ScanResult {
    dir: PathBuf,
    /// (game id, lower case; the dump folder or image).
    found: Vec<(String, PathBuf)>,
    /// The images' `.windowsloader` files.
    images: Vec<(PathBuf, ImageResult)>,
    /// `.windowsloader` files written (folders recognised from their executable).
    written: usize,
    /// Folders recognised as one of several variants of a dump: the user chooses.
    variants: Vec<exe_index::Found>,
    errors: Vec<String>,
}

/// The dumps under a folder: dump folders (their `<gameid>.windowsloader` files), SquashFS
/// images (the `.windowsloader` files at their root, nothing else read in them), and the
/// folder's subfolders without either (one game each) recognised from their executable's MD5
/// (`exe_index`): their `.windowsloader` file written.
fn scan_dir(root: &Path, dir: &Path) -> ScanResult {
    let mut r = ScanResult { dir: dir.to_path_buf(), found: Vec::new(), images: Vec::new(), written: 0, variants: Vec::new(), errors: Vec::new() };
    let mut files = Vec::new();
    find_dump_files(dir, 4, &mut files);
    for file in &files {
        if file.extension().is_some_and(|e| e.eq_ignore_ascii_case(squashfs::EXT)) {
            let res = squashfs::dump_files(file).map_err(|e| format!("{e:#}"));
            match &res {
                // (one entry per game, whatever its versions)
                Ok(f) => {
                    for d in f {
                        let found = (d.id.to_ascii_lowercase(), file.clone());
                        if !r.found.contains(&found) {
                            r.found.push(found);
                        }
                    }
                }
                Err(e) => r.errors.push(e.clone()),
            }
            r.images.push((file.clone(), res));
        } else if let Some(parent) = file.parent() {
            r.found.push((file.file_stem().unwrap_or_default().to_string_lossy().to_ascii_lowercase(), parent.to_path_buf()));
        }
    }
    let index = match exe_index::load(root) {
        Ok(i) => i,
        Err(e) => {
            r.errors.push(format!("{e:#}"));
            return r;
        }
    };
    // the games of the list only (not the work in progress ones, `wip: true`)
    let listed: Vec<String> = config::listed_game_ids(root)
        .unwrap_or_default()
        .iter()
        .filter_map(|id| Some(id.split_once('/')?.1.to_ascii_lowercase()))
        .collect();
    let index: Vec<exe_index::Entry> = index.into_iter().filter(|e| listed.contains(&e.game.to_ascii_lowercase())).collect();
    // the subfolders holding no dump (one game each), else the folder itself (a game's folder)
    let mut folders: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(entries) => entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect(),
        Err(e) => {
            r.errors.push(format!("reading {}: {e}", dir.display()));
            Vec::new()
        }
    };
    folders.sort();
    folders.retain(|d| !files.iter().any(|f| f.starts_with(d)));
    let mut recognised = Vec::new();
    for folder in &folders {
        recognised.extend(exe_index::identify(folder, &index));
    }
    if recognised.is_empty() && files.is_empty() {
        recognised = exe_index::identify(dir, &index);
    }
    for f in recognised {
        if f.games.len() > 1 {
            r.variants.push(f);
            continue;
        }
        match write_dump_file(root, &f.root, &f.games[0], &f.exe) {
            Ok(()) => {
                r.written += 1;
                r.found.push((f.games[0].clone(), f.root));
            }
            Err(e) => r.errors.push(e),
        }
    }
    r
}

/// Writes `<game>.windowsloader` in a dump recognised from its executable.
/// `<game>.windowsloader` (a Linux loader game's `.linuxloader`) in dump `root` (`profiles`: the
/// profiles' root).
fn write_dump_file(profiles: &Path, root: &Path, game: &str, exe: &str) -> Result<(), String> {
    let file = root.join(format!("{game}.{}", config::game_dump_ext(profiles, game)));
    std::fs::write(&file, format!("{exe}\n")).map_err(|e| format!("{game}: writing {}: {e}", file.display()))
}

fn find_dump_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        let Ok(kind) = e.file_type() else { continue };
        let ext = |x: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(x));
        if kind.is_file() && (path.extension().is_some_and(is_dump_ext) || ext(squashfs::EXT)) {
            out.push(path);
        } else if kind.is_dir() && depth > 0 {
            find_dump_files(&path, depth - 1, out);
        }
    }
}

/// Saves the lightguns' and mice's priority list: the status line.
fn save_pointer_priority(root: &std::path::Path, list: &Priority) -> String {
    match players::save_pointers(root, list) {
        Ok(()) => "saved the lightgun and mouse priority".into(),
        Err(e) => format!("{e:#}"),
    }
}

/// The devices of a controller.
fn unit_devices(unit: &Unit<u32>) -> &[u32] {
    match unit {
        Unit::Device(id) => std::slice::from_ref(id),
        Unit::Virtual(_, members) => members,
    }
}

/// A change asked in a priority list, of its n-th entry.
enum ListEdit {
    Move(usize, usize),
    Remove(usize),
    /// Its pinned player (1: P1), none: the next one free.
    Pin(usize, Option<usize>),
}

/// A priority list, the player of each entry, and its Up / Down / Remove buttons; `connected`:
/// the devices of an id. The change asked.
fn priority_list(
    ui: &mut egui::Ui,
    list: &[players::Pad],
    selected: &mut Option<usize>,
    connected: impl Fn(&str) -> usize,
    empty: &str,
) -> Option<ListEdit> {
    let mut edit = None;
    ui.horizontal(|ui| {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(400.0);
            ui.vertical(|ui| {
                if list.is_empty() {
                    ui.weak(empty);
                }
                for (i, pad) in list.iter().enumerate() {
                    // its rank among the entries of its id, against the devices of that id
                    let rank = list[..i].iter().filter(|p| p.guid.eq_ignore_ascii_case(&pad.guid)).count();
                    let text = format!("{}. {}", i + 1, pad.name);
                    let text = if rank < connected(&pad.guid) {
                        egui::RichText::new(text)
                    } else {
                        egui::RichText::new(format!("{text} (not connected)")).weak()
                    };
                    let is = *selected == Some(i);
                    ui.horizontal(|ui| {
                        let shown = |p: Option<usize>| p.map_or("Auto".to_string(), |p| format!("P{p}"));
                        let pinned = pad.pin().map(|p| p + 1);
                        let mut player = pinned;
                        egui::ComboBox::from_id_salt(("pin", i)).selected_text(shown(pinned)).width(56.0).show_ui(ui, |ui| {
                            for p in std::iter::once(None).chain((1..=wal_protocol::MAX_PLAYERS).map(Some)) {
                                ui.selectable_value(&mut player, p, shown(p));
                            }
                        });
                        if player != pinned {
                            edit = Some(ListEdit::Pin(i, player));
                        }
                        if ui.selectable_label(is, text).on_hover_text(&pad.guid).clicked() {
                            *selected = (!is).then_some(i);
                        }
                    });
                }
            });
        });
        ui.vertical(|ui| {
            let sel = selected.filter(|i| *i < list.len());
            let n = list.len();
            if ui.add_enabled(sel.is_some_and(|i| i > 0), egui::Button::new("▲ Up")).clicked() {
                edit = sel.map(|i| ListEdit::Move(i, i - 1));
            }
            if ui.add_enabled(sel.is_some_and(|i| i + 1 < n), egui::Button::new("▼ Down")).clicked() {
                edit = sel.map(|i| ListEdit::Move(i, i + 1));
            }
            if ui.add_enabled(sel.is_some(), egui::Button::new("✖ Remove")).clicked() {
                edit = sel.map(ListEdit::Remove);
            }
        });
    });
    edit
}
