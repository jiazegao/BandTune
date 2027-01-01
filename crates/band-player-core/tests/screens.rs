//! Checks every page in every state and language: nothing is cut, out of the
//! panel or too small to hit, and every button does what its page may do.

#[allow(dead_code)]
#[path = "../examples/preview.rs"]
mod preview;

use band_player_core::icons::{ICONS, Icon};
use band_player_core::lists::Source;
use band_player_core::player::Order;
use band_player_core::scene::{
    Align, Area, CORNER, HEIGHT, Item, NONE, Overflow, Scene, TOP, WIDTH,
};
use band_player_core::screens::{
    Action, Forget, Headphones, LIST_SONGS, Notice, PAGE_NUMBERS, Page, Playback, SOURCE, View,
    draw,
};
use preview::{ASSETS, PAGES, line, scroll, states, width, wrap};

/// Draws every page in every state and language. The check gets a name for the
/// picture to put into its messages.
fn every(mut check: impl FnMut(&str, Page, &View, &Scene)) {
    let mut scene = Scene::new();
    for chinese in [false, true] {
        for (state, view) in states(chinese) {
            for page in PAGES {
                draw(&mut scene, page, &view);
                let place = format!("{page:?}, {state}, chinese: {chinese}");
                check(&place, page, &view, &scene);
            }
        }
    }
}

fn state(name: &str) -> View<'static> {
    let mut all = states(false).into_iter();
    all.find(|state| state.0 == name).expect("no such state").1
}

fn page(page: Page, view: &View) -> Scene {
    let mut scene = Scene::new();
    draw(&mut scene, page, view);
    scene
}

fn area(item: &Item) -> Area {
    match *item {
        Item::Box { area, .. } | Item::Text { area, .. } | Item::Image { area, .. } => area,
    }
}

/// Black on black, and nothing to tap: it only holds the texts on it together.
fn unseen(item: &Item) -> bool {
    matches!(
        *item,
        Item::Box {
            color: 0,
            action: NONE,
            ..
        }
    )
}

/// Where an item can be seen: for a text the letters of each line, without the
/// empty space around them.
fn ink(scene: &Scene, item: &Item) -> Vec<Area> {
    if unseen(item) {
        return vec![];
    }
    let Item::Text {
        area,
        text,
        size,
        align,
        overflow,
        ..
    } = *item
    else {
        return vec![area(item)];
    };
    let lines = match overflow {
        Overflow::Wrap => wrap(scene.str(text), size, area.w),
        _ => vec![scene.str(text).to_owned()],
    };
    let line_of = |(row, text): (i16, &String)| {
        let w = area.w.min(width(text, size) as i16);
        let x = match align {
            Align::Left => area.x,
            Align::Center => area.x + (area.w - w) / 2,
            Align::Right => area.right() - w,
        };
        let above = (line(size) - i16::from(size)) / 2;
        Area::new(x, area.y + row * line(size) + above, w, size.into())
    };
    (0..).zip(&lines).map(line_of).collect()
}

/// The items that react to taps.
fn buttons(scene: &Scene) -> Vec<(Area, Action)> {
    let actions = scene.items().iter().filter_map(|item| match *item {
        Item::Box { area, action, .. } | Item::Image { area, action, .. } => Some((area, action)),
        Item::Text { .. } => None,
    });
    actions
        .filter(|(_, action)| *action != NONE)
        .map(|(area, action)| (area, Action::from_code(action).expect("unknown action")))
        .collect()
}

fn actions(scene: &Scene) -> Vec<Action> {
    buttons(scene).into_iter().map(|button| button.1).collect()
}

fn texts(scene: &Scene) -> Vec<String> {
    let texts = scene.items().iter().filter_map(|item| match *item {
        Item::Text { text, .. } => Some(scene.str(text).to_owned()),
        _ => None,
    });
    texts.collect()
}

/// The texts on a button.
fn on(scene: &Scene, button: Area) -> Vec<&str> {
    let texts = scene.items().iter().filter_map(|item| match *item {
        Item::Text { area, text, .. } if inside(area, button) => Some(scene.str(text)),
        _ => None,
    });
    texts.collect()
}

fn says(scene: &Scene, text: &str) -> bool {
    texts(scene).iter().any(|line| line == text)
}

/// Names come from outside and may be too long for their line.
fn is_name(view: &View, text: &str) -> bool {
    let song = view.song.iter().chain(view.list);
    let songs = song.flat_map(|song| [song.title, song.artist]);
    let headphones = match view.headphones {
        Headphones::Away(Some(name))
        | Headphones::Connecting(name)
        | Headphones::Connected(name)
        | Headphones::Failed(name) => name,
        _ => "",
    };
    songs
        .chain(view.devices.iter().map(|device| device.name))
        .chain([headphones])
        .any(|name| !text.is_empty() && name.starts_with(text))
}

/// Whether a rectangle with round corners lies inside the panel, when `y` is
/// where its top is on the panel.
fn in_panel(area: Area, radius: i16, y: i16) -> bool {
    let [wide, high, round, radius] = [WIDTH, HEIGHT, CORNER, radius].map(f32::from);
    let xs = [area.x, area.right()].map(f32::from);
    let ys = [y, y + area.h].map(f32::from);
    // How far the middle of its corner is outside the middle of the panel's corner next to it.
    let beyond = |at: f32, size: f32| {
        let (near, far) = (round - at - radius, at - radius - (size - round));
        near.max(far).max(0.0)
    };
    let corner = |x: f32, y: f32| {
        let inside = x >= 0.0 && x <= wide && y >= 0.0 && y <= high;
        inside && beyond(x, wide).hypot(beyond(y, high)) + radius <= round + 0.01
    };
    xs.into_iter().all(|x| ys.into_iter().all(|y| corner(x, y)))
}

/// The icons on a page, and where they are.
fn icons(scene: &Scene) -> Vec<(Area, &'static str)> {
    let images = scene.items().iter().filter_map(|item| match *item {
        Item::Image { area, path, .. } => Some((area, scene.str(path).rsplit('/').next()?)),
        _ => None,
    });
    images
        .filter_map(|(area, name)| {
            let icon = ICONS.iter().find(|icon| icon.name == name)?;
            Some((area, icon.name))
        })
        .collect()
}

fn shows(scene: &Scene, icon: Icon) -> bool {
    let name = ICONS[icon as usize].name;
    icons(scene).iter().any(|(_, other)| *other == name)
}

#[test]
fn action_codes_round_trip() {
    let mut all = vec![
        Action::Toggle,
        Action::Next,
        Action::Previous,
        Action::Back10,
        Action::Forward10,
        Action::Stop,
        Action::Order,
        Action::ListOrder,
        Action::Sleep,
        Action::Quieter,
        Action::Louder,
        Action::Search,
        Action::StopSearch,
        Action::Reconnect,
        Action::Disconnect,
        Action::PairAgain,
        Action::Quality,
        Action::Joint,
        Action::Reserve,
        Action::Delete,
        Action::Forget,
    ];
    for list in 0..4 {
        all.extend([Action::Show(list), Action::Add(list), Action::Remove(list)]);
    }
    all.extend(PAGES.map(Action::Open));
    for number in [0, 1, 255, 256, 511, u16::MAX] {
        all.extend([Action::Play(number), Action::Turn(number)]);
    }
    all.extend([0, 1, 0x5c3a1f, 0xff_ffff].map(Action::Device));
    let mut codes: Vec<_> = all.iter().map(|action| action.code()).collect();
    for (action, code) in all.iter().zip(&codes) {
        assert_ne!(*code, NONE);
        assert_eq!(Action::from_code(*code), Some(*action));
    }
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), all.len(), "two actions share a code");
    // A key that is too long must not turn into another action.
    let long = Action::from_code(Action::Device(0xffff_ffff).code());
    assert_eq!(long, Some(Action::Device(0xff_ffff)));
}

#[test]
fn unknown_codes_are_no_actions() {
    for code in [NONE, 1, 0xff_ffff, 0xffff_ffff, 0x8000_0000] {
        assert_eq!(Action::from_code(code), None, "{code:#x}");
    }
    for kind in 0..=255 {
        for number in [0, 1, 6, 7, 0xffff, 0x1_0000, 0xff_ffff] {
            let code = kind << 24 | number;
            if let Some(action) = Action::from_code(code) {
                assert_eq!(action.code(), code, "{action:?}");
            }
        }
    }
    for (action, number) in [
        (Action::Open(Page::Library), 8),
        (Action::Show(0), 4),
        (Action::Show(0), 0x100),
        (Action::Add(0), 4),
        (Action::Remove(0), 0x101),
        (Action::Toggle, 1),
        (Action::Play(0), 0x1_0000),
        (Action::Turn(0), 0x1_0000),
    ] {
        assert_eq!(Action::from_code(action.code() + number), None);
    }
}

#[test]
fn everything_fits_the_scene() {
    every(|place, _, view, scene| {
        assert!(!scene.overflowed(), "{place}");
        assert!(!scene.title().is_empty(), "{place}");
        assert!(width(scene.title(), 26) <= 150, "{place}");
        for item in scene.items() {
            let area = area(item);
            let inside = area.x >= 0 && area.right() <= WIDTH && area.y >= 0;
            assert!(inside && area.w > 0 && area.h > 0, "{place}: {item:?}");
            assert!(area.bottom() <= scene.height(), "{place}: {item:?}");
            let Item::Image { area, path, .. } = *item else {
                continue;
            };
            let path = scene.str(path);
            let size = if Some(path) == view.cover {
                130
            } else {
                let name = path.strip_prefix(ASSETS).and_then(|p| p.strip_prefix('/'));
                let icon = ICONS.iter().find(|icon| Some(icon.name) == name);
                icon.unwrap_or_else(|| panic!("{place}: {path}")).size() as i16
            };
            assert!(area.w >= size && area.h >= size, "{place}: {path}");
        }
    });
}

#[test]
fn no_text_is_cut() {
    every(|place, _, view, scene| {
        for item in scene.items() {
            let Item::Text {
                area,
                text,
                size,
                overflow,
                ..
            } = *item
            else {
                continue;
            };
            let text = scene.str(text);
            assert!(size >= 18, "{place}: {text}");
            let lines = match overflow {
                // The band rounds each letter to whole pixels: a line must also
                // do with a little less room.
                Overflow::Wrap => wrap(text, size, area.w - area.w / 24),
                _ if is_name(view, text) => vec![],
                _ => vec![text.to_owned()],
            };
            let height = line(size) * lines.len().max(1) as i16;
            assert!(height <= area.h, "{place}: {text} needs {height}");
            for line in lines {
                let width = width(&line, size);
                assert!(width <= area.w.into(), "{place}: {line} needs {width}");
            }
        }
    });
}

#[test]
fn texts_and_icons_stay_on_their_cards_and_apart() {
    every(|place, _, _, scene| {
        // Texts, and pictures that are no buttons: they belong to the card below them.
        let (mut on_top, mut cards) = (vec![], vec![]);
        for item in scene.items() {
            match item {
                Item::Text { .. } => on_top.extend(ink(scene, item)),
                Item::Image { area, path, .. } => {
                    let name = scene.str(*path).rsplit('/').next();
                    let icon = ICONS.iter().find(|icon| Some(icon.name) == name);
                    let size = icon.map_or(130, |icon| icon.size() as i16);
                    let (x, y) = (area.x + (area.w - size) / 2, area.y + (area.h - size) / 2);
                    on_top.push(Area::new(x, y, size, size));
                }
                _ if unseen(item) => {}
                _ => cards.push(area(item)),
            }
        }
        for (index, part) in on_top.iter().enumerate() {
            for card in &cards {
                assert!(
                    inside(*part, *card) || apart(*part, *card),
                    "{place}: {part:?} {card:?}"
                );
            }
            for other in &on_top[index + 1..] {
                assert!(apart(*part, *other), "{place}: {part:?} {other:?}");
            }
        }
    });
}

fn inside(part: Area, whole: Area) -> bool {
    part.x >= whole.x
        && part.right() <= whole.right()
        && part.y >= whole.y
        && part.bottom() <= whole.bottom()
}

fn apart(a: Area, b: Area) -> bool {
    a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y
}

/// The device draws a card with everything on it once and then moves the picture. Every text or
/// icon that would have to be drawn again and again makes scrolling jerky.
#[test]
fn nearly_everything_can_be_kept_as_pictures() {
    every(|place, _, _, scene| {
        if !scene.scrolls() {
            return;
        }
        let kept: usize = (0..scene.items().len()).map(|at| scene.parts_on(at)).sum();
        let parts = scene.items().iter();
        let parts = parts.filter(|item| !matches!(item, Item::Box { .. }));
        // An advice in words, a title that slides, the lines below it, the numbers of the parts
        // of a list.
        assert!(parts.count() - kept <= 6, "{place}");
    });
}

#[test]
fn buttons_are_easy_to_hit() {
    every(|place, page, _, scene| {
        let buttons = buttons(scene);
        for (index, (area, action)) in buttons.iter().enumerate() {
            assert!(area.w >= 48 && area.h >= 48, "{place}: {action:?}");
            for (other, _) in &buttons[index + 1..] {
                assert!(apart(*area, *other), "{place}: {action:?}");
            }
            // Back down there are only two ways: to the library, and from the player to the
            // list that plays. What was open above is closed then.
            let (to, back) = match action {
                Action::Open(to) => (*to, *to == Page::Library && page != Page::Library),
                Action::Show(_) => (Page::List, page == Page::Player),
                _ => continue,
            };
            assert!(to.number() > page.number() || back, "{place}: opens {to:?}");
        }
    });
}

#[test]
fn every_page_has_a_number_the_band_knows() {
    let mut numbers = PAGES.map(Page::number);
    numbers.sort_unstable();
    assert!(numbers.into_iter().eq(0..PAGE_NUMBERS));
    for page in PAGES {
        assert_eq!(Page::from_number(page.number()), Some(page));
    }
    assert_eq!(Page::from_number(PAGE_NUMBERS), None);
}

#[test]
fn the_player_lies_inside_the_panel() {
    every(|place, page, _, scene| {
        if page != Page::Player {
            return;
        }
        assert_eq!(scroll(scene), 0, "{place}");
        for item in scene.items() {
            let (area, radius) = match *item {
                Item::Box { area, radius, .. } => (area, radius),
                // The corners of a cover are round.
                Item::Image { area, .. } => (area, 22),
                Item::Text { area, .. } => (area, 0),
            };
            assert!(in_panel(area, radius, TOP + area.y), "{place}: {item:?}");
        }
    });
}

#[test]
fn everything_can_be_scrolled_into_the_panel() {
    every(|place, _, _, scene| {
        for item in scene.items() {
            let radius = match *item {
                Item::Box { radius, .. } => radius,
                Item::Image { .. } => 22,
                Item::Text { .. } => 0,
            };
            for part in ink(scene, item) {
                // Up as far as the page scrolls, but not under the title.
                let up = scroll(scene).min(part.y);
                let seen = |up| in_panel(part, radius, TOP + part.y - up);
                assert!(seen(0) || seen(up / 2) || seen(up), "{place}: {item:?}");
            }
        }
    });
}

#[test]
fn a_library_without_songs_says_what_to_do() {
    for name in ["no songs", "no songs, no headphones"] {
        let scene = page(Page::Library, &state(name));
        assert!(says(
            &scene,
            "Send songs with the BandTune plugin in AstroBox"
        ));
        // There is nothing to play, but the headphones can be looked for.
        let ways = [Action::Open(Page::Headphones), Action::Open(Page::Info)];
        assert_eq!(actions(&scene), ways);
    }
    // A player that could not start does not know about songs.
    let scene = page(Page::Library, &state("another player"));
    assert!(!says(&scene, "No songs yet"));
    assert!(says(
        &scene,
        "Another player uses Bluetooth. Restart the band."
    ));
}

#[test]
fn the_library_leads_to_everything() {
    use Action::{ListOrder, Open, Play, Show, Toggle, Turn};
    let scene = page(Page::Library, &state("playing"));
    assert_eq!(scene.title(), "BandTune");
    let mut expected = vec![Toggle, Open(Page::Player)];
    expected.extend([0, 1, 2, 3].map(Show));
    expected.extend([ListOrder, Turn(LIST_SONGS as u16)]);
    expected.extend((0..LIST_SONGS as u16).map(Play));
    expected.push(Turn(LIST_SONGS as u16));
    expected.extend([Open(Page::Headphones), Open(Page::Info)]);
    assert_eq!(actions(&scene), expected);
    for text in ["27 songs", "In order", "12", "AirPods Pro", "Version 1.0.0"] {
        assert!(says(&scene, text), "{text}: {:?}", texts(&scene));
    }
    // Every playlist has its name and its number of songs on its own tile.
    for (list, name, count) in [
        (0, "Liked", "5"),
        (1, "List 1", "12"),
        (2, "List 2", "1"),
        (3, "List 3", "0"),
    ] {
        let mut buttons = buttons(&scene).into_iter();
        let tile = buttons.find(|button| button.1 == Show(list)).unwrap().0;
        assert_eq!(on(&scene, tile), [count, name]);
    }
}

/// The strip on top: the song, or what is wrong with the headphones, and a button.
#[test]
fn the_strip_shows_what_plays() {
    let playing = page(Page::Library, &state("playing"));
    assert!(says(&playing, "Paper Lighthouse") && says(&playing, "Mira Vantongeren"));
    assert!(shows(&playing, Icon::PauseSmall) && !shows(&playing, Icon::PlaySmall));
    let paused = page(Page::Library, &state("paused"));
    assert!(shows(&paused, Icon::PlaySmall) && !shows(&paused, Icon::PauseSmall));
    let strip = |name| {
        let scene = page(Page::Library, &state(name));
        texts(&scene)[1].clone()
    };
    assert_eq!(strip("playing"), "Mira Vantongeren");
    assert_eq!(strip("not connected"), "No device");
    assert_eq!(strip("connecting"), "Connecting...");
    assert_eq!(strip("no answer"), "No answer");
    assert_eq!(strip("no song chosen"), "27 songs");
    assert!(says(
        &page(Page::Library, &state("no song chosen")),
        "Play all"
    ));
}

#[test]
fn the_player_tells_the_most_important_thing() {
    for (name, title, text) in [
        ("playing", "Playing", "Mira Vantongeren"),
        ("paused", "Paused", "Mira Vantongeren"),
        ("starting", "Loading", "Mira Vantongeren"),
        ("no song chosen", "Player", "27 songs"),
        ("connecting", "Loading", "Connecting..."),
        ("not connected", "Paused", "Not connected"),
        ("no answer", "Paused", "No answer"),
        ("cannot read", "Playing", "Can't read it"),
        ("error", "Playing", "Error -1303"),
        ("new order", "Playing", "Repeat all"),
    ] {
        let scene = page(Page::Player, &state(name));
        assert_eq!(scene.title(), title, "{name}");
        assert!(says(&scene, text), "{text}: {:?}", texts(&scene));
        // The way to the headphones is there when they need attention.
        let helps = actions(&scene).contains(&Action::Open(Page::Headphones));
        let expected = ["connecting", "not connected", "no answer", "error"].contains(&name);
        assert_eq!(helps, expected, "{name}");
    }
    let mut unnamed = state("playing");
    unnamed.song.as_mut().unwrap().title = "";
    assert!(says(&page(Page::Player, &unnamed), "Can't read it"));
}

#[test]
fn everything_about_a_song_is_around_its_cover() {
    use Action::{Add, Next, Open, Order, Previous, Remove, Toggle};
    let (song, time) = (Open(Page::Song), Open(Page::Time));
    let (sound, library) = (Open(Page::Sound), Open(Page::Library));
    let of = |view: &View| actions(&page(Page::Player, view));
    let mut view = state("playing");
    let all = [
        song, // the cover
        Remove(0),
        Order,
        sound,
        song, // title and artist
        time,
        Previous,
        Toggle,
        Next,
        library,
    ];
    assert_eq!(of(&view), all);
    // A song without a cover looks the same to a finger.
    view.cover = None;
    assert_eq!(of(&view), all);
    assert!(shows(&page(Page::Player, &view), Icon::Note));
    // The heart says whether the song is liked, and a tap changes that.
    assert!(shows(&page(Page::Player, &view), Icon::Heart));
    view.playlists[0].holds = false;
    assert_eq!(of(&view)[1], Add(0));
    assert!(shows(&page(Page::Player, &view), Icon::HeartOff));
    // Without a song there is nothing to like and nothing to open.
    let none = of(&state("no song chosen"));
    assert_eq!(none, [Order, sound, time, Previous, Toggle, Next, library]);
}

/// The button at the bottom of the player names the list that plays and leads to it.
#[test]
fn the_player_leads_to_the_list_that_plays() {
    let last = |scene: &Scene| *buttons(scene).last().unwrap();
    let mut view = state("playing");
    for (queue, name, action) in [
        (Source::Local, "Library", Action::Open(Page::Library)),
        (Source::Playlist(0), "Liked", Action::Show(0)),
        (Source::Playlist(1), "List 1", Action::Show(1)),
        (Source::Playlist(2), "List 2", Action::Show(2)),
        (Source::Playlist(3), "List 3", Action::Show(3)),
    ] {
        view.queue = queue;
        let scene = page(Page::Player, &view);
        let (button, leads) = last(&scene);
        assert_eq!(leads, action);
        assert_eq!(on(&scene, button), [name]);
        // Which list is open on another page does not matter.
        view.source = Source::Playlist(2);
        assert_eq!(last(&page(Page::Player, &view)), (button, leads));
    }
}

/// What plays has a rim: the playlist in the library, and the song in every list.
#[test]
fn what_plays_has_a_rim() {
    let rims = |page_: Page, view: &View| -> Vec<Action> {
        let scene = page(page_, view);
        let rims = scene.items().iter().filter_map(|item| match *item {
            Item::Box { action, rim, .. } if rim != 0 => Action::from_code(action),
            _ => None,
        });
        rims.collect()
    };
    let mut view = state("playing");
    let song = Action::Play(view.current.unwrap());
    // All songs play: no playlist has a rim, only the song.
    assert_eq!(rims(Page::Library, &view), [song]);
    for list in 0..4 {
        view.queue = Source::Playlist(list);
        assert_eq!(rims(Page::Library, &view), [Action::Show(list), song]);
    }
    // Also while the music is paused, because Play goes on with it.
    let mut paused = state("paused");
    paused.queue = Source::Playlist(3);
    assert_eq!(rims(Page::Library, &paused), [Action::Show(3), song]);
    // In a playlist it is the song alone, whichever list plays.
    for queue in [Source::Local, Source::Playlist(0)] {
        let mut liked = state("playlist");
        liked.queue = queue;
        let song = Action::Play(liked.current.unwrap());
        assert_eq!(rims(Page::List, &liked), [song]);
    }
    // Nothing has a rim if the song is elsewhere.
    view.current = None;
    view.queue = Source::Local;
    assert_eq!(rims(Page::Library, &view), []);
    assert_eq!(rims(Page::List, &state("long playlist")), []);
    // And nothing on the other pages has one.
    every(|place, page, _, scene| {
        let rim = |item: &Item| matches!(item, Item::Box { rim: 1.., .. });
        let allowed = [Page::Library, Page::List].contains(&page);
        assert!(allowed || !scene.items().iter().any(rim), "{place}");
    });
}

#[test]
fn every_order_has_its_icon() {
    let mut view = state("playing");
    for (order, icon, name) in [
        (Order::InOrder, Icon::InOrder, "In order"),
        (Order::RepeatAll, Icon::RepeatAll, "Repeat all"),
        (Order::RepeatOne, Icon::RepeatOne, "Repeat one"),
        (Order::Shuffle, Icon::Shuffle, "Shuffle"),
    ] {
        (view.order, view.order_is_new, view.list_order) = (order, false, order);
        let scene = page(Page::Player, &view);
        assert!(shows(&scene, icon) && !says(&scene, name));
        view.order_is_new = true;
        assert!(says(&page(Page::Player, &view), name));
        let list = page(Page::Library, &view);
        assert!(shows(&list, icon) && says(&list, name));
    }
}

#[test]
fn a_long_list_comes_in_parts() {
    let songs = LIST_SONGS as u16;
    let mut view = state("500 songs, middle");
    view.source = Source::Playlist(1);
    let scene = page(Page::List, &view);
    let all = actions(&scene);
    let turns = [Action::Turn(240 - songs), Action::Turn(240 + songs)];
    let mut expected = vec![Action::ListOrder];
    expected.extend(turns);
    expected.extend((240..240 + songs).map(Action::Play));
    expected.extend(turns);
    assert_eq!(all, expected);
    assert!(says(&scene, "31/63"));

    // Turning goes back to the first song, with both ways still in sight.
    let before = scene.items().iter().find_map(|item| match *item {
        Item::Box { area, action, .. } if action == turns[0].code() => Some(area),
        _ => None,
    });
    assert!((1..90).contains(&(before.unwrap().y - scene.mark())));

    // At both ends the other button stays, but does nothing.
    let last = page(Page::List, &state("500 songs, end"));
    assert_eq!(actions(&last)[1], Action::Turn(496 - songs));
    assert!(says(&last, "63/63") && shows(&last, Icon::RightOff));
    assert!(!shows(&last, Icon::Right));
    let first = page(Page::List, &state("playing"));
    assert_eq!(actions(&first)[1], Action::Turn(songs));
    assert!(says(&first, "1/4") && shows(&first, Icon::LeftOff));
    assert_eq!(first.items().len(), scene.items().len());
    // A single part has nothing to turn.
    let one = page(Page::List, &state("one song"));
    assert_eq!(actions(&one), [Action::ListOrder, Action::Play(0)]);
    assert!(!says(&one, "1/1"));

    // The current song looks different from the others.
    let cards = scene.items().iter().filter_map(|item| match *item {
        Item::Box { color, action, .. } => match Action::from_code(action)? {
            Action::Play(_) => Some(color),
            _ => None,
        },
        _ => None,
    });
    let cards: Vec<_> = cards.collect();
    assert_eq!(cards.len(), LIST_SONGS);
    let same = |color| cards.iter().filter(|other| **other == color).count();
    assert_eq!((same(cards[1]), same(cards[0])), (1, LIST_SONGS - 1));
}

#[test]
fn a_playlist_says_what_it_is() {
    let liked = page(Page::List, &state("playlist"));
    assert_eq!(liked.title(), "Liked");
    assert!(says(&liked, "5 songs"));
    assert_eq!(actions(&liked).len(), 1 + 5);
    let empty = page(Page::List, &state("empty playlist"));
    assert!(says(&empty, "0 songs"));
    assert!(says(&empty, "Tap the cover of a song, then this list"));
    assert_eq!(actions(&empty), [Action::ListOrder]);
    let nothing = page(Page::List, &state("nothing liked"));
    assert!(says(&nothing, "Tap the heart while a song plays"));
    // Every list shows its own order, also while another one plays.
    let long = page(Page::List, &state("long playlist"));
    assert_eq!(long.title(), "List 1");
    assert!(says(&long, "Shuffle") && !says(&long, "In order"));
}

#[test]
fn the_current_song_goes_into_playlists_and_can_be_deleted() {
    use Action::{Add, Delete, Remove};
    let scene = page(Page::Song, &state("playing"));
    assert_eq!(
        actions(&scene),
        [Remove(0), Add(1), Remove(2), Add(3), Delete]
    );
    assert!(says(&scene, "11.6 MB, 4:51"), "{:?}", texts(&scene));
    let marks = |scene: &Scene| {
        let names = icons(scene).into_iter().map(|(_, name)| name == "on.bin");
        names.collect::<Vec<_>>()
    };
    assert_eq!(marks(&scene), [true, false, true, false]);
    let everywhere = page(Page::Song, &state("in every playlist"));
    assert_eq!(marks(&everywhere), [true; 4]);
    // The second tap says what it does; nothing else moves.
    let again = page(Page::Song, &state("tapped delete"));
    assert!(says(&again, "Tap again") && !says(&again, "Delete song"));
    assert_eq!(again.items().len(), scene.items().len());
    assert_eq!(actions(&page(Page::Song, &state("no song chosen"))), []);
}

/// The device keeps a widget for each item, by its place in the list. Playing
/// must not move the items around.
#[test]
fn items_keep_their_places_while_a_song_plays() {
    let kinds =
        |scene: &Scene| -> Vec<_> { scene.items().iter().map(std::mem::discriminant).collect() };
    let playing = state("playing");
    for number in PAGES {
        let expected = kinds(&page(number, &playing));
        for name in ["starting", "0%", "100%", "over an hour", "error", "paused"] {
            let mut view = state(name);
            view.playback = Playback::Playing;
            if number != Page::Player && number != Page::Library {
                view.notice = None;
            }
            view.volume = view.volume.or(Some(1));
            view.reserve_ms = playing.reserve_ms;
            assert_eq!(kinds(&page(number, &view)), expected, "{number:?}, {name}");
        }
        let without_cover = View {
            cover: None,
            ..playing
        };
        assert_eq!(kinds(&page(number, &without_cover)), expected, "{number:?}");
    }
}

#[test]
fn the_page_of_the_sound_has_all_its_settings() {
    use Action::{Joint, Louder, Open, Quality, Quieter, Reserve};
    let mut view = state("playing");
    let scene = page(Page::Sound, &view);
    assert_eq!(scene.title(), "Audio");
    let expected = [
        Quieter,
        Louder,
        Open(Page::Headphones),
        Quality,
        Joint,
        Reserve,
    ];
    assert_eq!(actions(&scene), expected);
    assert!(says(&scene, "Good (39)") && says(&scene, "50%"));
    for (reserve, text) in [(1_000, "1 s"), (500, "0.5 s"), (0, "0 s")] {
        view.reserve_ms = reserve;
        let scene = page(Page::Sound, &view);
        assert!(says(&scene, text), "{text}");
        // Whoever is about to change it, or has changed it, should read that.
        assert!(says(&scene, "AirPods need 0 s, or they fall silent"));
    }
    view.chinese = true;
    let scene = page(Page::Sound, &view);
    assert_eq!(scene.title(), "音频");
    assert!(says(&scene, "AirPods 请用 0 秒 否则会没有声音"));
    // Switched, but the headphones still play what was agreed before.
    let mut view = state("volume unknown");
    for (joint, used, text) in [
        (true, true, "On"),
        (true, false, "On next time"),
        (false, true, "Off next time"),
        (false, false, "Off"),
    ] {
        (view.joint, view.agreed) = (joint, Some((53, used)));
        let texts = page(Page::Sound, &view);
        for other in ["On", "Off", "On next time", "Off next time"] {
            assert_eq!(says(&texts, other), other == text, "{text}: {other}");
        }
    }
}

#[test]
fn volume_admits_what_it_does_not_know() {
    use Action::{Joint, Open, Quality, Reserve};
    let scene = page(Page::Sound, &state("volume unknown"));
    assert!(says(&scene, "Volume unknown"));
    assert!(says(&scene, "Change it on the headphones"));
    let settings = [Open(Page::Headphones), Quality, Joint, Reserve];
    assert_eq!(actions(&scene), settings);
    assert!(says(
        &page(Page::Sound, &state("not connected")),
        "Not connected"
    ));
    let louder = actions(&page(Page::Sound, &state("0%")));
    assert!(louder.contains(&Action::Louder) && !louder.contains(&Action::Quieter));
    let quieter = actions(&page(Page::Sound, &state("100%")));
    assert!(quieter.contains(&Action::Quieter) && !quieter.contains(&Action::Louder));
}

/// How many of the small boxes of a scale have which color.
fn colors(scene: &Scene, w: i16) -> Vec<u32> {
    let boxes = scene.items().iter().filter_map(|item| match *item {
        Item::Box { area, color, .. } if area.w == w && area.h < 60 => Some(color),
        _ => None,
    });
    boxes.collect()
}

#[test]
fn the_scales_follow_volume_and_time() {
    let mut view = state("playing");
    // 176 pixels on the capsule: ten steps with gaps of 4, and a line every 8.
    let room = WIDTH - 36;
    let (step, all_lines) = ((room + 4) / 10 - 4, usize::from(room as u16 / 8));
    for (percent, steps) in [
        (0, 0),
        (1, 1),
        (10, 1),
        (19, 1),
        (50, 5),
        (99, 9),
        (100, 10),
    ] {
        view.volume = Some(percent);
        let steps_on = colors(&page(Page::Sound, &view), step);
        assert_eq!(steps_on.len(), 10);
        let off = steps_on.iter().filter(|color| **color == 0x423d35).count();
        assert_eq!(10 - off, steps, "{percent}%");
    }
    for (seconds, lines) in [
        (0, 0),
        (1, 1),
        (145, all_lines * 145 / 291),
        (290, all_lines - 1),
        (291, all_lines),
    ] {
        view.position_ms = seconds * 1000;
        let all = colors(&page(Page::Time, &view), 5);
        assert_eq!(all.len(), all_lines);
        let off = all.iter().filter(|color| **color == 0x423d35).count();
        assert_eq!(all_lines - off, lines, "{seconds} s");
    }
}

#[test]
fn the_page_of_the_headphones_offers_what_helps_now() {
    use Action::{Device, Disconnect, PairAgain, Reconnect, Search, StopSearch};
    for (name, expected) in [
        ("playing", vec![Disconnect]),
        ("connecting", vec![Disconnect]),
        ("no songs, no headphones", vec![Search]),
        ("not connected", vec![Reconnect, Search]),
        ("searching, 0 found", vec![StopSearch]),
        ("no answer", vec![Reconnect, PairAgain, Search]),
        (
            "not compatible",
            vec![Reconnect, PairAgain, Search, Device(0x5c3a1f), Device(1)],
        ),
    ] {
        let scene = page(Page::Headphones, &state(name));
        assert_eq!(actions(&scene), expected, "{name}");
        let hint = says(&scene, "Put headphones in pairing mode");
        assert_eq!(hint, expected != [Disconnect], "{name}");
    }
    let scene = page(Page::Headphones, &state("searching, 6 found"));
    assert_eq!(actions(&scene).len(), 7);
}

#[test]
fn time_goes_on_and_ends_when_it_should() {
    use Action::{Back10, Forward10, Sleep, Stop};
    let idle = page(Page::Time, &state("no song chosen"));
    assert_eq!(actions(&idle), [Sleep]);
    let hour = page(Page::Time, &state("over an hour"));
    assert_eq!(actions(&hour), [Back10, Forward10, Sleep, Stop]);
    assert!(says(&hour, "1:02:33") && says(&hour, "28:34 left"));
    let later = page(Page::Time, &state("100%"));
    assert!(says(&later, "90 min") && says(&later, "0:00 left"));
}

#[test]
fn the_info_page_has_all_numbers() {
    let playing = page(Page::Info, &state("volume unknown"));
    // Nothing to set here, only the way out.
    assert_eq!(actions(&playing), [Action::Forget]);
    for text in [
        "1.0.0",
        SOURCE[0],
        SOURCE[1],
        "212 MB",
        "78.9 MB",
        "53 joint",
        "377 / 0 ms",
        "1481 ms",
        "Headphones allow",
        "12",
        "193 ms",
        "Restarts",
        "7",
        "1034 ms",
    ] {
        assert!(says(&playing, text), "{text}");
    }
    let paused = page(Page::Info, &state("paused"));
    assert!(!says(&paused, "Gaps") && !says(&paused, "Storage busy"));
    assert!(says(&paused, "More while music plays"));
    assert!(!says(&playing, "More while music plays"));
    assert!(says(&page(Page::Info, &state("no song chosen")), "--"));
    // Not full yet since the headphones connected: there is no least so far.
    assert!(says(&page(Page::Info, &state("playing")), "1004 / 912 ms"));
    assert!(says(&page(Page::Info, &state("0%")), "87 ms"));
}

#[test]
fn everything_can_be_deleted_with_two_taps() {
    let mut view = state("paused");
    for (forget, text) in [
        (Forget::Offered, "Delete all"),
        (Forget::Asked, "Tap again"),
    ] {
        view.forget = forget;
        let scene = page(Page::Info, &view);
        assert!(says(&scene, text), "{text}");
        assert_eq!(actions(&scene), [Action::Forget]);
    }
    // From then on no page has anything else, whichever is open.
    for (forget, text) in [
        (Forget::Working, "Deleting..."),
        (Forget::Done, "All deleted. You can uninstall BandTune now."),
    ] {
        view.forget = forget;
        for number in PAGES {
            let scene = page(number, &view);
            assert_eq!(texts(&scene), [text]);
            assert_eq!(actions(&scene), []);
        }
    }
}

/// Next to a line's name is what it says.
#[test]
fn the_page_tells_about_the_touch_chip() {
    let mut view = state("playing");
    let lines = |view: &View| {
        let texts = texts(&page(Page::Info, view));
        ["Touches queued", "Touch chip wait"].map(|name| {
            let at = texts.iter().position(|text| text == name).expect(name);
            texts[at + 1].clone()
        })
    };
    (view.touches_held, view.touch_wait_ms) = (3, 2);
    view.touch_waits_ended = 0;
    assert_eq!(lines(&view), ["3", "2 ms"]);
    (view.touch_waits_ended, view.touch_who, view.touch_wait_ms) = (2, b'S', 41);
    assert_eq!(lines(&view), ["3", "41 ms (2S)"]);
    view.touch_guarded = false;
    assert_eq!(lines(&view), ["--", "--"]);
}

#[test]
fn the_radio_and_the_reserve_have_a_line_each() {
    let mut view = state("playing");
    // Without a reserve there is nothing to tell about it.
    let kept = view.reserve_ms;
    view.reserve_ms = 0;
    let without = page(Page::Info, &view);
    assert!(!says(&without, "Kept ready / least") && says(&without, "Radio pause"));
    view.reserve_ms = kept;
    let mut lines = |radio, least| {
        (
            view.radio_pause_ms,
            view.reserve_now_ms,
            view.reserve_lowest_ms,
        ) = (radio, 991, least);
        let texts = texts(&page(Page::Info, &view));
        ["Kept ready / least", "Radio pause"].map(|name| {
            let at = texts.iter().position(|text| text == name).expect(name);
            texts[at + 1].clone()
        })
    };
    assert_eq!(lines(Some(98), Some(76)), ["991 / 76 ms", "98 ms"]);
    // It was never full yet, and the radio chip cannot be asked.
    assert_eq!(lines(None, None), ["991 ms", "--"]);
}

#[test]
fn odd_values_do_no_harm() {
    let long = "很".repeat(400);
    for (name, text) in [("a", "\0"), ("b", ""), ("c", long.as_str())] {
        let mut view = state("searching, 6 found");
        view.version = text;
        view.cover = Some(name);
        view.assets = text;
        (view.position_ms, view.length_ms) = (u32::MAX, 1);
        (view.volume, view.quality) = (Some(255), 0);
        (view.gaps, view.late_ms, view.busy_ms) = (u32::MAX, u32::MAX, u32::MAX);
        (view.reserve_ms, view.reserve_now_ms) = (u32::MAX, u32::MAX);
        (view.reserve_lowest_ms, view.radio_pause_ms) = (Some(u32::MAX), Some(u32::MAX));
        view.restarts = u32::MAX;
        (view.touches_held, view.touch_waits_ended) = (u32::MAX, u32::MAX);
        view.touch_wait_ms = u32::MAX;
        view.allowed = Some(255);
        view.sleep_minutes = Some(u16::MAX);
        view.notice = Some(Notice::Code(i32::MIN));
        (view.song_count, view.first) = (u16::MAX, u16::MAX);
        view.list_count = u16::MAX;
        view.playlists[1].count = u16::MAX;
        view.source = Source::Playlist(u8::MAX);
        (view.song_bytes, view.songs_bytes) = (u32::MAX, u64::MAX);
        view.free_bytes = Some(u64::MAX);
        view.current = Some(u16::MAX);
        for playback in [Playback::Playing, Playback::Stopped] {
            view.playback = playback;
            for headphones in [
                Headphones::Connected(text),
                Headphones::Failed(text),
                Headphones::Away(Some(text)),
            ] {
                view.headphones = headphones;
                for number in PAGES {
                    page(number, &view);
                }
            }
        }
    }
}
