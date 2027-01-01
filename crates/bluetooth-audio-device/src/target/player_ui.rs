//! The player as an app: tells the pages what to show and does what is tapped.
//!
//! Everything here runs on the UI task. The core lock is held only while the
//! state is copied out or a tap is carried out. If the Bluetooth owner holds
//! it, it is in the middle of a packet and will be done within milliseconds.

use core::ffi::{CStr, c_void};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, Ordering};

use band_player_core::lists::{PLAYLISTS, Playlists, SOURCES, Source, on_band};
use band_player_core::player::{Order, State};
use band_player_core::scene::Scene;
use band_player_core::screens::{
    self, Action, Device, Forget, Headphones, LIST_SONGS, Notice, PAGE_NUMBERS, Page, Playback,
    Playlist, SongText, View,
};
use band_upload::wire::{MOST_MARKS, Marks, Trouble};
use band10_firmware::{TouchReport, touch_report};
use canopus_abi::{CanopusContext, ContextV1, LOCALE_ZH_CN, LOCALE_ZH_TW, SVC_TIME, services_has};
use canopus_bluetooth_audio_core::{
    ConnectionState, Peer, ScanState, StreamState, avrcp::absolute_to_percent, device_key,
};

use super::files::{
    self, LISTS, LISTS_NEW, OLD_LISTS, SETTINGS, SETTINGS_NEW, read_all, read_back, replace,
    write_all,
};
use super::playback::Before;
use super::runtime::*;
use super::songs::{self, Leaving, Library, Path, Place, Record};
use super::{
    assets, audio_stream, bluetooth, pages, peer_store, playback, rate, sync_target_model,
    transport, upload, volume_store,
};

pub mod remote;

const VERSION: &str = env!("PLAYER_VERSION");
/// Four letters, quality, joint stereo, the list that plays, a zero, the play
/// order of each list, zeros up to 16; then the rules, and the current song's
/// place and key. A new setting goes into bits that are 0 now, or behind the end.
const SETTINGS_MAGIC: [u8; 4] = *b"BPS2";
const ORDERS: usize = 8;
const RULES: usize = 16;
const SONG: usize = RULES + band_player_core::player::SAVED;
const KEY: usize = SONG + songs::SAVED;
const SETTINGS_BYTES: usize = KEY + 8;

const MAX_DEVICES: usize = 6;
const SKIP_MS: i32 = 10_000;
/// One sixteenth of the range, as on a phone.
const VOLUME_STEP: u8 = 8;
/// How long the delete buttons wait for their second tap.
const CONFIRM_MS: u32 = 4_000;
/// How long the page shows the name of a play order that was just chosen.
const NEW_ORDER_MS: u32 = 2_000;
/// The next song can begin just when a finger comes down to put this one into a playlist. For so
/// long such a tap does not count.
const SONG_IS_NEW_MS: u32 = 700;
/// How long the headphones may take to hang up before everything is deleted.
const HANG_UP_MS: u32 = 5_000;
/// A song's file is closed within moments; after this it never will be.
const CLOSE_MS: u32 = 3_000;
/// How often the phone's wish to delete a song looks whether its file is closed, and the
/// time between two looks. After that the phone has to ask again.
const LET_GO_LOOKS: u32 = 60;
const LET_GO_MS: u32 = 5;
/// It deletes one song after the other for so long, and leaves the rest for the next time.
const DELETE_FOR_MS: u32 = 250;
/// If the phone has not asked for the rest by then, it will not. When an answer got lost,
/// it asks again after 4.5 to 9 seconds.
const PHONE_GONE_MS: u32 = 10_000;
const PHONE_LOOK_MS: u32 = 2_000;

static APP: pages::App = app(c"BandTune");
static APP_CHINESE: pages::App = app(c"随环听");

const fn app(label: &'static CStr) -> pages::App {
    pages::App {
        label,
        icon: assets::APP_ICON,
        pages: PAGE_NUMBERS,
        refresh_ms: 500,
        build,
        tap,
        visible,
    }
}

static CHINESE: AtomicBool = AtomicBool::new(false);
static CONTEXT: AtomicPtr<ContextV1> = AtomicPtr::new(core::ptr::null_mut());

/// A copy of a name or title, cut to `N` bytes at a character boundary.
#[derive(Clone, Copy)]
struct Text<const N: usize> {
    bytes: [u8; N],
    len: u8,
}

impl<const N: usize> Text<N> {
    const EMPTY: Self = Self {
        bytes: [0; N],
        len: 0,
    };

    fn new(text: &str) -> Self {
        let mut out = Self::EMPTY;
        let mut len = text.len().min(N);
        while !text.is_char_boundary(len) {
            len -= 1;
        }
        out.bytes[..len].copy_from_slice(&text.as_bytes()[..len]);
        out.len = len as u8;
        out
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }
}

/// What the pages need from the core, copied out in one go.
#[derive(Clone, Copy)]
struct Snapshot {
    bluetooth_on: bool,
    connection: ConnectionState,
    searching: bool,
    headset: Text<40>,
    /// The headphones that were connected last, if there were any. Some have no name.
    remembered: Option<Text<40>>,
    /// With the strength of the signal in dBm.
    devices: [(Text<40>, u32, i8); MAX_DEVICES],
    device_count: usize,
    volume: Option<u8>,
    state: State,
    starting: bool,
    song: Option<Place>,
    /// What makes it that song; 0 without a song.
    key: u64,
    songs: u16,
    position_ms: u32,
    length_ms: u32,
    /// The list that plays now, and the order of every list.
    source: Source,
    orders: [Order; SOURCES],
    sleep: Option<u16>,
    agreed: Option<(u8, bool)>,
    /// The highest quality that the headphones allow.
    allowed: Option<u8>,
    /// How much music the headphones hold in advance, and the least of it.
    reserve: (u32, Option<u32>),
    radio_pause_ms: Option<u32>,
    gaps: u32,
    late_ms: u32,
    restarts: u32,
    busy_ms: u32,
    touch: TouchReport,
    error: i32,
}

impl Snapshot {
    const EMPTY: Self = Self {
        bluetooth_on: true,
        connection: ConnectionState::Disconnected,
        searching: false,
        headset: Text::EMPTY,
        remembered: None,
        devices: [(Text::EMPTY, 0, 0); MAX_DEVICES],
        device_count: 0,
        volume: None,
        state: State::Stopped,
        starting: false,
        song: None,
        key: 0,
        songs: 0,
        position_ms: 0,
        length_ms: 0,
        source: Source::Local,
        orders: [Order::InOrder; SOURCES],
        sleep: None,
        agreed: None,
        allowed: None,
        reserve: (0, None),
        radio_pause_ms: None,
        gaps: 0,
        late_ms: 0,
        restarts: 0,
        busy_ms: 0,
        touch: TouchReport {
            guarded: false,
            held: 0,
            ended: 0,
            who: 0,
            longest_ms: 0,
        },
        error: 0,
    };
}

/// The texts of the current song, read again only when it changes.
struct Current {
    song: Option<Place>,
    title: Text<96>,
    artist: Text<96>,
    cover: Option<Path>,
    length_ms: u32,
    bytes: u32,
    /// When this song took the place of another one.
    since_ms: Option<u32>,
}

/// A list on one of the two pages that have one, and the part of it that is shown.
struct List {
    source: Source,
    /// How many songs the list has on the band.
    songs: u16,
    first: u16,
    count: usize,
    read: bool,
    texts: [(Text<48>, Text<48>); LIST_SONGS],
}

impl List {
    const EMPTY: Self = Self {
        source: Source::Local,
        songs: 0,
        first: 0,
        count: 0,
        read: false,
        texts: [(Text::EMPTY, Text::EMPTY); LIST_SONGS],
    };
}

/// How far the deletion of everything has come.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Forgetting {
    No,
    /// The button was tapped once, at that time.
    Asked(u32),
    /// The headphones are hanging up since then.
    HangingUp(u32),
    Deleting,
    Done,
}

/// The current song on its way out, as soon as its file is closed.
#[derive(Clone, Copy)]
struct Removal {
    place: Place,
    key: u64,
    /// The list it was played from.
    list: Source,
    playing: bool,
    since_ms: u32,
}

struct Ui {
    snapshot: Snapshot,
    current: Current,
    /// All songs, and the playlist that is open.
    all: List,
    list: List,
    record: Record,
    /// The songs as they were last read, and whether the player knows them.
    library: Library,
    told: bool,
    /// Songs were deleted since the player was last told.
    deleted: bool,
    /// From before the restart, until the player knows it.
    before: Option<Before>,
    playlists: Playlists,
    /// How many songs of each playlist are on the band.
    counts: [u16; PLAYLISTS],
    /// Free bytes in the band's storage.
    free: Option<u64>,
    /// When the play order was changed last.
    ordered_ms: Option<u32>,
    /// The song whose delete button was tapped once, and when.
    confirm: Option<(u64, u32)>,
    removal: Option<Removal>,
    /// The keys of the songs that the phone is having deleted.
    gone: [u64; MOST_MARKS],
    /// Songs on their way out because the phone wants that, and when it asked last.
    leaving: Leaving,
    asked_ms: u32,
    /// The list whose music had to stop for that. It goes on when all of them are gone,
    /// unless somebody taps something else.
    silenced: Option<Source>,
    /// How many songs had come from the phone at the last look at the packs.
    arrived: u32,
    saved: [u8; SETTINGS_BYTES],
    /// Another number whenever songs or playlists have changed, for the phone.
    edition: u8,
    /// The core could not start; shown instead of the headphones' state.
    refused: i32,
    /// The band was asked which headphones it is paired with.
    asked_band: bool,
    /// What it said when the phone wanted to know.
    paired: remote::Paired,
    forgetting: Forgetting,
}

static mut UI: Ui = Ui {
    snapshot: Snapshot::EMPTY,
    current: Current {
        song: None,
        title: Text::EMPTY,
        artist: Text::EMPTY,
        cover: None,
        length_ms: 0,
        bytes: 0,
        since_ms: None,
    },
    all: List::EMPTY,
    list: List::EMPTY,
    record: Record::EMPTY,
    library: Library::EMPTY,
    told: true,
    deleted: false,
    before: None,
    playlists: Playlists::new(),
    counts: [0; PLAYLISTS],
    free: None,
    ordered_ms: None,
    confirm: None,
    removal: None,
    gone: [0; MOST_MARKS],
    leaving: Leaving::EMPTY,
    asked_ms: 0,
    silenced: None,
    arrived: 0,
    saved: [0; SETTINGS_BYTES],
    edition: 0,
    refused: 0,
    asked_band: false,
    paired: remote::Paired::EMPTY,
    forgetting: Forgetting::No,
};

fn ui() -> &'static mut Ui {
    // SAFETY: only `build`, `tap`, `visible`, `delete_marked`, `phone_tick` and the functions
    // of `remote` use it, one after another on the UI task. None of them calls another one, and
    // while one of them waits, `pages::hold` keeps the timers from doing so.
    unsafe { &mut *core::ptr::addr_of_mut!(UI) }
}

/// From the moment when everything is to be deleted nothing may be written any more, until the
/// band restarts.
static FORGETS: AtomicBool = AtomicBool::new(false);

pub fn forgets() -> bool {
    FORGETS.load(Ordering::Acquire)
}

/// Whether the band speaks Chinese now.
fn is_chinese(ctx: *const ContextV1) -> bool {
    // SAFETY: the Supervisor's context, on its own task.
    let locale = unsafe { canopus_runtime::i18n::locale(ctx.cast()) };
    matches!(locale, LOCALE_ZH_CN | LOCALE_ZH_TW)
}

/// # Safety
/// `ctx` must be the context the Supervisor passed to activation.
pub unsafe fn publish(ctx: *const ContextV1) -> i32 {
    CONTEXT.store(ctx.cast_mut(), Ordering::Release);
    PHONE_TIMER.store(-1, Ordering::Release);
    WATCHED.store(false, Ordering::Release);
    unsafe { upload::start(ctx) };
    // Without them the app still works, but looks bare. The next start tries again.
    assets::prepare();
    let chinese = is_chinese(ctx);
    CHINESE.store(chinese, Ordering::Release);
    unsafe { pages::publish(ctx, if chinese { &APP_CHINESE } else { &APP }) }
}

/// How often the page tries to get the core, 3 ms apart. A look can wait for
/// the next one; what was tapped must not get lost, even if the Bluetooth owner
/// is just opening a song.
const LOOK: u32 = 4;
const TAP: u32 = 40;

/// Runs `f` on the core, letting the Bluetooth owner finish first.
fn with_core_within<R>(tries: u32, mut f: impl FnMut(&mut Core) -> R) -> Option<R> {
    for _ in 0..tries {
        if let Some(result) = playback::undisturbed(|| try_with_core(&mut f)) {
            return Some(result);
        }
        sleep(3);
    }
    None
}

fn sleep(ms: u32) {
    let ctx = CONTEXT.load(Ordering::Acquire);
    // SAFETY: the context stays valid while the module is loaded.
    unsafe {
        if let Some(time) = (*ctx.cast::<CanopusContext>()).time.as_ref() {
            (time.sleep_ms)(ctx, ms);
        }
    }
}

/// For taps and changes: says so if it did not work.
fn with_core_soon<R>(f: impl FnMut(&mut Core) -> R) -> Option<R> {
    let result = with_core_within(TAP, f);
    if result.is_none() {
        runtime().last_error.store(ERRNO_EBUSY, Ordering::Release);
    }
    result
}

fn act(rule: impl Fn(&mut band_player_core::player::Player, u32) -> band_player_core::player::Do) {
    with_core_soon(|core| playback::act(core, &rule));
}

/// The app came to the screen or left it.
fn visible(open: bool) {
    let _held = pages::hold();
    let ui = ui();
    if !open {
        if !super::resident() || ui.refused != 0 {
            return; // Nothing was loaded, so nothing may be saved.
        }
        with_core_soon(|core| {
            if playback::stranded(core) {
                playback::lost(core);
            }
        });
        save(ui);
        return;
    }
    CHINESE.store(
        is_chinese(CONTEXT.load(Ordering::Acquire)),
        Ordering::Release,
    );
    if (super::resident() && ui.refused == 0) || start(ui) {
        look_for_songs(ui, false);
    }
}

/// Starts the player after a restart of the band. False if that is not possible: then the next
/// opening tries again.
fn start(ui: &mut Ui) -> bool {
    ui.refused = if super::compatibility::taken() {
        // Another module plays over Bluetooth already; leave everything alone.
        ERR_HCI_POLICY
    } else {
        files::make_folder();
        super::activate()
    };
    if ui.refused != 0 {
        return false;
    }
    ui.before = Some(load(ui));
    true
}

fn now_ms() -> u32 {
    audio_stream::monotonic_ms().unwrap_or(1)
}

/// Reads all songs again and tells the player. `deleted`: because songs were deleted.
fn look_for_songs(ui: &mut Ui, deleted: bool) {
    ui.deleted |= deleted;
    ui.arrived = upload::arrived();
    if now_ms().wrapping_sub(ui.asked_ms) >= PHONE_GONE_MS {
        ui.leaving.clear();
    }
    ui.library.scan(&mut ui.record, &mut ui.leaving);
    ui.current.forget();
    ui.free = None;
    read_lists_again(ui);
    tell_player(ui);
}

/// The songs or the playlists are not the same any more.
fn read_lists_again(ui: &mut Ui) {
    (ui.all.read, ui.list.read) = (false, false);
    ui.edition = ui.edition.wrapping_add(1);
    for (list, count) in (0..).zip(&mut ui.counts) {
        let songs = songs_of(Source::Playlist(list), &ui.library, &ui.playlists);
        *count = songs.count() as u16;
    }
}

/// Hands the songs and the playlist that plays to the player. If the core stays busy the next look
/// does it, without a word: until then page and player would mean different songs by the same
/// number.
fn tell_player(ui: &mut Ui) {
    let (library, playlists, seed) = (&ui.library, &ui.playlists, now_ms());
    let deleted = ui.deleted;
    let before = ui.before.as_ref();
    let told = with_core_within(TAP, |core| match before {
        Some(before) => {
            let songs = songs_of(before.list, library, playlists);
            playback::begin(core, library, before, songs, seed);
            None
        }
        None => {
            let lost = playback::use_library(core, library, deleted, seed);
            let songs = songs_of(core.playback.queue.source(), library, playlists);
            playback::use_list(core, songs, seed);
            lost
        }
    });
    ui.told = told.is_some();
    ui.deleted &= !ui.told;
    if let Some(Some((list, State::Playing))) = told
        && !ui.leaving.is_empty()
    {
        ui.silenced = Some(list);
    }
    // As long as there are no songs, the one from before the restart may come back.
    if ui.told && ui.library.songs() != 0 {
        ui.before = None;
    }
}

/// The library's numbers of a list's songs, in the list's order.
fn songs_of<'a>(
    list: Source,
    library: &'a Library,
    playlists: &'a Playlists,
) -> impl Iterator<Item = u16> + Clone + 'a {
    let (all, listed) = match list {
        Source::Local => (0..library.songs(), &[][..]),
        Source::Playlist(list) => (0..0, playlists.keys(list)),
    };
    all.chain(on_band(listed, library.keys()))
}

impl Snapshot {
    /// The current song's number in the library.
    fn number(&self, library: &Library) -> Option<u16> {
        library.look_up(&self.song?, self.key)
    }
}

/// Headphones and their volume, which have to be saved.
type Unsaved = (Option<Peer>, Option<volume_store::Volume>);

fn unsaved(core: &mut Core) -> Unsaved {
    (core.controller.model.remembered, volume_store::unsaved())
}

/// Who remembers no headphones takes those that the band is paired with. Asks once, as soon as
/// Bluetooth is on: the answer does not change by itself. Without the core, as it takes a while.
fn ask_band(ui: &mut Ui) {
    if ui.asked_band || !super::resident() || ui.refused != 0 || !bluetooth::adapter_is_on() {
        return;
    }
    let nobody = |core: &mut Core| core.controller.model.remembered.is_none();
    let paired = match with_core_within(LOOK, nobody) {
        Some(true) => bluetooth::paired_headphones().map(|all| all[0]),
        Some(false) => Ok(None),
        None => return,
    };
    ui.asked_band = match paired {
        Ok(Some(peer)) => with_core_within(TAP, |core| {
            core.controller.model.remembered.get_or_insert(peer);
        })
        .is_some(),
        Ok(None) => true,
        Err(()) => false,
    };
}

/// Writes both without the core, which the music needs all the time.
fn save_headphones((headphones, volume): Unsaved) {
    if !peer_store::flush(headphones) || volume.is_some_and(|volume| !volume_store::write(volume)) {
        runtime().last_error.store(ERRNO_EIO, Ordering::Release);
    }
}

fn look(core: &mut Core) -> Snapshot {
    sync_target_model(core);
    let calling = playback::call_again(core);
    let mut out = Snapshot::EMPTY;
    let heard = playback::heard(core);
    (out.position_ms, out.state) = (heard.position_ms, heard.state);
    if let Some((place, key)) = heard.song {
        (out.song, out.key) = (Some(place), key);
    }
    out.agreed = playback::agreed(core);
    out.allowed = out.agreed.and(core.source.allowed_bitpool());
    let model = &core.controller.model;
    out.bluetooth_on = super::bluetooth::adapter_is_on();
    out.connection = if calling {
        ConnectionState::Connecting
    } else {
        model.connection
    };
    out.searching = matches!(model.scan, ScanState::Scanning | ScanState::Starting);
    if let Some(peer) = model.connected.or(model.selected) {
        out.headset = Text::new(peer.name.as_str());
    }
    out.remembered = model.remembered.map(|peer| Text::new(peer.name.as_str()));
    for device in model.devices.entries().iter().take(MAX_DEVICES) {
        out.devices[out.device_count] = (
            Text::new(device.name.as_str()),
            device_key(device.address) & 0xff_ffff,
            device.rssi.clamp(i8::MIN.into(), i8::MAX.into()) as i8,
        );
        out.device_count += 1;
    }
    out.volume = transport::headphone_volume().map(|volume| absolute_to_percent(volume) as u8);
    out.reserve = audio_stream::reserve();
    out.radio_pause_ms = transport::longest_air_pause_ms();
    out.gaps = audio_stream::gaps();
    out.late_ms = audio_stream::diagnostic_pacing_lag_ms();
    out.restarts = transport::RESTARTS.load(Ordering::Acquire);
    out.busy_ms = playback::longest_busy_ms();
    out.touch = touch_report();
    out.error = match model.last_error {
        _ if core.playback.error != 0 => core.playback.error,
        _ if calling => 0,
        // The headphones hung up or went out of reach: "Not connected" says it.
        ERR_REMOTE if model.connection == ConnectionState::Disconnected => 0,
        error => error,
    };
    // While the end of the song before can still be heard, nobody waits.
    out.starting = !heard.ends && (core.playback.starting() || starting(model.stream));
    out.songs = core.playback.library.songs();
    out.length_ms = core.playback.length_ms;
    out.source = core.playback.queue.source();
    out.orders = *core.playback.orders();
    let now = audio_stream::monotonic_ms().unwrap_or(0);
    out.sleep = core.playback.player.sleep_minutes(now);
    out
}

/// Everything between Play and the first sound.
const fn starting(stream: StreamState) -> bool {
    matches!(
        stream,
        StreamState::Starting
            | StreamState::Discovering
            | StreamState::ReadingCapabilities
            | StreamState::Configuring
            | StreamState::Opening
    )
}

impl Current {
    /// Its texts are read again. It may still be the same song.
    fn forget(&mut self) {
        self.song = None;
        self.since_ms = None;
    }

    fn follow(&mut self, song: Option<Place>, record: &mut Record) {
        if self.song == song {
            return;
        }
        self.since_ms = self.song.and(song).map(|_| now_ms());
        self.song = song;
        (self.title, self.artist) = (Text::EMPTY, Text::EMPTY);
        (self.cover, self.length_ms, self.bytes) = (None, 0, 0);
        let Some(place) = song else { return };
        if place.read(record)
            && let Some(song) = record.song()
        {
            self.title = Text::new(song.title);
            self.artist = Text::new(song.artist);
            self.cover = place.cover(&song);
            self.length_ms = song.length_ms;
            self.bytes = song.bytes;
        }
    }
}

impl List {
    /// Reads the part of the list that is on the page, once.
    fn fill(
        &mut self,
        songs: impl Iterator<Item = u16> + Clone,
        library: &Library,
        record: &mut Record,
    ) {
        if self.read {
            return;
        }
        self.read = true;
        let page = LIST_SONGS as u16;
        self.songs = songs.clone().count() as u16;
        // The last page may have lost its last song.
        self.first = self.first.min(self.songs.saturating_sub(1));
        self.first -= self.first % page;
        self.count = usize::from(self.songs - self.first).min(LIST_SONGS);
        let mut reader = songs::Reader::default();
        let shown = songs.skip(self.first.into());
        for (song, text) in shown.zip(&mut self.texts[..self.count]) {
            *text = (Text::EMPTY, Text::EMPTY);
            if library
                .place(song)
                .is_some_and(|place| reader.read(&place, record))
                && let Some(song) = record.song()
            {
                *text = (Text::new(song.title), Text::new(song.artist));
            }
        }
    }
}

/// What an error number means to the listener.
const fn trouble(error: i32) -> Trouble {
    match error {
        0 => Trouble::None,
        ERR_HCI_POLICY => Trouble::OtherPlayer,
        ERR_AUDIO_DECODE => Trouble::Song,
        ERR_CODEC_UNSUPPORTED => Trouble::Unfit,
        ERR_REMOTE | ERR_BOND_TIMEOUT => Trouble::NoAnswer,
        ERRNO_EBUSY => Trouble::Busy,
        code => Trouble::Code(code),
    }
}

fn notice(error: i32) -> Option<Notice> {
    Some(match trouble(error) {
        Trouble::OtherPlayer => Notice::OtherPlayer,
        Trouble::Song => Notice::CannotReadSong,
        Trouble::Unfit => Notice::NoCommonFormat,
        Trouble::NoAnswer => Notice::NoAnswer,
        Trouble::Busy => Notice::Busy,
        Trouble::Code(code) => Notice::Code(code),
        Trouble::None | Trouble::NoHeadphones | Trouble::Leaving => return None,
    })
}

fn build(number: u32, scene: &mut Scene) {
    let _held = pages::hold();
    let ui = ui();
    let page = Page::from_number(number).unwrap_or(Page::Library);
    go_on_forgetting(ui);
    if super::resident() && ui.refused == 0 && ui.arrived != upload::arrived() {
        look_for_songs(ui, false); // One came while the page was open.
    }
    if !ui.told {
        tell_player(ui);
    }
    if super::resident() {
        bluetooth::sign_up_again();
    }
    ask_band(ui);
    if super::resident()
        && let Some((snapshot, unsaved)) =
            with_core_within(LOOK, |core| (look(core), unsaved(core)))
    {
        ui.snapshot = snapshot;
        save_headphones(unsaved);
    }
    remove_when_closed(ui);
    let now = &ui.snapshot;
    ui.current.follow(now.song, &mut ui.record);
    let list = if page == Page::List {
        &mut ui.list
    } else {
        &mut ui.all
    };
    if matches!(page, Page::Library | Page::List) {
        let songs = songs_of(list.source, &ui.library, &ui.playlists);
        list.fill(songs, &ui.library, &mut ui.record);
    }
    let list = &*list;
    // It changes when songs come or go; `look_for_songs` forgets it then.
    if page == Page::Info && ui.free.is_none() {
        ui.free = songs::free_bytes();
    }
    let time = now_ms();
    if ui
        .confirm
        .is_some_and(|(song, since)| now.key != song || time.wrapping_sub(since) > CONFIRM_MS)
    {
        ui.confirm = None;
    }
    if let Forgetting::Asked(since) = ui.forgetting
        && time.wrapping_sub(since) > CONFIRM_MS
    {
        ui.forgetting = Forgetting::No;
    }
    let mut playlists = [Playlist::default(); PLAYLISTS];
    for (number, (count, out)) in (0..).zip(ui.counts.iter().zip(&mut playlists)) {
        out.count = *count;
        out.holds = now.key != 0 && ui.playlists.holds(number, now.key);
    }
    let in_list = || {
        let keys = ui.library.keys();
        let mut songs = songs_of(list.source, &ui.library, &ui.playlists);
        let at = songs.position(|song| keys[usize::from(song)] == now.key)?;
        u16::try_from(at).ok()
    };
    let current = match (page, list.source) {
        (Page::Library | Page::List, Source::Local) => now.number(&ui.library),
        (Page::List, Source::Playlist(_)) => in_list(),
        _ => None,
    };
    let order = |list: Source| now.orders[usize::from(list.number())];
    let headphones = match now.connection {
        _ if ui.refused != 0 => Headphones::Away(None),
        _ if !now.bluetooth_on => Headphones::BluetoothOff,
        ConnectionState::Disconnected if now.searching => Headphones::Searching,
        ConnectionState::Disconnected => {
            Headphones::Away(now.remembered.as_ref().map(Text::as_str))
        }
        ConnectionState::Failed => Headphones::Failed(now.headset.as_str()),
        ConnectionState::Ready | ConnectionState::Disconnecting => {
            Headphones::Connected(now.headset.as_str())
        }
        _ => Headphones::Connecting(now.headset.as_str()),
    };
    let mut devices = [Device {
        name: "",
        key: 0,
        signal: 0,
    }; MAX_DEVICES];
    for (to, (name, key, signal)) in devices.iter_mut().zip(&now.devices) {
        (to.name, to.key, to.signal) = (name.as_str(), *key, *signal);
    }
    let mut shown = [SongText {
        title: "",
        artist: "",
    }; LIST_SONGS];
    for (to, (title, artist)) in shown.iter_mut().zip(&list.texts) {
        (to.title, to.artist) = (title.as_str(), artist.as_str());
    }
    let view = View {
        chinese: CHINESE.load(Ordering::Acquire),
        assets: assets::FOLDER,
        song: ui.current.song.map(|_| SongText {
            title: ui.current.title.as_str(),
            artist: ui.current.artist.as_str(),
        }),
        cover: ui.current.cover.as_ref().map(Path::as_str),
        song_bytes: ui.current.bytes,
        deleting: ui.confirm.is_some(),
        playlists,
        playback: match now.state {
            State::Stopped => Playback::Stopped,
            State::Paused => Playback::Paused,
            State::Playing if now.starting => Playback::Starting,
            State::Playing => Playback::Playing,
        },
        position_ms: now.position_ms.min(ui.current.length_ms),
        length_ms: ui.current.length_ms,
        headphones,
        devices: &devices[..now.device_count],
        volume: now.volume,
        order: order(now.source),
        queue: now.source,
        order_is_new: ui
            .ordered_ms
            .is_some_and(|since| time.wrapping_sub(since) < NEW_ORDER_MS),
        sleep_minutes: now.sleep,
        song_count: now.songs,
        source: list.source,
        list_order: order(list.source),
        list_count: list.songs,
        first: list.first,
        list: &shown[..list.count],
        current,
        songs_bytes: ui.library.bytes(),
        free_bytes: ui.free,
        quality: rate::level(),
        joint: rate::joint(),
        agreed: now.agreed,
        allowed: now.allowed,
        reserve_ms: rate::reserve_ms(),
        reserve_now_ms: now.reserve.0,
        reserve_lowest_ms: now.reserve.1,
        radio_pause_ms: now.radio_pause_ms,
        gaps: now.gaps,
        late_ms: now.late_ms,
        restarts: now.restarts,
        busy_ms: now.busy_ms,
        touch_guarded: now.touch.guarded,
        touches_held: now.touch.held,
        touch_waits_ended: now.touch.ended,
        touch_who: now.touch.who,
        touch_wait_ms: now.touch.longest_ms,
        notice: notice(if ui.refused != 0 {
            ui.refused
        } else {
            now.error
        }),
        forget: match ui.forgetting {
            Forgetting::No => Forget::Offered,
            Forgetting::Asked(_) => Forget::Asked,
            Forgetting::HangingUp(_) | Forgetting::Deleting => Forget::Working,
            Forgetting::Done => Forget::Done,
        },
        version: VERSION,
    };
    screens::draw(scene, page, &view);
}

/// Play needs headphones to go to. True if there are any, or were.
fn somebody_listens(now: &Snapshot) -> bool {
    now.remembered.is_some()
        || !matches!(
            now.connection,
            ConnectionState::Disconnected | ConnectionState::Failed
        )
}

/// Opens a playlist where the current song is in it, or at its beginning.
fn show(ui: &mut Ui, list: Source) {
    let current = ui.snapshot.number(&ui.library);
    let at = songs_of(list, &ui.library, &ui.playlists)
        .position(|song| Some(song) == current)
        .unwrap_or(0) as u16;
    ui.list.source = list;
    ui.list.first = at;
    ui.list.read = false;
}

/// The first tap asks, the second one does it. The song may still be open, so
/// the music stops first and [`remove_when_closed`] does the rest.
fn delete(ui: &mut Ui) {
    let (Some(place), key) = (ui.snapshot.song, ui.snapshot.key) else {
        return;
    };
    // Never delete another song than the one the first tap was about.
    if ui.confirm.take().is_none_or(|(asked, _)| asked != key) {
        ui.confirm = Some((key, now_ms()));
        return;
    }
    let removal = with_core_soon(|core| {
        if playback::heard(core).song != Some((place, key)) {
            return None; // The next song has begun this very moment.
        }
        let player = &core.playback.player;
        let removal = Removal {
            place,
            key,
            list: core.playback.queue.source(),
            playing: player.state() == State::Playing,
            since_ms: now_ms(),
        };
        playback::act(core, |player, _| player.stop());
        Some(removal)
    });
    ui.removal = removal.flatten();
}

fn remove_when_closed(ui: &mut Ui) {
    let Some(removal) = ui.removal else {
        return;
    };
    if playback::files_are_open() {
        if now_ms().wrapping_sub(removal.since_ms) > CLOSE_MS {
            ui.removal = None; // Something else plays by now; the song stays.
        }
        pages::refresh();
        return;
    }
    ui.removal = None;
    if !removal.place.delete(removal.key, &mut ui.record) {
        runtime().last_error.store(ERRNO_EIO, Ordering::Release);
        return;
    }
    look_for_songs(ui, true);
    ui.gone[0] = removal.key;
    take_out_of_playlists(ui, 1);
    if removal.playing {
        play_on(removal.list);
    }
    if let Some(snapshot) = with_core_within(LOOK, look) {
        ui.snapshot = snapshot;
    }
}

/// The first `count` songs in `gone` were deleted. If another copy of one is left, the
/// playlists keep it.
fn take_out_of_playlists(ui: &mut Ui, count: usize) {
    let mut changed = false;
    for key in &ui.gone[..count] {
        if !ui.library.keys().contains(key) {
            for list in 0..PLAYLISTS as u8 {
                changed |= ui.playlists.remove(list, *key);
            }
        }
    }
    if changed {
        save_lists(ui);
        read_lists_again(ui);
    }
}

/// The song that played was deleted: the one after it takes over. If that was the
/// playlist's last song, the music ends with it.
fn play_on(list: Source) {
    with_core_soon(|core| {
        // Somebody may have been faster and play something else by now.
        let playback = &core.playback;
        if playback.queue.source() == list && playback.player.state() == State::Stopped {
            playback::act(core, |player, at| player.toggle(at));
        }
    });
}

/// Deletes songs that were chosen on the phone, and answers how many of them are still
/// there; then the phone asks again soon. The player forgets all of them at once, so none of
/// them can start any more. Their files go as soon as they are closed, for a moment at a
/// time: the page and the music need their turns, too. On the UI task, also while the
/// screen is off and before the player was ever opened.
pub fn delete_marked(marks: Marks) -> Result<u32, i32> {
    let _held = pages::hold();
    let ui = ui();
    ui.asked_ms = now_ms();
    ui.leaving.choose(marks.iter());
    if ui.forgetting != Forgetting::No {
        return Err(ERRNO_EBUSY);
    }
    let ready = if super::resident() && ui.refused == 0 {
        remove_when_closed(ui);
        look_for_songs(ui, true);
        ui.removal.is_none() && ui.told && (ui.leaving.left() == 0 || files_are_closed())
    } else {
        // Nobody has opened the player since the band started.
        ui.library.scan(&mut ui.record, &mut ui.leaving);
        load_lists(&mut ui.playlists);
        true
    };
    if !ready {
        watch_phone(true);
        return Ok(ui.leaving.left().max(1) as u32);
    }
    let (begun, mut gone, mut failed) = (now_ms(), 0, false);
    while ui.leaving.left() != 0 && gone < ui.gone.len() {
        if gone != 0 && now_ms().wrapping_sub(begun) >= DELETE_FOR_MS {
            break;
        }
        let Some(key) = ui.leaving.delete_one(&mut ui.record) else {
            failed = true;
            break;
        };
        ui.gone[gone] = key;
        gone += 1;
    }
    if gone != 0 {
        take_out_of_playlists(ui, gone);
        ui.free = None;
        pages::refresh();
    }
    let left = ui.leaving.left() as u32;
    let over = left == 0 || failed;
    if over {
        end_leaving(ui);
    }
    watch_phone(!over);
    if failed { Err(ERRNO_EIO) } else { Ok(left) }
}

/// Waits until no file is open any more that belongs to a song on its way out. False: that
/// takes too long. The phone asks again by itself, so that is not worth a notice.
fn files_are_closed() -> bool {
    for _ in 0..LET_GO_LOOKS {
        if with_core_within(LOOK, |core| !playback::holds_unknown(core)) == Some(true) {
            return true;
        }
        sleep(LET_GO_MS);
    }
    false
}

/// Nothing is left to delete, or nobody asks for the rest any more. What is still there comes
/// back into the list, and the music that had to stop goes on.
fn end_leaving(ui: &mut Ui) {
    let some_stay = ui.leaving.left() != 0;
    ui.leaving.clear();
    let silenced = ui.silenced.take();
    if !super::resident() || ui.refused != 0 {
        return;
    }
    if some_stay {
        look_for_songs(ui, false);
    }
    if let Some(list) = silenced {
        play_on(list);
    }
    pages::refresh();
}

static PHONE_TIMER: AtomicI32 = AtomicI32::new(-1);
static WATCHED: AtomicBool = AtomicBool::new(false);

/// Looks every now and then whether the phone still asks for the rest.
fn watch_phone(on: bool) {
    if WATCHED.load(Ordering::Acquire) == on {
        return;
    }
    let ctx = CONTEXT.load(Ordering::Acquire).cast_const();
    // SAFETY: the context and its tables stay valid while the module is loaded.
    unsafe {
        let context = ctx.cast::<CanopusContext>().as_ref();
        let Some(time) = context.and_then(|context| context.time.as_ref()) else {
            return;
        };
        let mut timer = PHONE_TIMER.load(Ordering::Acquire);
        if timer < 0 {
            timer = (time.timer_create)(ctx, PHONE_LOOK_MS, 1, phone_tick, core::ptr::null_mut());
            if timer < 0 {
                return;
            }
            if services_has(ctx, SVC_TIME, 2) {
                (time.timer_set_background)(ctx, timer, 1);
            }
            PHONE_TIMER.store(timer, Ordering::Release);
        }
        let done = if on {
            (time.timer_start)(ctx, timer)
        } else {
            (time.timer_stop)(ctx, timer)
        };
        WATCHED.store(on && done >= 0, Ordering::Release);
    }
}

unsafe extern "C" fn phone_tick(_: *const ContextV1, _: i32, _: *mut c_void) {
    if pages::is_held() {
        return;
    }
    let _held = pages::hold();
    let ui = ui();
    if ui.leaving.is_empty() || now_ms().wrapping_sub(ui.asked_ms) >= PHONE_GONE_MS {
        end_leaving(ui);
        watch_phone(false);
    }
}

/// Deletes everything that the player has ever stored, a bit with every look at the page: first
/// the headphones have to hang up, and thousands of files take a while.
fn go_on_forgetting(ui: &mut Ui) {
    let since = match ui.forgetting {
        Forgetting::HangingUp(since) => since,
        Forgetting::Deleting => return delete_files(ui),
        _ => return,
    };
    pages::refresh();
    let late = now_ms().wrapping_sub(since) > HANG_UP_MS;
    let quiet = with_core_within(LOOK, |core| {
        core.controller.model.connected.is_none() || late
    });
    if quiet != Some(true) || playback::files_are_open() && !late {
        return;
    }
    // The band forgets the headphones that it was paired with for this player.
    let last = with_core_soon(|core| core.controller.model.remembered.take()).flatten();
    let others = volume_store::known().into_iter().flatten();
    for address in last.map(|peer| peer.address.0).into_iter().chain(others) {
        bluetooth::forget(address);
    }
    ui.forgetting = Forgetting::Deleting;
}

fn delete_files(ui: &mut Ui) {
    pages::refresh();
    let begun = now_ms();
    while now_ms().wrapping_sub(begun) < DELETE_FOR_MS {
        let more = match files::delete_one(files::FOLDER) {
            Ok(false) => assets::delete_one(),
            more => more,
        };
        match more {
            Ok(true) => {}
            Ok(false) => {
                files::delete(OLD_LISTS);
                ui.playlists = Playlists::new();
                look_for_songs(ui, true);
                ui.forgetting = Forgetting::Done;
                return;
            }
            Err(error) => {
                // Some files stay. Nothing is written until the next start, which shows them.
                runtime().last_error.store(error, Ordering::Release);
                ui.forgetting = Forgetting::No;
                look_for_songs(ui, true);
                return;
            }
        }
    }
}

/// The first tap asks, the second one does it.
fn forget(ui: &mut Ui) {
    if !matches!(ui.forgetting, Forgetting::Asked(_)) {
        ui.forgetting = Forgetting::Asked(now_ms());
        return;
    }
    // The phone must not send anything meanwhile, and nothing may be saved.
    FORGETS.store(true, Ordering::Release);
    upload::close();
    with_core_soon(|core| {
        playback::act(core, |player, _| player.stop());
        let _ = core.controller.stop_scan();
        let _ = core.controller.disconnect();
    });
    ui.forgetting = Forgetting::HangingUp(now_ms());
}

fn tap(page: u32, code: u32) -> Option<u32> {
    let _held = pages::hold();
    let action = Action::from_code(code)?;
    let ui = ui();
    if !matches!(ui.forgetting, Forgetting::No | Forgetting::Asked(_)) {
        return None; // A tap on a page that has just lost its buttons.
    }
    if matches!(
        action,
        Action::Toggle | Action::Next | Action::Previous | Action::Play(_) | Action::Stop
    ) {
        ui.silenced = None; // Whoever taps decides.
    }
    match action {
        Action::Open(page) => return Some(page.number()),
        Action::Show(list) => {
            show(ui, Source::Playlist(list));
            return Some(Page::List.number());
        }
        _ => {}
    }
    let list = if page == Page::List.number() {
        &mut ui.list
    } else {
        &mut ui.all
    };
    let source = list.source;
    if !super::resident() || ui.refused != 0 {
        return None;
    }
    if matches!(action, Action::Play(_)) && !list.read {
        return None; // The phone has changed the list, and the page does not show that yet.
    }
    if !ui.told {
        tell_player(ui);
        if !ui.told {
            runtime().last_error.store(ERRNO_EBUSY, Ordering::Release);
            return None;
        }
    }
    let listens = somebody_listens(&ui.snapshot);
    let length = ui.current.length_ms;
    // Whoever taps has seen the last error.
    with_core_within(TAP, |core| core.playback.error = 0);
    runtime().last_error.store(0, Ordering::Release);
    let mut go = None;
    match action {
        Action::Open(_) | Action::Show(_) => {}
        Action::Toggle | Action::Next | Action::Previous | Action::Play(_) if !listens => {
            go = Some(Page::Headphones);
        }
        Action::Toggle => act(|player, at| player.toggle(at)),
        Action::Next => act(|player, _| player.next()),
        Action::Previous => act(|player, at| player.previous(at)),
        Action::Play(at) => {
            let songs = songs_of(source, &ui.library, &ui.playlists);
            let seed = now_ms();
            with_core_soon(|core| playback::play_from(core, source, songs.clone(), at, seed));
            go = Some(Page::Player);
        }
        Action::Back10 => act(|player, at| player.skip(-SKIP_MS, at, length)),
        Action::Forward10 => act(|player, at| player.skip(SKIP_MS, at, length)),
        Action::Stop => act(|player, _| player.stop()),
        Action::Order => {
            with_core_soon(|core| {
                let list = core.playback.queue.source();
                core.playback.next_order(list);
            });
            ui.ordered_ms = Some(now_ms());
            save(ui);
        }
        Action::ListOrder => {
            with_core_soon(|core| core.playback.next_order(source));
            save(ui);
        }
        Action::Add(list) | Action::Remove(list) => {
            let (song, since) = (ui.snapshot.key, ui.current.since_ms);
            if since.is_some_and(|since| now_ms().wrapping_sub(since) < SONG_IS_NEW_MS) {
                return None;
            }
            let changed = if matches!(action, Action::Add(_)) {
                ui.playlists.add(list, song)
            } else {
                ui.playlists.remove(list, song)
            };
            if changed {
                save_lists(ui);
                read_lists_again(ui);
                tell_player(ui);
            }
        }
        Action::Delete => delete(ui),
        Action::Forget => forget(ui),
        Action::Sleep => {
            let now = audio_stream::monotonic_ms().unwrap_or(0);
            with_core_soon(|core| core.playback.player.next_sleep(now));
        }
        Action::Turn(first) => {
            let list = if page == Page::List.number() {
                &mut ui.list
            } else {
                &mut ui.all
            };
            (list.first, list.read) = (first, false);
            pages::show_from_mark();
        }
        Action::Quieter | Action::Louder => {
            if let Some(volume) = transport::headphone_volume() {
                let _ = transport::request_volume(if action == Action::Louder {
                    volume.saturating_add(VOLUME_STEP)
                } else {
                    volume.saturating_sub(VOLUME_STEP)
                });
            }
        }
        Action::Quality => {
            // The next packet has it already.
            rate::next_level();
            save(ui);
        }
        Action::Joint => {
            set_joint(!rate::joint());
            save(ui);
        }
        Action::Reserve => {
            // The stream moves towards the new amount by itself.
            rate::next_reserve();
            audio_stream::forget_reserve();
            save(ui);
        }
        Action::Search => drop(with_core_soon(|core| core.controller.start_scan().is_ok())),
        Action::StopSearch => drop(with_core_soon(|core| core.controller.stop_scan().is_ok())),
        Action::Reconnect => drop(with_core_soon(|core| core.controller.reconnect().is_ok())),
        Action::PairAgain => drop(with_core_soon(|core| core.controller.pair_again().is_ok())),
        Action::Disconnect => drop(with_core_soon(hang_up)),
        Action::Device(key) => drop(with_core_soon(|core| {
            // The list may have changed since it was drawn.
            let devices = core.controller.model.devices.entries();
            let index = devices
                .iter()
                .position(|device| device_key(device.address) & 0xff_ffff == key);
            index.is_some_and(|index| core.controller.select(index).is_ok())
        })),
    }
    pages::refresh();
    go.map(Page::number)
}

/// Both sides agree on it when they connect, so a connection that is there keeps what it has.
fn set_joint(on: bool) {
    rate::set_joint(on);
    with_core_soon(|core| {
        if matches!(
            core.controller.model.connection,
            ConnectionState::Disconnected | ConnectionState::Failed
        ) {
            core.source.sbc_policy = rate::policy();
        }
    });
}

fn hang_up(core: &mut Core) -> bool {
    if core.playback.starting() {
        playback::lost(core);
    }
    core.controller.disconnect().is_ok()
}

/// False if the band could not write the file.
fn save_lists(ui: &Ui) -> bool {
    if forgets() {
        return true;
    }
    let saved = replace(LISTS, LISTS_NEW, |fd| {
        ui.playlists.save(|bytes| write_all(fd, bytes))
    });
    if !saved {
        runtime().last_error.store(ERRNO_EIO, Ordering::Release);
    }
    saved
}

/// Orders, quality, list, song and place survive a restart of the band.
fn save(ui: &mut Ui) {
    if forgets() {
        return;
    }
    let before = ui.before.as_ref();
    let mut bytes = [0u8; SETTINGS_BYTES];
    bytes[..4].copy_from_slice(&SETTINGS_MAGIC);
    (bytes[4], bytes[5]) = (rate::level(), rate::save());
    if with_core_within(TAP, |core| {
        let position = playback::position_ms(core);
        let list = before.map_or(core.playback.queue.source(), |before| before.list);
        bytes[6] = list.number();
        for (to, order) in bytes[ORDERS..].iter_mut().zip(core.playback.orders()) {
            *to = *order as u8;
        }
        bytes[RULES..SONG].copy_from_slice(&core.playback.player.save(position));
        if let Some((place, key)) =
            playback::current_song(core).or(before.and_then(|before| before.song))
        {
            bytes[SONG..KEY].copy_from_slice(&place.save());
            bytes[KEY..].copy_from_slice(&key.to_le_bytes());
        }
    })
    .is_none()
        || bytes == ui.saved
    {
        return;
    }
    if replace(SETTINGS, SETTINGS_NEW, |fd| write_all(fd, &bytes)) {
        ui.saved = bytes;
    }
}

fn load_lists(playlists: &mut Playlists) {
    let mut load = |path, new| {
        read_back(path, new, |fd| {
            playlists.load(|bytes| read_all(fd, bytes) == bytes.len() as i32)
        })
    };
    // Whoever comes from a version before 1.0 has them in the old place.
    if !load(LISTS, LISTS_NEW) {
        load(OLD_LISTS, OLD_LISTS);
    }
}

/// Reads playlists and settings after a restart of the band.
fn load(ui: &mut Ui) -> Before {
    load_lists(&mut ui.playlists);
    let mut before = Before {
        list: Source::Local,
        song: None,
        orders: [Order::InOrder; SOURCES],
    };
    let mut bytes = [0u8; SETTINGS_BYTES];
    read_back(SETTINGS, SETTINGS_NEW, |fd| {
        bytes = [0; SETTINGS_BYTES];
        read_all(fd, &mut bytes) == SETTINGS_BYTES as i32 && bytes[..4] == SETTINGS_MAGIC
    });
    // A shorter file is one of an older version. What that did not know yet stays 0.
    if bytes[..4] != SETTINGS_MAGIC {
        return before;
    }
    ui.saved = bytes;
    rate::restore(bytes[4], bytes[5]);
    with_core_soon(|core| {
        core.playback.player.restore(&bytes[RULES..SONG]);
        // It was made before the settings were read.
        core.source.sbc_policy = rate::policy();
    });
    before.list = Source::from_number(bytes[6]).unwrap_or_default();
    for (order, number) in before.orders.iter_mut().zip(&bytes[ORDERS..]) {
        *order = Order::from_number(*number).unwrap_or_default();
    }
    let (mut song, mut key) = ([0; songs::SAVED], [0; 8]);
    song.copy_from_slice(&bytes[SONG..KEY]);
    key.copy_from_slice(&bytes[KEY..]);
    before.song = Place::load(&song).map(|place| (place, u64::from_le_bytes(key)));
    before
}
