//! The plugin's page as plain data. The plugin turns it into AstroBox's elements; the tests
//! and the preview read it as it is.

use crate::app::{App, Deleting, Item, OnBand, Player, Progress, State, worth_another_try};
use crate::sender::{Missing, Problem};
use crate::song::Unusable;
use band_upload::wire::Status;

/// The names are AstroBox's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Div,
    P,
    Span,
    Button,
    Card,
    Badge,
    Progress,
    Separator,
    Checkbox,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Style {
    Row,
    Column,
    Gap(u32),
    PaddingY(u32),
    AlignCenter,
    Color(&'static str),
    Size(u32),
    /// Takes the free space of a row, and lets its text end in an ellipsis.
    Grow,
    /// Keeps its size when a row gets narrow.
    Firm,
    MaxWidth(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub kind: Kind,
    pub text: Option<String>,
    pub props: Vec<(&'static str, String)>,
    pub styles: Vec<Style>,
    /// What a click is called.
    pub click: Option<String>,
    /// What it is called when a checkbox changes.
    pub change: Option<String>,
    /// It is shown, but does nothing now.
    pub disabled: bool,
    pub children: Vec<View>,
}

/// Colors come from AstroBox's theme, so the page follows light and dark mode.
const TEXT: &str = "var(--gray-12)";
const QUIET: &str = "var(--gray-11)";
const BAD: &str = "var(--red-11)";
const NOTE: &str = "var(--amber-11)";

pub mod click {
    pub const ADD: &str = "add";
    pub const ADD_SEVERAL: &str = "several";
    pub const LOOK: &str = "look";
    pub const STOP: &str = "stop";
    pub const CLEAR: &str = "clear";
    /// Followed by the number of the song.
    pub const REMOVE: &str = "remove:";
    /// Followed by the address.
    pub const DEVICE: &str = "device:";
    /// Followed by the mark of the song in eight digits, see [`mark`]. Also the name of
    /// a change.
    pub const TICK: &str = "tick:";
    pub const TICK_ALL: &str = "all";
    pub const TICK_NONE: &str = "none";
    /// Asks whether the person is sure.
    pub const DELETE: &str = "delete";
    pub const DELETE_NOW: &str = "delete now";
    pub const KEEP: &str = "keep";

    pub fn mark(click: &str) -> Option<u32> {
        u32::from_str_radix(click.strip_prefix(TICK)?, 16).ok()
    }
}

/// Whether a checkbox is ticked now: AstroBox says `{"checked":true}`. None if it does not
/// tell.
pub fn checked(payload: &str) -> Option<bool> {
    let payload: String = payload.split_whitespace().collect();
    let says = |value: &str| {
        let name = |name: &str| payload.contains(&format!("\"{name}\":{value}"));
        payload == value || name("checked") || name("value")
    };
    match (says("true"), says("false")) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

impl View {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            text: None,
            props: Vec::new(),
            styles: Vec::new(),
            click: None,
            change: None,
            disabled: false,
            children: Vec::new(),
        }
    }

    fn text(text: impl Into<String>, size: u32, color: &'static str) -> Self {
        let mut view = Self::new(Kind::P)
            .style(Style::Size(size))
            .style(Style::Color(color));
        view.text = Some(text.into());
        view
    }

    /// One line that ends in an ellipsis when it does not fit.
    fn line(text: impl Into<String>, size: u32, color: &'static str) -> Self {
        Self::text(text, size, color).prop("class", "rt-truncate")
    }

    fn heading(text: impl Into<String>) -> Self {
        Self::line(text, 16, TEXT).prop("class", "rt-truncate rt-r-weight-bold")
    }

    fn row() -> Self {
        Self::new(Kind::Div)
            .style(Style::Row)
            .style(Style::AlignCenter)
            .style(Style::Gap(12))
    }

    fn column(gap: u32) -> Self {
        Self::new(Kind::Div)
            .style(Style::Column)
            .style(Style::Gap(gap))
    }

    fn card() -> Self {
        let card = Self::new(Kind::Card).prop("size", "2");
        card.style(Style::Column).style(Style::Gap(12))
    }

    fn button(text: &str, click: impl Into<String>, look: &str, color: &str) -> Self {
        let mut label = Self::new(Kind::Span);
        label.text = Some(text.into());
        let mut button = Self::new(Kind::Button)
            .prop("variant", look)
            .prop("color", color)
            .prop("size", "2")
            .style(Style::Firm)
            .child(label);
        button.click = Some(click.into());
        button
    }

    fn badge(text: impl Into<String>, color: &str) -> Self {
        let mut badge = Self::new(Kind::Badge)
            .prop("color", color)
            .prop("variant", "soft")
            .prop("radius", "full")
            .style(Style::Firm);
        badge.text = Some(text.into());
        badge
    }

    fn prop(mut self, name: &'static str, value: impl Into<String>) -> Self {
        let value = value.into();
        match self.props.iter_mut().find(|(known, _)| *known == name) {
            Some((_, old)) => *old = value,
            None => self.props.push((name, value)),
        }
        self
    }

    fn style(mut self, style: Style) -> Self {
        self.styles.push(style);
        self
    }

    fn child(mut self, child: View) -> Self {
        self.children.push(child);
        self
    }

    fn maybe(self, child: Option<View>) -> Self {
        match child {
            Some(child) => self.child(child),
            None => self,
        }
    }

    /// All texts on the page, for the tests.
    pub fn texts(&self) -> Vec<&str> {
        let own = self.text.as_deref().into_iter();
        own.chain(self.children.iter().flat_map(|child| child.texts()))
            .collect()
    }

    /// What can be clicked, with its text.
    pub fn buttons(&self) -> Vec<(&str, String)> {
        let own = self
            .click
            .as_deref()
            .map(|click| (click, self.texts().join(" ")));
        own.into_iter()
            .chain(self.children.iter().flat_map(|child| child.buttons()))
            .collect()
    }
}

/// Texts in the language that AstroBox uses.
#[derive(Clone, Copy)]
struct Words {
    chinese: bool,
}

impl Words {
    fn say(self, english: &str, chinese: &str) -> String {
        if self.chinese { chinese } else { english }.to_owned()
    }
}

pub fn page(app: &App) -> View {
    let words = Words {
        chinese: app.chinese,
    };
    View::column(16)
        .style(Style::MaxWidth(720))
        .child(band(app, words))
        .maybe(app.device().is_some().then(|| queue(app, words)))
        .maybe((!app.songs().is_empty()).then(|| list(app, words)))
}

/// The band and its player.
fn band(app: &App, words: Words) -> View {
    let look = words.say("Look again", "重新查找");
    let look = View::row().child(View::button(&look, click::LOOK, "soft", "gray"));
    let Some(device) = app.device() else {
        return View::card()
            .child(View::heading(
                words.say("No band connected", "没有已连接的手环"),
            ))
            .child(View::text(
                words.say(
                    "Connect your band in AstroBox first, and allow this plugin to see it. This \
                     page then finds it by itself.",
                    "请先在 AstroBox 中连接手环，并允许此插件查看设备。连接后这里会自动识别。",
                ),
                14,
                QUIET,
            ))
            .child(look);
    };
    // A running song knows best whether anything gets through.
    let running = app
        .progress()
        .map(|(_, progress)| progress.missing.is_none());
    let badge = match (running, app.player()) {
        (Some(true), _) | (None, Player::Here { .. }) => {
            View::badge(words.say("Ready", "已就绪"), "green")
        }
        (None, Player::Looking) => View::badge(words.say("Looking…", "正在查找…"), "gray"),
        _ => View::badge(words.say("Not ready", "未就绪"), "amber"),
    };
    let head = View::heading(&device.name).style(Style::Grow);
    let mut card = View::card().child(View::row().child(head).child(badge));
    card = match app.player() {
        Player::Looking => card,
        Player::Here { version } => {
            let (count, free) = (app.count(), app.free() / 1_000_000);
            let songs = match (words.chinese, count) {
                (true, _) => format!("{count} 首歌"),
                (false, 1) => "1 song".into(),
                (false, _) => format!("{count} songs"),
            };
            let text = if words.chinese {
                format!("随环听 {version} · {songs} · 还可存放 {free} MB")
            } else {
                format!("BandTune {version} · {songs} · room for {free} MB more")
            };
            card.child(View::text(text, 14, QUIET))
        }
        Player::Different { version } => {
            let text = if words.chinese {
                format!("手环上的随环听（{version}）与此插件版本不匹配，请更新两者。")
            } else {
                format!(
                    "BandTune on the band ({version}) and this plugin do not fit together. \
                     Please update both."
                )
            };
            card.child(View::text(text, 14, NOTE))
        }
        Player::Missing(missing) => card.child(View::text(what_to_do(*missing, words), 14, NOTE)),
    };
    if !matches!(app.player(), Player::Here { .. } | Player::Looking) {
        card = card.child(look);
    }
    // More than one band is rare; then a click on the other one changes over.
    let others = app
        .devices()
        .iter()
        .filter(|other| other.address != device.address);
    others.fold(card, |card, other| {
        let click = format!("{}{}", click::DEVICE, other.address);
        card.child(View::row().child(View::button(&other.name, click, "outline", "gray")))
    })
}

fn what_to_do(missing: Missing, words: Words) -> String {
    match missing {
        Missing::Player => words.say(
            "BandTune is not on the band yet. Install it in AstroBox first, then switch it on in \
             Canopus Manager on the band.",
            "手环上还没有随环听。请先在 AstroBox 中安装，再到手环的“Canopus 管理器”中启用。",
        ),
        Missing::Receiver => words.say(
            "BandTune is installed, but it is not running. On the band, open Canopus Manager, \
             Modules, bandtune. Tap Enable, then Activate Now.",
            "随环听已安装，但没有运行。请在手环上打开“Canopus 管理器” → “模块” → bandtune，\
             点按“启用”，再点按“立即激活”。",
        ),
        Missing::Connection => words.say(
            "No answer. Is the band nearby and connected? After every restart of the band, Canopus \
             has to be started again: go to the Canopus watch face and tap Install Canopus.",
            "没有响应。请确认手环在附近并已连接。手环每次重启后，都需要切换到 Canopus 表盘，\
             点按“安装 Canopus”重新启动。",
        ),
        Missing::Permission => words.say(
            "AstroBox may not talk to BandTune yet. Press \"Look again\" and allow it.",
            "尚未允许 AstroBox 与随环听通信。请点按“重新查找”并选择允许。",
        ),
    }
}

/// The songs that are to be sent.
fn queue(app: &App, words: Words) -> View {
    let going =
        |item: &&Item| matches!(item.state, State::Waiting | State::Reading | State::Sending);
    let running = app.items().iter().filter(going).count();
    let mut card = View::card()
        .child(View::heading(words.say("Send songs", "发送歌曲")))
        .child(
            View::row()
                .child(View::button(
                    &words.say("Add a song", "添加歌曲"),
                    click::ADD,
                    "solid",
                    "blue",
                ))
                .child(View::button(
                    &words.say("Add several", "连续添加"),
                    click::ADD_SEVERAL,
                    "soft",
                    "blue",
                )),
        );
    if app.items().is_empty() {
        return card.child(View::text(
            words.say(
                "MP3 files with 44.1 kHz and two channels. AstroBox lets you choose one file at a \
                 time; with \"Add several\" the window comes back until you press Cancel.",
                "支持 44.1 kHz 双声道 MP3。AstroBox 每次只能选择一个文件；使用“连续添加”时，\
                 选择窗口会反复出现，直到您点“取消”。",
            ),
            14,
            QUIET,
        ));
    }
    let progress = app.progress();
    for item in app.items() {
        let progress = progress
            .filter(|(id, _)| *id == item.id)
            .map(|(_, progress)| progress);
        card = card.child(View::new(Kind::Separator).prop("size", "4"));
        card = card.child(song(item, progress, words));
    }
    let over = app.items().len() - running;
    let stop = words.say("Stop", "停止");
    let clear = words.say("Clear the finished ones", "清除已完成");
    if running == 0 && over == 0 {
        return card;
    }
    card.child(View::new(Kind::Separator).prop("size", "4"))
        .child(
            View::row()
                .maybe((running != 0).then(|| View::button(&stop, click::STOP, "soft", "red")))
                .maybe((over != 0).then(|| View::button(&clear, click::CLEAR, "soft", "gray"))),
        )
}

fn song(item: &Item, progress: Option<Progress>, words: Words) -> View {
    let (badge, color) = match &item.state {
        State::Waiting => (words.say("Waiting", "等待中"), "gray"),
        State::Reading => (words.say("Next", "准备中"), "gray"),
        State::Sending => (words.say("Sending", "发送中"), "blue"),
        State::Done => (words.say("On the band", "已存入手环"), "green"),
        State::AlreadyThere => (words.say("Already there", "已存在"), "green"),
        State::Unusable(_) => (words.say("Cannot be used", "无法使用"), "amber"),
        State::Failed(Problem::Stopped) => (words.say("Stopped", "已停止"), "gray"),
        State::Failed(_) => (words.say("Not sent", "发送失败"), "red"),
    };
    let size = megabytes(item.bytes);
    let below = if item.artist.is_empty() {
        size
    } else {
        format!("{} · {size}", item.artist)
    };
    let names = View::column(2)
        .style(Style::Grow)
        .child(View::line(&item.title, 15, TEXT))
        .child(View::line(below, 13, QUIET));
    let remove = matches!(item.state, State::Waiting | State::Reading).then(|| {
        let click = format!("{}{}", click::REMOVE, item.id);
        View::button(&words.say("Remove", "移除"), click, "ghost", "gray")
    });
    let row = View::row()
        .child(names)
        .child(View::badge(badge, color))
        .maybe(remove);
    let mut view = View::column(8).style(Style::PaddingY(2)).child(row);
    if let Some(progress) = progress {
        let percent = u64::from(progress.have) * 100 / u64::from(progress.all.max(1));
        view = view
            .child(
                View::new(Kind::Progress)
                    .prop("value", percent.to_string())
                    .prop("max", "100")
                    .prop("size", "2")
                    .prop("color", "blue"),
            )
            .child(View::text(how_far(progress, percent, words), 13, QUIET))
            .maybe(remark(progress, words).map(|text| View::text(text, 13, NOTE)));
    }
    let reason = match &item.state {
        State::Unusable(why) => Some(unusable(*why, words)),
        State::Failed(problem) if *problem != Problem::Stopped => Some(failed(problem, words)),
        _ => None,
    };
    view.maybe(reason.map(|text| View::text(text, 13, BAD)))
}

fn how_far(progress: Progress, percent: u64, words: Words) -> String {
    let Some(speed) = progress.speed.filter(|speed| *speed >= 100.0) else {
        return format!("{percent} %");
    };
    let seconds = f64::from(progress.all - progress.have) / speed;
    let minutes = (seconds / 60.0).ceil() as u64;
    let left = match (words.chinese, minutes) {
        (true, 0 | 1) => "剩余不到 1 分钟".into(),
        (true, _) => format!("剩余约 {minutes} 分钟"),
        (false, 0 | 1) => "less than a minute left".into(),
        (false, _) => format!("about {minutes} minutes left"),
    };
    format!("{percent} % · {:.0} KB/s · {left}", speed / 1000.0)
}

/// Why it is slow or stands still.
fn remark(progress: Progress, words: Words) -> Option<String> {
    Some(match progress.missing {
        Some(Missing::Connection) => words.say(
            "The connection is gone. The song goes on where it stopped as soon as the band is back.",
            "连接已断开。手环重新连接后，将从中断处继续发送。",
        ),
        Some(Missing::Player | Missing::Receiver) => words.say(
            "BandTune is not running any more. Start Canopus on the band again, then the song goes on.",
            "随环听已停止运行。请在手环的 Canopus 表盘上重新启动，之后会继续发送。",
        ),
        Some(Missing::Permission) => words.say(
            "AstroBox was not allowed to send this. Please allow it.",
            "尚未允许 AstroBox 发送，请选择允许。",
        ),
        None if progress.slow => words.say(
            "The band is in use: music plays, or its screen is on. The song goes more slowly, so that nothing stutters.",
            "手环正在使用中：正在播放音乐或屏幕已亮起。为避免卡顿，发送速度已降低。",
        ),
        None => return None,
    })
}

fn unusable(why: Unusable, words: Words) -> String {
    match why {
        Unusable::Unreadable => words.say("The file could not be read.", "无法读取此文件。"),
        Unusable::Empty => words.say("The file is empty.", "文件为空。"),
        Unusable::NotMp3 => words.say("This is not an MP3 file.", "这不是 MP3 文件。"),
        Unusable::OtherKind(kind) => {
            let khz = f64::from(kind.hertz) / 1000.0;
            if words.chinese {
                format!(
                    "此 MP3 为 {khz} kHz、{} 声道；随环听需要 44.1 kHz 双声道。",
                    kind.channels
                )
            } else {
                let channels = if kind.channels == 1 {
                    "one channel"
                } else {
                    "two channels"
                };
                format!(
                    "This MP3 has {khz} kHz and {channels}. BandTune needs 44.1 kHz and two \
                     channels."
                )
            }
        }
        Unusable::Mixed => words.say(
            "This file changes its format in the middle. BandTune cannot play that.",
            "此文件中途改变了格式，随环听无法播放。",
        ),
        Unusable::TooShort => words.say(
            "There is less than a second of sound in it.",
            "声音不足一秒。",
        ),
        Unusable::CutOff { there, promised } => {
            let (there, promised) = (clock(there), clock(promised));
            if words.chinese {
                format!("文件不完整：{promised} 中只有 {there}。")
            } else {
                format!("The file is cut off: only {there} of {promised} are there.")
            }
        }
    }
}

fn failed(problem: &Problem, words: Words) -> String {
    let text = match problem {
        Problem::Stopped => String::new(),
        Problem::Lost(Missing::Connection) => words.say(
            "The connection to the band was lost.",
            "与手环的连接已中断。",
        ),
        Problem::Lost(Missing::Player | Missing::Receiver) => words.say(
            "BandTune stopped running on the band.",
            "手环上的随环听已停止运行。",
        ),
        Problem::Lost(Missing::Permission) => words.say(
            "AstroBox was not allowed to send it.",
            "未允许 AstroBox 发送。",
        ),
        Problem::Refused(outcome) => match outcome.status {
            Status::Full => words.say(
                "There is not enough room on the band. Delete some songs first, in the list below or on \
                 the band.",
                "手环存储空间不足，请先在下方列表或手环上删除一些歌曲。",
            ),
            Status::TooMany => {
                words.say("The band has 999 songs already.", "手环上已有 999 首歌。")
            }
            Status::ListUnreadable => words.say(
                "The list of songs on the band is damaged. Nothing was changed.",
                "手环上的歌曲列表已损坏，未做任何更改。",
            ),
            Status::NotPlayable => words.say(
                "BandTune could not play this song.",
                "随环听无法播放这首歌。",
            ),
            Status::Damaged => words.say(
                "The song did not arrive undamaged.",
                "歌曲传输后校验未通过。",
            ),
            Status::Storage => {
                let text = words.say("The band could not save the song", "手环无法保存歌曲");
                format!("{text} ({}).", outcome.value)
            }
            _ => words.say(
                "BandTune did not understand this plugin. Please update both.",
                "随环听无法识别此插件，请更新两者。",
            ),
        },
    };
    let again = words.say(" Add it again to try once more.", " 可重新添加后再试。");
    if worth_another_try(problem) {
        text + &again
    } else {
        text
    }
}

/// What is on the band, and how to get rid of it.
fn list(app: &App, words: Words) -> View {
    const MOST: usize = 300;
    /// With more songs the buttons are also below them.
    const LONG: usize = 8;
    let separator = || View::new(Kind::Separator).prop("size", "4");
    let card = View::card().child(View::heading(words.say("On the band", "手环上的歌曲")));
    let mut card = card.child(delete(app, words));
    for song in app.songs().iter().take(MOST) {
        card = card.child(separator()).child(entry(app, song, words));
    }
    let more = app.songs().len().saturating_sub(MOST);
    let more = (more != 0).then(|| match words.chinese {
        true => format!("另有 {more} 首"),
        false => format!("and {more} more"),
    });
    card = card.maybe(more.map(|text| View::text(text, 13, QUIET)));
    if app.songs().len() > LONG {
        card = card.child(separator()).child(delete(app, words));
    }
    card
}

/// What was ticked, the button to delete it, and what comes of that.
fn delete(app: &App, words: Words) -> View {
    let (count, size) = app.ticked();
    let column = View::column(8);
    let column = match app.deleting() {
        Deleting::Now { gone, all } => {
            let percent = gone * 100 / all.max(1);
            let bar = View::new(Kind::Progress)
                .prop("value", percent.to_string())
                .prop("max", "100")
                .prop("size", "2")
                .prop("color", "red");
            let text = if words.chinese {
                format!("正在删除：{gone}/{all}")
            } else {
                format!("Deleting: {gone} of {all} done")
            };
            return column.child(View::text(text, 14, QUIET)).child(bar);
        }
        Deleting::Sure => {
            let (question, yes, no) = match (words.chinese, count) {
                (true, _) => (
                    format!("确定从手环删除这 {count} 首歌吗？删除后无法恢复。"),
                    format!("删除 {count} 首"),
                    "取消",
                ),
                (false, 1) => (
                    "Delete this song from the band? This cannot be undone.".into(),
                    "Delete it".into(),
                    "Keep it",
                ),
                (false, _) => (
                    format!("Delete these {count} songs from the band? This cannot be undone."),
                    format!("Delete {count} songs"),
                    "Keep them",
                ),
            };
            return column.child(View::text(question, 14, BAD)).child(
                View::row()
                    .child(View::button(&yes, click::DELETE_NOW, "solid", "red"))
                    .child(View::button(no, click::KEEP, "soft", "gray")),
            );
        }
        Deleting::Failed(problem) => column.child(View::text(not_deleted(problem, words), 13, BAD)),
        Deleting::Done(count) => {
            let text = match (words.chinese, count) {
                (true, _) => format!("已删除 {count} 首歌。"),
                (false, 1) => "1 song deleted.".into(),
                (false, _) => format!("{count} songs deleted."),
            };
            column.child(View::text(text, 13, QUIET))
        }
        Deleting::No => column,
    };
    let all = if count == app.songs().len() {
        View::button(
            &words.say("Select none", "取消全选"),
            click::TICK_NONE,
            "soft",
            "gray",
        )
    } else {
        View::button(
            &words.say("Select all", "全选"),
            click::TICK_ALL,
            "soft",
            "gray",
        )
    };
    let text = match (words.chinese, count) {
        (_, 0) => words.say("Tick the songs you want to delete.", "勾选要删除的歌曲。"),
        (true, _) => format!("已选 {count} 首 · {}", megabytes(size)),
        (false, _) => format!("{count} selected · {}", megabytes(size)),
    };
    let button = (count != 0)
        .then(|| View::button(&words.say("Delete", "删除"), click::DELETE, "soft", "red"));
    column.child(
        View::row()
            .child(all)
            .child(View::text(text, 14, QUIET).style(Style::Grow))
            .maybe(button),
    )
}

fn not_deleted(problem: Problem, words: Words) -> String {
    match problem {
        Problem::Lost(Missing::Permission) => words.say(
            "AstroBox was not allowed to ask the band. Nothing more was deleted.",
            "未允许 AstroBox 与手环通信，其余歌曲未删除。",
        ),
        Problem::Refused(outcome) if outcome.status == Status::Done => words.say(
            "A song is still in use on the band. Stop the music there and try again.",
            "有歌曲仍在使用中，请在手环上停止播放后重试。",
        ),
        Problem::Refused(outcome) if outcome.status == Status::Storage => {
            let text = words.say(
                "The band could not delete everything",
                "手环未能删除全部歌曲",
            );
            format!("{text} ({}).", outcome.value)
        }
        Problem::Refused(_) => words.say(
            "BandTune did not understand this plugin. Please update both.",
            "随环听无法识别此插件，请更新两者。",
        ),
        Problem::Lost(_) | Problem::Stopped => words.say(
            "The band did not answer. What is still in the list is still there.",
            "手环没有响应。列表中的歌曲仍在手环上。",
        ),
    }
}

fn entry(app: &App, song: &OnBand, words: Words) -> View {
    let time = clock(song.length_ms);
    let below = match song.artist.as_str() {
        "" => time,
        artist => format!("{artist} · {time}"),
    };
    let names = View::column(2)
        .style(Style::Grow)
        .child(View::line(&song.title, 15, TEXT))
        .child(View::line(below, 13, QUIET));
    let pack = (!song.own).then(|| View::badge(words.say("song pack", "歌曲包"), "gray"));
    // The names can be clicked as well: a checkbox is a small target on an iPad.
    let click = format!("{}{:08x}", click::TICK, song.mark);
    let ticked = app.is_ticked(song);
    let mut tick = View::new(Kind::Checkbox)
        .prop("checked", ticked.to_string())
        .prop("size", "2")
        .prop("aria-label", &song.title)
        .style(Style::Firm);
    let mut names = names;
    if app.can_tick() {
        (tick.change, names.click) = (Some(click.clone()), Some(click));
    } else {
        tick.disabled = true;
    }
    View::row().child(tick).child(names).maybe(pack)
}

fn clock(ms: u32) -> String {
    let seconds = (ms + 500) / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn megabytes(bytes: u64) -> String {
    if bytes < 100_000 {
        return format!("{} KB", bytes.div_ceil(1000));
    }
    format!("{:.1} MB", bytes as f64 / 1e6)
}
