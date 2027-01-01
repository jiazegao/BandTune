//! The pages for playlists, sound and headphones. They use the words of the band's pages.

use band_upload::wire::{
    Connection, LISTED, LOUDEST, Link, Outcome, PLAYLISTS, QUALITIES, RESERVES, SLEEPS, Settings,
    Trouble, percent,
};

use super::*;
use crate::desk::Headphones;

pub fn page(app: &App, words: Words, now: u64, page: View) -> View {
    if !matches!(app.player(), Player::Here { .. }) {
        return page; // The band's card says what is missing.
    }
    if !app.has_extras() {
        return page.child(View::card().child(View::text(
            words.say(
                "Update BandTune on the band to version 1.1.0 or later first. Then you can change \
                 this here.",
                "请先把手环上的随环听更新到 1.1.0 或更高版本，之后就能在这里更改。",
            ),
            14,
            NOTE,
        )));
    }
    let page = page.maybe(app.desk().problem().map(|problem| trouble(problem, words)));
    let settings = app.settings(now);
    match (app.tab(), settings) {
        (Tab::Headphones, _) => headphones(app, words, page),
        (Tab::Playlists, Some(settings)) => playlists(app, &settings, words, page),
        (Tab::Sound, Some(settings)) => sound(&settings, words, page),
        _ if app.desk().problem().is_some() => page,
        _ => page.child(reading(words)),
    }
}

fn reading(words: Words) -> View {
    View::card().child(View::text(words.say("Reading…", "正在读取…"), 14, QUIET))
}

/// Something did not work. Nothing more is done until the person clicks.
fn trouble(problem: Problem, words: Words) -> View {
    let text = match problem {
        Problem::Lost(Missing::Permission) => words.say(
            "AstroBox was not allowed to talk to BandTune.",
            "尚未允许 AstroBox 与随环听通信。",
        ),
        Problem::Lost(_) | Problem::Stopped => words.say(
            "The band did not answer. Is it nearby?",
            "手环没有响应，请确认手环在附近。",
        ),
        Problem::Refused(Outcome { status, value }) => match status {
            Status::NotNow => what_is_wrong(Trouble::from_value(value), words),
            Status::Full if words.chinese => format!("歌单已满，最多存放 {LISTED} 首歌。"),
            Status::Full => format!("This playlist is full. It holds {LISTED} songs at most."),
            Status::Storage if words.chinese => format!("手环无法保存（{value}）。"),
            Status::Storage => format!("The band could not save this ({value})."),
            _ => words.say(
                "BandTune did not understand this plugin. Please update both.",
                "随环听无法识别此插件，请更新两者。",
            ),
        },
    };
    let again = words.say("Try again", "重试");
    View::card().child(
        View::row()
            .child(View::text(text, 14, NOTE).style(Style::Grow))
            .child(View::button(&again, click::AGAIN, "soft", "gray")),
    )
}

fn what_is_wrong(trouble: Trouble, words: Words) -> String {
    match trouble {
        Trouble::None => String::new(),
        Trouble::NoAnswer => words.say(
            "No answer. Turn the headphones on and try again.",
            "没有响应，请先打开耳机再试。",
        ),
        Trouble::Unfit => words.say(
            "These headphones do not work with this player.",
            "这副耳机与本播放器不兼容。",
        ),
        Trouble::Busy => words.say(
            "The band is busy. Try again in a moment.",
            "手环正忙，请稍后再试。",
        ),
        Trouble::OtherPlayer => words.say(
            "Another player uses the band's Bluetooth. Restart the band.",
            "其他播放器正在使用手环的蓝牙，请重启手环。",
        ),
        Trouble::Song => words.say("A song cannot be read.", "有歌曲无法读取。"),
        Trouble::NoHeadphones => words.say(
            "Connect headphones first. Some only let you set the volume on themselves.",
            "请先连接耳机。有些耳机只能在耳机上调音量。",
        ),
        Trouble::Leaving => words.say(
            "The band is deleting everything. Restart it after that.",
            "手环正在删除全部数据，请在完成后重启手环。",
        ),
        Trouble::Code(code) => format!("{} {code}", words.say("Error", "错误")),
    }
}

/// One of several, each with its name and what a click on it is called. They take as many lines
/// as they need.
fn choices(
    options: impl IntoIterator<Item = (String, String)>,
    is_on: impl Fn(usize) -> bool,
    least: u32,
) -> View {
    let grid = View::new(Kind::Grid)
        .style(Style::Columns(least))
        .style(Style::Gap(8));
    (0..).zip(options).fold(grid, |grid, (at, (name, click))| {
        let on = is_on(at);
        let (look, color) = if on {
            ("solid", "blue")
        } else {
            ("soft", "gray")
        };
        let button = View::button(&name, click, look, color);
        grid.child(button.prop("aria-pressed", on.to_string()))
    })
}

fn heading_with(text: String, badge: Option<View>) -> View {
    View::row()
        .child(View::heading(text).style(Style::Grow))
        .maybe(badge)
}

fn note(text: String) -> View {
    View::text(text, 13, QUIET)
}

// ---- playlists ----

fn list_name(list: u8, words: Words) -> String {
    match list {
        0 => words.say("All songs", "全部歌曲"),
        1 => words.say("Liked", "我喜欢"),
        _ => format!("{} {}", words.say("List", "歌单"), list - 1),
    }
}

fn playlists(app: &App, settings: &Settings, words: Words, page: View) -> View {
    let open = app.open_list();
    let lists = (0..=PLAYLISTS as u8).map(|list| {
        let songs = match list.checked_sub(1) {
            None => Some(app.songs().len()),
            Some(list) => app.desk().list(list).map(|keys| on_band(app, &keys)),
        };
        let songs = songs.map_or(String::new(), |songs| format!(" · {songs}"));
        let name = list_name(list, words) + &songs;
        (name, click::on(click::OPEN, list))
    });
    let page = page.child(choices(lists, |at| at == usize::from(open), 108));
    let plays = (settings.queue == open && settings.song != 0).then(|| {
        if settings.plays {
            View::badge(words.say("Playing", "正在播放"), "blue")
        } else {
            View::badge(words.say("Paused", "已暂停"), "gray")
        }
    });
    let orders = [
        ("In order", "顺序播放"),
        ("Repeat all", "列表循环"),
        ("Repeat one", "单曲循环"),
        ("Shuffle", "随机播放"),
    ];
    let orders = (0..).zip(orders).map(|(number, (english, chinese))| {
        let name = words.say(english, chinese);
        (name, click::on(click::ORDER, number))
    });
    let order = usize::from(settings.orders[usize::from(open)]);
    let card = View::card()
        .child(heading_with(list_name(open, words), plays))
        .child(choices(orders, |at| at == order, 92));
    if open == 0 {
        let text = words.say(
            "These are all songs on the band. Send and delete them under Songs.",
            "这里是手环上的全部歌曲。发送和删除请到“歌曲”页。",
        );
        return page.child(card.child(note(text)));
    }
    page.child(if app.choosing() {
        choose(app, card, words)
    } else {
        songs_of(app, settings, card, words)
    })
}

/// How many of these songs are on the band.
fn on_band(app: &App, keys: &[u64]) -> usize {
    let there = |key: &&u64| app.songs().iter().any(|song| song.key == **key);
    keys.iter().filter(there).count()
}

/// The songs of the open playlist, with buttons to sort them and to take them out.
fn songs_of(app: &App, settings: &Settings, card: View, words: Words) -> View {
    let Some((songs, missing)) = app.listed() else {
        return card.child(note(words.say("Reading…", "正在读取…")));
    };
    let count = match (words.chinese, songs.len()) {
        (true, count) => format!("{count} 首歌"),
        (false, 1) => "1 song".into(),
        (false, count) => format!("{count} songs"),
    };
    let choose = words.say("Choose songs", "选择歌曲");
    let choose = View::button(&choose, click::on(click::CHOOSE, "on"), "solid", "blue");
    let mut card = card.child(
        View::row()
            .child(note(count).style(Style::Grow))
            .child(choose.only_if(!app.songs().is_empty())),
    );
    for (at, song) in songs.iter().enumerate().take(MOST) {
        let button = |text: &str, label: String, name: &str| {
            let click = click::on(name, format_args!("{:016x}", song.key));
            View::button(text, click, "soft", "gray")
                .prop("size", "1")
                .prop("aria-label", label)
        };
        let plays = (song.key == settings.song).then(|| {
            if settings.plays {
                View::badge(words.say("Playing", "正在播放"), "blue")
            } else {
                View::badge(words.say("Paused", "已暂停"), "gray")
            }
        });
        let (up, down) = (words.say("Move up", "上移"), words.say("Move down", "下移"));
        let out = words.say("Remove", "移除");
        card = card.child(View::separator()).child(
            View::row()
                .child(names(song))
                .maybe(plays)
                .child(button("↑", up, click::UP).only_if(at != 0))
                .child(button("↓", down, click::DOWN).only_if(at + 1 < songs.len()))
                .child(button(&out, out.clone(), click::TAKE)),
        );
    }
    let elsewhere = match (words.chinese, missing) {
        (true, _) => format!("另有 {missing} 首歌目前不在手环上，传回后会重新出现。"),
        (false, 1) => {
            "1 more song is not on the band now. It comes back when you send it again.".into()
        }
        (false, _) => {
            format!(
                "{missing} more songs are not on the band now. They come back when you send them again."
            )
        }
    };
    card.maybe(and_more(songs.len(), words))
        .maybe((missing != 0).then(|| note(elsewhere)))
}

/// All songs of the band with a tick for those in the open playlist. Every tick counts at once.
fn choose(app: &App, card: View, words: Words) -> View {
    let Some(keys) = app.desk().list(app.open_list() - 1) else {
        return card.child(note(words.say("Reading…", "正在读取…")));
    };
    let done = words.say("Done", "完成");
    let done = || View::button(&done, click::on(click::CHOOSE, "off"), "solid", "blue");
    let text = words.say(
        "Tick the songs that belong to this list.",
        "勾选要放进这个歌单的歌曲。",
    );
    let mut card = card.child(
        View::row()
            .child(note(text).style(Style::Grow))
            .child(done()),
    );
    for song in app.songs().iter().take(MOST) {
        let click = click::on(click::PUT, format_args!("{:016x}", song.key));
        let row = tick(song, keys.contains(&song.key), Some(click), words);
        card = card.child(View::separator()).child(row);
    }
    let long = app.songs().len() > 8;
    card.maybe(and_more(app.songs().len(), words))
        .maybe(long.then(View::separator))
        .maybe(long.then(|| View::row().child(done())))
}

// ---- sound ----

fn sound(settings: &Settings, words: Words, page: View) -> View {
    page.child(volume(settings, words))
        .child(quality(settings, words))
        .child(sleep(settings, words))
}

fn volume(settings: &Settings, words: Words) -> View {
    let title = words.say("Volume", "音量");
    let Some(volume) = settings.volume else {
        let text = if settings.link.connection == Connection::Connected {
            words.say(
                "These headphones only let you set the volume on themselves.",
                "这副耳机只能在耳机上调音量。",
            )
        } else {
            words.say("Connect headphones first.", "请先连接耳机。")
        };
        let other = words.say("Headphones", "耳机");
        let way = View::button(&other, click::on(click::TAB, "headphones"), "soft", "gray");
        let away = settings.link.connection != Connection::Connected;
        return View::card().child(View::heading(title)).child(
            View::row()
                .child(View::text(text, 14, QUIET).style(Style::Grow))
                .maybe(away.then_some(way)),
        );
    };
    let button = |sign: &str, what: &str, label: String| {
        View::button(sign, click::on(click::VOLUME, what), "soft", "gray").prop("aria-label", label)
    };
    let mut slider = View::new(Kind::Slider)
        .prop("min", "0")
        .prop("max", LOUDEST.to_string())
        .prop("step", "1")
        .prop("value", volume.to_string())
        .prop("key", click::VOLUME)
        .style(Style::Grow);
    slider.change = Some(click::VOLUME.into());
    let quieter = button("−", "down", words.say("Quieter", "减小音量"));
    let louder = button("+", "up", words.say("Louder", "增大音量"));
    View::card()
        .child(
            View::row()
                .child(View::heading(title).style(Style::Grow))
                .child(View::text(format!("{}%", percent(volume)), 15, TEXT).style(Style::Firm)),
        )
        .child(
            View::row()
                .child(quieter.only_if(volume != 0))
                .child(slider)
                .child(louder.only_if(volume < LOUDEST)),
        )
}

/// How the music is sent.
fn quality(settings: &Settings, words: Words) -> View {
    let names = [("Steady", "稳定"), ("Good", "较好"), ("Best", "最好")];
    let levels = QUALITIES.into_iter().zip(names);
    let levels = levels.map(|(quality, (english, chinese))| {
        let name = format!("{} ({quality})", words.say(english, chinese));
        (name, click::on(click::QUALITY, quality))
    });
    let card = View::card()
        .child(View::heading(words.say("Quality", "音质")))
        .child(choices(levels, |at| QUALITIES[at] == settings.quality, 92))
        .child(note(words.say(
            "A higher number sounds better. If the music breaks off, take a lower one.",
            "数值越高，声音越好。如果经常断音，请选低一档。",
        )))
        .maybe(settings.agreed.map(|(quality, joint)| {
            let mode = match joint {
                true => words.say("joint stereo", "联合立体声"),
                false => words.say("separate stereo", "普通立体声"),
            };
            note(match words.chinese {
                true => format!("当前使用：{quality} · {mode}"),
                false => format!("In use now: {quality} · {mode}"),
            })
        }));

    let title = words.say("Joint stereo", "联合立体声");
    let mut switch = View::new(Kind::Switch)
        .prop("checked", settings.joint.to_string())
        .prop("aria-label", &title)
        .style(Style::Firm);
    switch.change = Some(click::JOINT.into());
    let mut name = View::text(title, 15, TEXT).style(Style::Grow);
    name.click = Some(click::JOINT.into());
    let later = settings
        .agreed
        .is_some_and(|(_, used)| used != settings.joint);
    let card = card
        .child(View::separator())
        .child(View::row().child(name).child(switch))
        .maybe(later.then(|| {
            let text = words.say(
                "Takes effect when the headphones connect the next time.",
                "重新连接耳机后生效。",
            );
            View::text(text, 13, NOTE)
        }));

    let reserves = RESERVES.into_iter().map(|ms| {
        let seconds = f32::from(ms) / 1000.0;
        let name = format!("{seconds} {}", words.say("s", "秒"));
        (name, click::on(click::RESERVE, ms))
    });
    card.child(View::separator())
        .child(View::text(words.say("Kept ready", "耳机预存"), 15, TEXT))
        .child(choices(reserves, |at| RESERVES[at] == settings.reserve, 72))
        .child(note(words.say(
            "The headphones get music in advance, so that short breaks cannot be heard. AirPods \
             need 0 s, or they fall silent.",
            "提前把音乐发给耳机，短暂的停顿就听不出来。AirPods 请用 0 秒，否则会没有声音。",
        )))
}

fn sleep(settings: &Settings, words: Words) -> View {
    let times = SLEEPS.into_iter().map(|minutes| {
        let name = match minutes {
            0 => words.say("Off", "关闭"),
            _ => format!("{minutes} {}", words.say("min", "分钟")),
        };
        (name, click::on(click::SLEEP, minutes))
    });
    // The time that is left belongs to the next longer choice.
    let left = settings.sleep;
    let on = SLEEPS.iter().position(|minutes| *minutes >= left);
    let text = match (left, words.chinese) {
        (0, _) => words.say(
            "The music pauses by itself after this time.",
            "到时间后，音乐会自动暂停。",
        ),
        (_, true) => format!("音乐将在 {left} 分钟后暂停。"),
        (_, false) => format!("The music pauses in {left} min."),
    };
    View::card()
        .child(View::heading(words.say("Sleep timer", "定时关闭")))
        .child(choices(times, |at| Some(at) == on, 76))
        .child(note(text))
}

// ---- headphones ----

fn headphones(app: &App, words: Words, page: View) -> View {
    let Some((link, all)) = app.desk().headphones() else {
        return if app.desk().problem().is_some() {
            page
        } else {
            page.child(reading(words))
        };
    };
    let (paired, found): (Vec<_>, Vec<_>) = all.iter().partition(|one| one.paired);
    page.child(connection(link, all, words))
        .maybe((!paired.is_empty()).then(|| pairings(app, link, &paired, words)))
        .child(search(app, link, &found, words))
}

fn name_of(headphones: &Headphones, words: Words) -> String {
    match headphones.name.as_str() {
        "" => words.say("Headphones", "耳机"),
        name => name.to_owned(),
    }
}

/// Who is connected, and what is wrong if nobody is.
fn connection(link: Link, all: &[Headphones], words: Words) -> View {
    let (state, color) = match link.connection {
        Connection::Connected => (words.say("Connected", "已连接"), "green"),
        Connection::Connecting => (words.say("Connecting…", "正在连接…"), "blue"),
        Connection::Failed => (words.say("Can't connect", "连接失败"), "amber"),
        Connection::Away => (words.say("Not connected", "未连接"), "gray"),
        Connection::Off => (words.say("Bluetooth off", "蓝牙已关闭"), "amber"),
    };
    let active = all.iter().find(|one| one.active);
    let active = active.or_else(|| all.iter().find(|one| one.last));
    let title = active.map_or_else(
        || words.say("Headphones", "耳机"),
        |one| name_of(one, words),
    );
    let wrong = match link {
        Link {
            connection: Connection::Off,
            ..
        } => words.say(
            "Turn on Bluetooth on the band first.",
            "请先打开手环的蓝牙。",
        ),
        Link {
            connection: Connection::Connected | Connection::Connecting,
            ..
        } => String::new(),
        Link { trouble, .. } => what_is_wrong(trouble, words),
    };
    let button = match link.connection {
        Connection::Connected => Some((words.say("Disconnect", "断开连接"), click::DISCONNECT)),
        Connection::Connecting => Some((words.say("Cancel", "取消"), click::DISCONNECT)),
        // Headphones that were reset have forgotten the band.
        Connection::Failed => Some((words.say("Pair again", "重新配对"), click::PAIR_AGAIN)),
        Connection::Away | Connection::Off => None,
    };
    View::card()
        .child(heading_with(title, Some(View::badge(state, color))))
        .maybe((!wrong.is_empty()).then(|| View::text(wrong, 14, NOTE)))
        .maybe(
            button
                .map(|(text, click)| View::row().child(View::button(&text, click, "soft", "gray"))),
        )
}

/// The headphones that the band is paired with.
fn pairings(app: &App, link: Link, paired: &[&Headphones], words: Words) -> View {
    let title = words.say("Paired with the band", "已配对的耳机");
    let card = View::card().child(View::heading(title));
    paired.iter().fold(card, |card, one| {
        let digits = click::digits(one.address);
        if app.unpairing() == Some(one.address) {
            return card.child(View::separator()).child(unpair(one, words));
        }
        let calls = one.active && link.connection == Connection::Connecting
            || app.desk().is_wanted(one.address);
        let below = if one.active && link.connection == Connection::Connected {
            Some(words.say("Connected", "已连接"))
        } else if calls {
            Some(words.say("Connecting…", "正在连接…"))
        } else if one.last {
            Some(words.say("Play calls these", "播放时会自动连接"))
        } else {
            None
        };
        let names = View::column(2)
            .style(Style::Grow)
            .child(View::line(name_of(one, words), 15, TEXT))
            .maybe(below.map(|text| View::line(text, 13, QUIET)));
        let free = !one.active && !calls;
        let connect = View::button(
            &words.say("Connect", "连接"),
            click::on(click::CONNECT, &digits),
            "soft",
            "blue",
        );
        let remove = View::button(
            &words.say("Unpair", "删除配对"),
            click::on(click::UNPAIR, &digits),
            "soft",
            "gray",
        );
        let row = View::row().child(names);
        card.child(View::separator()).child(if free {
            row.child(connect.only_if(link.connection != Connection::Off))
                .child(remove)
        } else {
            row
        })
    })
}

fn unpair(one: &Headphones, words: Words) -> View {
    let name = name_of(one, words);
    let question = match words.chinese {
        true => format!("确定删除与“{name}”的配对吗？以后要用它，需要重新配对。"),
        false => format!("Unpair {name}? To use them again, you have to pair them anew."),
    };
    let (yes, no) = (words.say("Unpair", "删除配对"), words.say("Cancel", "取消"));
    View::column(8).child(View::text(question, 14, BAD)).child(
        View::row()
            .child(View::button(&yes, click::UNPAIR_NOW, "solid", "red"))
            .child(View::button(&no, click::STAY_PAIRED, "soft", "gray")),
    )
}

/// Finding new headphones.
fn search(app: &App, link: Link, found: &[&Headphones], words: Words) -> View {
    let (text, click) = if link.searching {
        (words.say("Stop search", "停止搜索"), click::STOP_SEARCH)
    } else {
        (words.say("Search", "搜索耳机"), click::SEARCH)
    };
    let busy = [Connection::Connected, Connection::Connecting].contains(&link.connection);
    let possible = link.searching || !busy && link.connection != Connection::Off;
    let advice = match (busy, link.searching) {
        (_, true) => words.say("Searching…", "正在搜索…"),
        (true, _) => words.say(
            "To search for others, disconnect these first.",
            "要搜索其他耳机，请先断开当前的连接。",
        ),
        (false, _) => words.say(
            "Put the headphones into pairing mode first.",
            "请先让耳机进入配对模式。",
        ),
    };
    let card = View::card()
        .child(View::heading(words.say("New headphones", "新的耳机")))
        .child(
            View::row()
                .child(View::button(&text, click, "soft", "blue").only_if(possible))
                .child(note(advice).style(Style::Grow)),
        );
    found.iter().fold(card, |card, one| {
        let digits = click::digits(one.address);
        let calls = one.active || app.desk().is_wanted(one.address);
        let below = match (calls, one.signal) {
            _ if one.active && link.connection == Connection::Connected => {
                Some(words.say("Connected", "已连接"))
            }
            (true, _) => Some(words.say("Connecting…", "正在连接…")),
            (_, 0) => None,
            (_, signal) => Some(format!("{} {signal} dBm", words.say("Signal", "信号"))),
        };
        let names = View::column(2)
            .style(Style::Grow)
            .child(View::line(name_of(one, words), 15, TEXT))
            .maybe(below.map(|text| View::line(text, 13, QUIET)));
        let pair = View::button(
            &words.say("Pair", "配对"),
            click::on(click::CONNECT, &digits),
            "soft",
            "blue",
        );
        card.child(View::separator())
            .child(View::row().child(names).child(pair.only_if(!calls)))
    })
}
