//! The pages of an app that has its own icon in the band's app list.
//!
//! The app describes a page as a [`Scene`]. This file opens the pages, goes
//! from one to another, redraws the one that is on the screen and passes taps
//! on. The pages themselves come from the Supervisor (`ctx->ui`): they are real
//! pages of the firmware, with its animations and its swipe back. On this band
//! the Supervisor can only draw rows, so it draws nothing but the title, and
//! [`gfx`] draws everything below it into the page's root object.
//!
//! Everything here belongs to the UI task.

use core::cell::Cell;
use core::ffi::{CStr, c_void};
use core::mem::{offset_of, size_of};
use core::ptr::{null, null_mut};
use core::sync::atomic::{
    AtomicBool,
    AtomicI32,
    AtomicPtr,
    AtomicU32,
    Ordering::Relaxed, // One task, so there is nothing to order.
};

use band_player_core::scene::Scene;
use canopus_abi::*;

use super::gfx::{self, Canvas};
use crate::band::in_ram;
use crate::band::screen::{self as firmware, Object};

/// What the app supplies. Every call comes on the UI task and must return quickly.
pub struct App {
    /// The name under the icon, 1 to 23 bytes.
    pub label: &'static CStr,
    /// The absolute path of the icon, an image file. The band scales it to 100 x 100.
    pub icon: &'static CStr,
    /// How many pages there are, 8 at most. Page 0 is the root.
    pub pages: u32,
    /// The visible page is built again this often.
    pub refresh_ms: u32,
    /// Describes a page. The scene is empty before the call.
    pub build: fn(page: u32, scene: &mut Scene),
    /// A tap on an item with this action. Answers the page to go to, if any
    /// (0 = back to the root). The page is built again right after a tap.
    pub tap: fn(page: u32, action: u32) -> Option<u32>,
    /// The app came to the screen or left it: opened or closed, screen on or
    /// off, covered by another app. Not called between the app's own pages.
    pub visible: fn(open: bool),
}

const MAX_PAGES: usize = UI_ENTRY_PAGES_MAX as usize;
const NO_PAGE: u32 = u32::MAX;
/// How often the visible page is looked after. [`refresh`] takes effect this soon.
const TICK_MS: u32 = 20;
/// A page that was asked for is there within one tick. After this it never comes.
const PATIENCE_MS: u32 = 1000;
/// If a page left the screen and no other one of ours has come after this time,
/// something else is on the screen.
const AWAY_MS: u32 = 100;

static APP: AtomicPtr<App> = AtomicPtr::new(null_mut());
static CONTEXT: AtomicPtr<ContextV1> = AtomicPtr::new(null_mut());
/// The app's number in the band, given by the Supervisor. 0 until then.
static APP_ID: AtomicU32 = AtomicU32::new(0);
static TIMER: AtomicI32 = AtomicI32::new(-1);
/// The page that is on the screen.
static SHOWN: AtomicU32 = AtomicU32::new(NO_PAGE);
/// The page that was asked for and is not there yet, and where that was.
static WANTED: AtomicU32 = AtomicU32::new(NO_PAGE);
static WANTED_FROM: AtomicU32 = AtomicU32::new(NO_PAGE);
/// When a page was asked for, or when one left the screen.
static MOVED_AT: AtomicU32 = AtomicU32::new(0);
/// What the app was told last.
static VISIBLE: AtomicBool = AtomicBool::new(false);
static DIRTY: AtomicBool = AtomicBool::new(false);
/// The next drawing scrolls to the scene's mark.
static TURNED: AtomicBool = AtomicBool::new(false);
static DRAWN_AT: AtomicU32 = AtomicU32::new(0);
/// Which page [`SCENE`] describes.
static DRAWN: AtomicU32 = AtomicU32::new(NO_PAGE);
/// The app is in the middle of something, see [`hold`].
static HELD: AtomicBool = AtomicBool::new(false);

/// One page while it is open, on the screen or below another one.
struct Page {
    canvas: Canvas,
    /// The firmware's title widget. It lives exactly as long as the canvas does.
    title: Cell<*mut Object>,
    title_hash: Cell<u32>,
}

// SAFETY: only the UI task uses pages, and it runs one callback at a time.
unsafe impl Sync for Page {}

static PAGES: [Page; MAX_PAGES] = [const {
    Page {
        canvas: Canvas::new(),
        title: Cell::new(null_mut()),
        title_hash: Cell::new(0),
    }
}; MAX_PAGES];

/// Filled by the app and drawn at once; one is enough for all pages.
static mut SCENE: Scene = Scene::new();

fn app() -> Option<&'static App> {
    // SAFETY: `publish` stores only a reference to a static.
    unsafe { APP.load(Relaxed).as_ref() }
}

/// The two services this file needs. Older Supervisors may supply only a prefix
/// of the context.
fn services(ctx: *const ContextV1) -> Option<(&'static CanopusUiObj, &'static CanopusTimeObj)> {
    let required = offset_of!(CanopusContext, ui) + size_of::<*const CanopusUiObj>();
    // SAFETY: a context begins with its size and stays while the module is loaded.
    unsafe {
        let ctx = ctx.cast::<CanopusContext>().as_ref()?;
        if (ctx.struct_size as usize) < required {
            return None;
        }
        Some((ctx.ui.as_ref()?, ctx.time.as_ref()?))
    }
}

fn now() -> u32 {
    let ctx = CONTEXT.load(Relaxed);
    services(ctx).map_or(0, |(_, time)| unsafe { (time.monotonic_ms)(ctx) })
}

/// Publishes the app. Its icon appears when the user next opens the band's app
/// list and there "More". Repeating it with the same app changes nothing.
///
/// # Safety
/// `ctx` must be the context the Supervisor passed to activation.
#[inline(never)] // The PC tests replace this function.
pub unsafe fn publish(ctx: *const ContextV1, app: &'static App) -> i32 {
    let Some((ui, _)) = services(ctx) else {
        return UI_ERR_UNSUPPORTED;
    };
    if !(1..=UI_ENTRY_PAGES_MAX).contains(&app.pages) {
        return UI_ERR_ARGUMENT;
    }
    APP.store(core::ptr::from_ref(app).cast_mut(), Relaxed);
    CONTEXT.store(ctx.cast_mut(), Relaxed);
    // The Supervisor copies both records and their texts.
    let entry = UiEntryV1 {
        struct_size: size_of::<UiEntryV1>() as u32,
        label: app.label.as_ptr(),
        on_open: Some(on_open),
        on_event: None,
        on_back: None,
        on_close: Some(on_close),
        user_data: null_mut(),
        page_count: app.pages,
        on_resume: Some(on_resume),
        on_pause: Some(on_pause),
    };
    let result = unsafe { (ui.set_entry)(ctx, &entry) };
    if result != UI_OK {
        return result;
    }
    let entry = AppEntryV1 {
        struct_size: size_of::<AppEntryV1>() as u32,
        label: app.label.as_ptr(),
        icon: app.icon.as_ptr(),
        pages: null(),
        page_count: 0,
    };
    match unsafe { canopus_runtime::launcher::register_app(ctx.cast(), &entry) } {
        Ok(id) => {
            APP_ID.store(id.into(), Relaxed);
            UI_OK
        }
        Err(error) => {
            // Without an app of its own the entry would open the Supervisor's pages.
            unsafe { (ui.set_entry)(ctx, null()) };
            error
        }
    }
}

/// Redraws the visible page soon; callable from the UI task only.
#[inline(never)] // The PC tests replace this function.
pub fn refresh() {
    DIRTY.store(true, Relaxed);
}

/// The same, and scrolls the page to the scene's mark.
#[inline(never)] // The PC tests replace this function.
pub fn show_from_mark() {
    TURNED.store(true, Relaxed);
    refresh();
}

/// As long as this lives, no timer calls the app. Whoever waits with the Supervisor's
/// `sleep_ms` needs it: that runs the timers that are due meanwhile, and the page would be
/// built in the middle of a change.
pub fn hold() -> Held {
    Held(HELD.swap(true, Relaxed))
}

pub struct Held(bool);

impl Drop for Held {
    fn drop(&mut self) {
        HELD.store(self.0, Relaxed);
    }
}

/// For the app's own timers.
pub fn is_held() -> bool {
    HELD.load(Relaxed)
}

/// Goes to another page of the app, as if a tap had asked for it.
pub fn go_to(page: u32) {
    let ctx = CONTEXT.load(Relaxed);
    let shown = SHOWN.load(Relaxed);
    if page == shown || shown == NO_PAGE || app().is_none_or(|app| page >= app.pages) {
        return;
    }
    // The Supervisor does it on its next tick, after the current callback.
    if let Some((ui, _)) = services(ctx)
        && unsafe { (ui.route)(ctx, page) } == UI_OK
    {
        WANTED.store(page, Relaxed);
        WANTED_FROM.store(shown, Relaxed);
        MOVED_AT.store(now(), Relaxed);
    }
}

/// The root object of a page and, once it is there, its title. The Supervisor
/// gives out no widgets, so this reads them from its record of the page.
///
/// `ui` is a `canopus_ui_context_v1`. Its word 1 is the cookie of the drawing
/// side, a record with the root in word 0.
unsafe fn page_objects(ui: *mut c_void) -> Option<(*mut Object, *mut Object)> {
    unsafe {
        if !in_ram(ui) {
            return None;
        }
        let record = ui.cast::<*mut *mut Object>().add(1).read();
        if !in_ram(record.cast()) {
            return None;
        }
        let root = record.read();
        firmware::is_widget(root).then(|| (root, firmware::title_of(record, root)))
    }
}

/// The Supervisor wants a complete tree for each new page: just the title.
unsafe fn commit_title(ui: *mut c_void, page: u32, title: &str) -> i32 {
    let Some((api, _)) = services(CONTEXT.load(Relaxed)) else {
        return UI_ERR_STATE;
    };
    let props = UiNavigationPagePropsV1 {
        struct_size: size_of::<UiNavigationPagePropsV1>() as u32,
        title: title.as_ptr().cast(),
        title_len: title.len() as u32,
    };
    unsafe {
        let mut tree = null_mut();
        let mut result = (api.tree_begin)(ui, &mut tree);
        if result != UI_OK {
            return result;
        }
        result = (api.navigation_page)(tree, page + 1, (&raw const props).cast());
        if result == UI_OK {
            result = (api.end)(tree);
        }
        if result == UI_OK {
            return (api.tree_commit)(tree);
        }
        (api.tree_abort)(tree);
        result
    }
}

/// Lets the app describe a page. The scene is valid until the next call.
fn build(page: u32) -> Option<&'static Scene> {
    let app = app()?;
    DIRTY.store(false, Relaxed);
    DRAWN_AT.store(now(), Relaxed);
    DRAWN.store(page, Relaxed);
    // SAFETY: nobody else holds the scene. The callers draw it at once, and
    // nothing that `build` may call comes back here.
    let scene = unsafe { &mut *(&raw mut SCENE) };
    scene.clear();
    (app.build)(page, scene);
    Some(scene)
}

/// Brings an open page up to date. Never creates one.
unsafe fn redraw(number: u32) {
    let Some(page) = PAGES.get(number as usize) else {
        return;
    };
    if !page.canvas.is_alive() {
        return;
    }
    let Some(scene) = build(number) else {
        return;
    };
    unsafe {
        let hash = gfx::hash_text(scene.title());
        if hash != page.title_hash.replace(hash) && !page.title.get().is_null() {
            // An empty title has no text of its own in the scene.
            let text = if scene.title().is_empty() {
                c"".as_ptr().cast()
            } else {
                scene.title().as_ptr()
            };
            firmware::set_title(page.title.get(), text);
        }
        page.canvas.draw(scene);
        if TURNED.swap(false, Relaxed) {
            page.canvas.show_from(scene.mark());
        }
    }
}

/// Fills a page that the firmware has just made.
unsafe fn create(ui: *mut c_void, number: u32, page: &'static Page) -> i32 {
    let Some(scene) = build(number) else {
        return UI_ERR_STATE;
    };
    unsafe {
        let result = commit_title(ui, number, scene.title());
        if result != UI_OK {
            return result;
        }
        let Some((root, title)) = page_objects(ui) else {
            return UI_ERR_BACKEND;
        };
        if !page.canvas.open(root, number, on_tap) {
            return UI_ERR_BACKEND;
        }
        page.title.set(title);
        page.title_hash.set(gfx::hash_text(scene.title()));
        page.canvas.draw(scene);
    }
    UI_OK
}

/// The Supervisor of the newer bands forgets its drawing of a page that leaves the screen, and
/// closes the page if it gets no new one. The widgets stay, but the title may be another one.
unsafe fn retitle(ui: *mut c_void, number: u32, page: &Page) {
    let Some(scene) = build(number) else {
        return;
    };
    unsafe {
        if commit_title(ui, number, scene.title()) == UI_OK
            && let Some((_, title)) = page_objects(ui)
        {
            page.title.set(title);
            page.title_hash.set(gfx::hash_text(scene.title()));
        }
    }
}

fn tell(visible: bool) {
    if VISIBLE.swap(visible, Relaxed) != visible
        && let Some(app) = app()
    {
        (app.visible)(visible);
    }
}

fn run_timer(run: bool) {
    let ctx = CONTEXT.load(Relaxed);
    let Some((_, time)) = services(ctx) else {
        return;
    };
    unsafe {
        if TIMER.load(Relaxed) < 0 && run {
            TIMER.store(
                (time.timer_create)(ctx, TICK_MS, 1, on_tick, null_mut()),
                Relaxed,
            );
        }
        let timer = TIMER.load(Relaxed);
        if timer >= 0 {
            let _ = if run {
                (time.timer_start)(ctx, timer)
            } else {
                (time.timer_stop)(ctx, timer)
            };
        }
    }
}

/// A page has come to the screen: a new one, or one that was below another one
/// or on a dark screen.
unsafe fn enter(ui: *mut c_void, number: u32) -> i32 {
    let Some(page) = PAGES.get(number as usize) else {
        return UI_ERR_ARGUMENT;
    };
    let Some((root, _)) = (unsafe { page_objects(ui) }) else {
        return UI_ERR_BACKEND;
    };
    let wanted = WANTED.swap(NO_PAGE, Relaxed);
    SHOWN.store(number, Relaxed);
    TURNED.store(false, Relaxed);
    tell(true);
    unsafe {
        if page.canvas.is_on(root) {
            if firmware::TITLE_EVERY_TIME {
                retitle(ui, number, page);
            }
            redraw(number);
        } else {
            let result = create(ui, number, page);
            if result != UI_OK {
                SHOWN.store(NO_PAGE, Relaxed);
                return result;
            }
        }
    }
    run_timer(true);
    // The way back to a page that was not open ends below it: go up from there.
    // If this is the page the way began on, the firmware has refused.
    if wanted != NO_PAGE && wanted > number && number != WANTED_FROM.load(Relaxed) {
        go_to(wanted);
    }
    UI_OK
}

fn on_tap(page: u32, action: u32) {
    // Taps on a page that is about to leave, or has left, do not count.
    if page != SHOWN.load(Relaxed) || WANTED.load(Relaxed) != NO_PAGE {
        return;
    }
    if let Some(app) = app() {
        let next = (app.tap)(page, action);
        refresh();
        if let Some(next) = next {
            go_to(next);
        }
    }
}

unsafe extern "C" fn on_open(_: *const ContextV1, ui: *mut c_void, _: *mut c_void) -> i32 {
    unsafe { enter(ui, 0) }
}

/// Also for page 0 when it comes back.
unsafe extern "C" fn on_resume(
    _: *const ContextV1,
    ui: *mut c_void,
    page: u32,
    _: *mut c_void,
) -> i32 {
    unsafe { enter(ui, page) }
}

unsafe extern "C" fn on_pause(_: *const ContextV1, page: u32, _: *mut c_void) {
    if SHOWN.load(Relaxed) != page {
        return;
    }
    SHOWN.store(NO_PAGE, Relaxed);
    MOVED_AT.store(now(), Relaxed);
    if let Some(page) = PAGES.get(page as usize) {
        // Only the page on the screen has pictures: they take a lot of memory.
        // SAFETY: on the UI task, and no widget's callback.
        unsafe { page.canvas.thaw() };
    }
    // With the screen off there are no ticks. Otherwise one of them will see
    // whether another page of the app has come.
    if !firmware::is_lit() {
        tell(false);
    }
}

unsafe extern "C" fn on_close(_: *const ContextV1, _: *mut c_void) {
    SHOWN.store(NO_PAGE, Relaxed);
    WANTED.store(NO_PAGE, Relaxed);
    run_timer(false);
    tell(false);
}

unsafe extern "C" fn on_tick(_: *const ContextV1, _: i32, _: *mut c_void) {
    if is_held() {
        return;
    }
    let now = now();
    let waited = now.wrapping_sub(MOVED_AT.load(Relaxed));
    if WANTED.load(Relaxed) != NO_PAGE {
        if waited < PATIENCE_MS {
            return;
        }
        WANTED.store(NO_PAGE, Relaxed);
    }
    let page = SHOWN.load(Relaxed);
    if page == NO_PAGE {
        if waited >= AWAY_MS {
            run_timer(false);
            tell(false);
        }
        return;
    }
    let since = now.wrapping_sub(DRAWN_AT.load(Relaxed));
    if DIRTY.load(Relaxed) || app().is_some_and(|app| since >= app.refresh_ms) {
        unsafe { redraw(page) };
    } else if DRAWN.load(Relaxed) == page
        && let Some(page) = PAGES.get(page as usize)
    {
        // SAFETY: on the UI task; the scene is the one that was drawn on this page.
        unsafe { page.canvas.keep_next(&*(&raw const SCENE)) };
    }
}
