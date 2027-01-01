//! The plugin itself: a thin layer between AstroBox and `phone::app`, which knows what to do.
//!
//! AstroBox calls the plugin when something happens. Each time the app says what is to be done
//! now, and that is started here. What takes a while runs on beside everything else and comes
//! back to [`go_on`] when it is over.

use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Instant;

use phone::app::{App, Device, Do, PLAYER};
use phone::page::{self, Kind, Style, View, click};
use phone::song::{self, Song, Unusable};

use astrobox::psys_host_v4::canopusconnect::{self, Payload};
use astrobox::psys_host_v4::{device, dialog, os, timer, ui};
use exports::astrobox::psys_plugin_v4::{canopusconnect as from_band, event, lifecycle};

wit_bindgen::generate!({ path: "wit", world: "plugin", generate_all });

/// AstroBox puts copies of the picked files here, in the plugin's own folder.
const SONGS: &str = "songs";
/// The page is drawn at most this often while a song is on its way.
const DRAW_MS: u64 = 250;

struct Shared {
    app: App,
    /// Where AstroBox shows the page. None: it has not been opened yet.
    root: Option<String>,
    drawn: Option<View>,
    drawn_at: u64,
    timer: Option<u64>,
    /// The window for choosing a file is open.
    picking: bool,
}

static SHARED: LazyLock<Mutex<Shared>> = LazyLock::new(|| {
    Mutex::new(Shared {
        app: App::new(),
        root: None,
        drawn: None,
        drawn_at: 0,
        timer: None,
        picking: false,
    })
});

/// Never hold this over an `await`: the plugin has one thread, and it would wait for itself.
fn shared() -> MutexGuard<'static, Shared> {
    SHARED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn now() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_millis() as u64
}

/// Runs beside everything else until it is done.
fn beside(work: impl Future<Output = ()> + 'static) {
    drop(wit_bindgen::spawn_local(work));
}

/// Does everything that is to be done now, and shows the page if it has changed.
fn go_on() {
    loop {
        let action = shared().app.next(now());
        match action {
            None => break,
            Some(Do::Send {
                address,
                bytes,
                token,
            }) => beside(async move {
                let bytes = Payload::Binary(bytes);
                let result = canopusconnect::send(address, PLAYER.into(), bytes).await;
                shared().app.sent(token, result, now());
                go_on();
            }),
            Some(Do::Listen { address }) => beside(async move {
                let result = canopusconnect::listen(address, PLAYER.into()).await;
                shared().app.listening(result, now());
                go_on();
            }),
            Some(Do::Prepare { id, file, name }) => {
                // Shows first that the song is next; reading it can take a moment.
                draw(true);
                let song = prepare(&file, &name);
                shared().app.prepared(id, song);
            }
            Some(Do::Remove { file }) => drop(std::fs::remove_file(file)),
        }
    }
    let mut shared = shared();
    match (shared.app.busy(), shared.timer) {
        (true, None) => shared.timer = Some(timer::set_interval(1000, "go on")),
        (false, Some(id)) => {
            timer::clear_timer(id);
            shared.timer = None;
        }
        _ => {}
    }
    drop(shared);
    draw(false);
}

fn prepare(file: &str, name: &str) -> Result<Song, Unusable> {
    let bytes = std::fs::read(file).map_err(|_| Unusable::Unreadable)?;
    song::prepare(name, &bytes, phone::picture::read)
}

/// Shows the page if it has changed, but not too often. `now_please`: however soon it is.
fn draw(now_please: bool) {
    let mut shared = shared();
    let Some(root) = shared.root.clone() else {
        return;
    };
    // While something is going on, the timer brings the next chance.
    if !now_please && shared.app.busy() && now() < shared.drawn_at + DRAW_MS {
        return;
    }
    let view = page::page(&shared.app);
    if shared.drawn.as_ref() == Some(&view) {
        return;
    }
    let element = element(&view);
    (shared.drawn, shared.drawn_at) = (Some(view), now());
    drop(shared);
    ui::render(&root, element);
}

fn element(view: &View) -> ui::Element {
    let kind = match view.kind {
        Kind::Div => ui::ElementType::Div,
        Kind::P => ui::ElementType::P,
        Kind::Span => ui::ElementType::Span,
        Kind::Button => ui::ElementType::Button,
        Kind::Card => ui::ElementType::Card,
        Kind::Badge => ui::ElementType::Badge,
        Kind::Progress => ui::ElementType::Progress,
        Kind::Separator => ui::ElementType::Separator,
        Kind::Checkbox => ui::ElementType::Checkbox,
    };
    let mut element = ui::Element::new(kind, view.text.as_deref());
    for (name, value) in &view.props {
        element = element.prop(name, value);
    }
    for style in &view.styles {
        element = match style {
            Style::Row => element.flex().flex_direction(ui::FlexDirection::Row),
            Style::Column => element.flex().flex_direction(ui::FlexDirection::Column),
            Style::Gap(gap) => element.gap(*gap),
            Style::PaddingY(padding) => element.padding_top(*padding).padding_bottom(*padding),
            Style::AlignCenter => element.align_center(),
            Style::Color(color) => element.text_color(color),
            Style::Size(size) => element.size(*size),
            // Without the least width of 0 a long title would push the rest out of the row.
            Style::Grow => element.flex_grow(1.0).min_width(0),
            Style::Firm => element.flex_shrink(0.0),
            Style::MaxWidth(width) => element.max_width(*width),
        };
    }
    if let Some(click) = &view.click {
        element = element.on(ui::Event::Click, click);
    }
    if let Some(change) = &view.change {
        element = element.on(ui::Event::Change, change);
    }
    if view.disabled {
        element = element.disabled();
    }
    for child in &view.children {
        element = element.child(self::element(child));
    }
    element
}

async fn find_devices() {
    let devices = device::get_connected_device_list().await;
    let devices = devices
        .into_iter()
        .map(|device| Device {
            name: device.name,
            address: device.addr,
        })
        .collect();
    shared().app.set_devices(devices, now());
}

/// Lets the person choose files: one, or one after the other until they cancel.
async fn pick(several: bool) {
    if std::mem::replace(&mut shared().picking, true) {
        return;
    }
    loop {
        let id = shared().app.new_id();
        let file = format!("{SONGS}/{id}.mp3");
        let config = dialog::PickConfig {
            read: false,
            copy_to: Some(file.clone()),
        };
        let filter = dialog::FilterConfig {
            multiple: false,
            extensions: vec!["mp3".into()],
            default_directory: String::new(),
            default_file_name: String::new(),
        };
        match dialog::pick_file(config, filter).await {
            Ok(picked) if !picked.name.is_empty() => {
                let bytes = std::fs::metadata(&file).map_or(0, |file| file.len());
                let mut shared = shared();
                shared.app.add(id, file, picked.name, bytes);
            }
            _ => break,
        }
        go_on();
        draw(true);
        if !several {
            break;
        }
    }
    shared().picking = false;
}

struct Plugin;

impl lifecycle::Guest for Plugin {
    async fn on_load() {
        // Files that were left behind when AstroBox was closed in the middle of something.
        let _ = std::fs::remove_dir_all(SONGS);
        let language = os::astrobox_language().await;
        shared().app.chinese = language.to_lowercase().starts_with("zh");
        // The band is left alone until somebody opens the page.
    }
}

impl event::Guest for Plugin {
    async fn on_event(kind: event::EventType, _payload: String) -> String {
        match kind {
            event::EventType::DeviceAction if shared().root.is_some() => {
                find_devices().await;
                go_on();
            }
            event::EventType::Timer => go_on(),
            _ => {}
        }
        String::new()
    }

    async fn on_ui_event(id: String, event: event::UiEvent, payload: String) -> String {
        let changed = event == event::UiEvent::Change;
        if !changed && event != event::UiEvent::Click {
            return String::new();
        }
        match id.as_str() {
            click::TICK_ALL => shared().app.tick_all(true),
            click::TICK_NONE => shared().app.tick_all(false),
            click::DELETE => shared().app.ask_whether_sure(true),
            click::KEEP => shared().app.ask_whether_sure(false),
            click::DELETE_NOW => shared().app.delete(now()),
            click::ADD => pick(false).await,
            click::ADD_SEVERAL => pick(true).await,
            click::LOOK => {
                find_devices().await;
            }
            click::STOP => shared().app.stop(),
            click::CLEAR => shared().app.clear(),
            other => {
                if let Some(mark) = click::mark(other) {
                    let on = if changed {
                        page::checked(&payload)
                    } else {
                        None
                    };
                    shared().app.tick(mark, on);
                } else if let Some(id) = other
                    .strip_prefix(click::REMOVE)
                    .and_then(|id| id.parse().ok())
                {
                    shared().app.remove(id);
                } else if let Some(address) = other.strip_prefix(click::DEVICE) {
                    shared().app.choose(address, now());
                }
            }
        }
        go_on();
        draw(true);
        String::new()
    }

    async fn on_ui_render(id: String) {
        {
            let mut shared = shared();
            (shared.root, shared.drawn) = (Some(id), None);
        }
        find_devices().await;
        go_on();
        draw(true);
    }

    async fn on_card_render(_id: String) {}
}

impl from_band::Guest for Plugin {
    async fn on_message(address: String, module: String, payload: Payload) {
        if let Payload::Binary(bytes) = payload
            && module == PLAYER
        {
            shared().app.heard(&address, &bytes, now());
            go_on();
        }
    }
}

export!(Plugin);
