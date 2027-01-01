//! What the phone sees and changes, apart from the songs: settings, playlists and headphones.
//!
//! On the UI task like everything around it, also while the screen is off. If nobody has opened
//! the app since the band started, the first question starts the player, as opening it would.

use band_upload::wire::{
    self, Change, Connection, Edit, Headset, Link, Outcome, Settings, Status, Trouble, Wish,
};
use canopus_bluetooth_audio_core::{Address, DeviceName, avrcp::MAX_VOLUME};

use super::*;

/// The band is asked anew for its paired headphones after this time: it takes a while to answer,
/// and somebody can pair or unpair some elsewhere.
const PAIRED_FOR_MS: u32 = 10_000;

// Both sides mean the same by these numbers.
const _: () = {
    let mut at = 0;
    while at < 3 {
        assert!(rate::LEVELS[at] == wire::QUALITIES[at]);
        assert!(rate::RESERVES[at] == wire::RESERVES[at] as u32);
        at += 1;
    }
    let mut volume = 0;
    while volume <= MAX_VOLUME {
        assert!(wire::percent(volume) as u32 == absolute_to_percent(volume));
        volume += 1;
    }
    assert!(MAX_VOLUME == wire::LOUDEST && PLAYLISTS == wire::PLAYLISTS);
    assert!(band_player_core::lists::LISTED == wire::LISTED as usize);
};

/// The player with its songs, playlists and settings, started now if need be.
fn ready() -> Result<&'static mut Ui, Outcome> {
    let ui = ui();
    if !matches!(ui.forgetting, Forgetting::No | Forgetting::Asked(_)) {
        return Err(Trouble::Leaving.into());
    }
    if !super::super::resident() || ui.refused != 0 {
        if !start(ui) {
            return Err(trouble(ui.refused).into());
        }
        look_for_songs(ui, false);
    }
    bluetooth::sign_up_again();
    if !ui.told {
        tell_player(ui);
    }
    if ui.told {
        Ok(ui)
    } else {
        Err(Trouble::Busy.into())
    }
}

/// A look at the player. The page keeps its own, because a tap is about what the page shows.
fn look_now() -> Result<Snapshot, Outcome> {
    let looked = with_core_within(TAP, |core| (look(core), unsaved(core)));
    let (now, unsaved) = looked.ok_or(Trouble::Busy)?;
    save_headphones(unsaved);
    Ok(now)
}

pub fn settings() -> Result<Settings, Outcome> {
    let _held = pages::hold();
    let ui = ready()?;
    ask_band(ui);
    let now = look_now()?;
    Ok(Settings {
        volume: transport::headphone_volume(),
        quality: rate::level(),
        joint: rate::joint(),
        reserve: rate::reserve_ms() as u16,
        sleep: now.sleep.map_or(0, |minutes| minutes.clamp(1, 90) as u8),
        orders: now.orders.map(|order| order as u8),
        agreed: now.agreed,
        queue: now.source.number(),
        plays: now.state == State::Playing,
        song: now.key,
        edition: ui.edition,
        link: link(&now),
    })
}

fn link(now: &Snapshot) -> Link {
    Link {
        connection: match now.connection {
            _ if !now.bluetooth_on => Connection::Off,
            ConnectionState::Disconnected => Connection::Away,
            ConnectionState::Failed => Connection::Failed,
            ConnectionState::Ready | ConnectionState::Disconnecting => Connection::Connected,
            _ => Connection::Connecting,
        },
        searching: now.searching,
        trouble: trouble(now.error),
    }
}

pub fn change(change: Change) -> Result<(), Outcome> {
    let _held = pages::hold();
    let ui = ready()?;
    let busy = Trouble::Busy;
    match change {
        Change::Volume(volume) => {
            let known = transport::headphone_volume().is_some();
            if !known || transport::request_volume(volume).is_err() {
                return Err(Trouble::NoHeadphones.into());
            }
        }
        Change::Quality(level) => rate::set_level(level),
        Change::Joint(on) => set_joint(on),
        Change::Reserve(ms) => {
            rate::set_reserve(ms.into());
            audio_stream::forget_reserve();
        }
        Change::Order { list, order } => {
            let list = Source::from_number(list).unwrap_or_default();
            let order = Order::from_number(order).unwrap_or_default();
            with_core_within(TAP, |core| core.playback.set_order(list, order)).ok_or(busy)?;
        }
        Change::Sleep(minutes) => {
            let now = now_ms();
            with_core_within(TAP, |core| core.playback.player.set_sleep(minutes, now))
                .ok_or(busy)?;
        }
    }
    save(ui);
    pages::refresh();
    Ok(())
}

pub fn playlist(list: u8) -> Result<&'static [u64], Outcome> {
    let _held = pages::hold();
    Ok(ready()?.playlists.keys(list))
}

pub fn edit(list: u8, edit: Edit) -> Result<(), Outcome> {
    let _held = pages::hold();
    let ui = ready()?;
    let playlists = &mut ui.playlists;
    let (mut changed, mut full) = (false, false);
    match edit {
        Edit::Remove(keys) => {
            for key in keys.iter() {
                changed |= playlists.remove(list, key);
            }
        }
        Edit::Add(keys) => {
            for key in keys.iter() {
                let added = playlists.add(list, key);
                changed |= added;
                full |= !added && !playlists.holds(list, key);
            }
        }
        Edit::Move { key, to } => changed = playlists.place(list, key, to),
    }
    let count = playlists.keys(list).len() as u32;
    if changed {
        let saved = save_lists(ui);
        read_lists_again(ui);
        tell_player(ui);
        pages::refresh();
        if !saved {
            return Err(Outcome::new(Status::Storage, ERRNO_EIO.unsigned_abs()));
        }
    }
    if full {
        return Err(Outcome::new(Status::Full, count));
    }
    Ok(())
}

/// The headphones of the last answer from the band's Bluetooth service.
pub struct Paired {
    headphones: [Option<Peer>; bluetooth::MOST_PAIRED],
    asked_ms: Option<u32>,
}

impl Paired {
    pub const EMPTY: Self = Self {
        headphones: [None; bluetooth::MOST_PAIRED],
        asked_ms: None,
    };

    /// Those that are connected now belong to them, whenever the band was asked.
    fn read(&mut self, connected: Option<Address>) {
        let time = now_ms();
        let knows = |address| self.find(address).is_some();
        let fresh = self
            .asked_ms
            .is_some_and(|asked| time.wrapping_sub(asked) < PAIRED_FOR_MS);
        if fresh && connected.is_none_or(knows) || !bluetooth::adapter_is_on() {
            return;
        }
        if let Ok(headphones) = bluetooth::paired_headphones() {
            (self.headphones, self.asked_ms) = (headphones, Some(time));
        }
    }

    fn find(&self, address: Address) -> Option<Peer> {
        let mut all = self.headphones.iter().flatten();
        all.find(|peer| peer.address == address).copied()
    }
}

/// Headphones that a search has found.
#[derive(Clone, Copy, Default)]
struct Found {
    address: Address,
    name: DeviceName,
    signal: i8,
}

pub fn headphones(see: &mut dyn FnMut(&Headset)) -> Result<Link, Outcome> {
    let _held = pages::hold();
    let ui = ready()?;
    ask_band(ui);
    let now = look_now()?;
    let mut found = [Found::default(); MAX_DEVICES];
    let peers = with_core_within(TAP, |core| {
        let model = &core.controller.model;
        for (to, device) in found.iter_mut().zip(model.devices.entries()) {
            *to = Found {
                address: device.address,
                name: device.name,
                signal: device.rssi.clamp(i8::MIN.into(), 0) as i8,
            };
        }
        let idle = matches!(
            model.connection,
            ConnectionState::Disconnected | ConnectionState::Failed
        );
        let called = model.selected.filter(|_| !idle);
        (model.connected.or(called), model.remembered)
    });
    let (active, last) = peers.ok_or(Trouble::Busy)?;
    let connected = active.filter(|_| now.connection == ConnectionState::Ready);
    ui.paired.read(connected.map(|peer| peer.address));

    let is = |peer: Option<Peer>, address| peer.is_some_and(|peer| peer.address == address);
    // Nobody is connected without being paired. As long as the band could not be asked, the last
    // ones are still its own.
    let own = |address| {
        ui.paired.find(address).is_some()
            || is(connected, address)
            || ui.paired.asked_ms.is_none() && is(last, address)
    };
    let mut show = |address: Address, name: &DeviceName| {
        let near = found.iter().find(|one| one.address == address);
        see(&Headset {
            address: address.0,
            paired: own(address),
            last: is(last, address),
            active: is(active, address),
            signal: near.map_or(0, |one| one.signal),
            name: name.as_str(),
        });
    };
    // Those in use first, then those that Play calls, then the others that the band knows.
    let mut shown = [Address::ZERO; 2 + bluetooth::MOST_PAIRED];
    let known = [active, last].into_iter().chain(ui.paired.headphones);
    for (at, peer) in known.flatten().enumerate() {
        if !shown.contains(&peer.address) {
            shown[at] = peer.address;
            show(peer.address, &peer.name);
        }
    }
    for one in &found {
        if !one.address.is_zero() && !shown.contains(&one.address) {
            show(one.address, &one.name);
        }
    }
    Ok(link(&now))
}

pub fn wish(wish: Wish) -> Result<(), Outcome> {
    let _held = pages::hold();
    let ui = ready()?;
    // Whoever asks for something new has seen the last error.
    with_core_within(TAP, |core| core.playback.error = 0);
    runtime().last_error.store(0, Ordering::Release);
    // If one of these does not work, the link says why.
    let heard = match wish {
        Wish::Search => with_core_within(TAP, |core| core.controller.start_scan().is_ok()),
        Wish::StopSearch => with_core_within(TAP, |core| core.controller.stop_scan().is_ok()),
        Wish::Connect(address) => {
            let address = Address(address);
            let paired = ui.paired.find(address);
            with_core_within(TAP, |core| {
                let model = &core.controller.model;
                let mut devices = model.devices.entries().iter();
                let found = devices.position(|device| device.address == address);
                let last = model.remembered.filter(|peer| peer.address == address);
                match (paired.or(last), found) {
                    (Some(peer), _) => core.controller.call(peer).is_ok(),
                    (None, Some(index)) => core.controller.select(index).is_ok(),
                    (None, None) => false,
                }
            })
        }
        Wish::Disconnect => with_core_within(TAP, hang_up),
        Wish::PairAgain => with_core_within(TAP, |core| core.controller.pair_again().is_ok()),
        Wish::Forget(address) => return unpair(ui, Address(address)),
    };
    pages::refresh();
    heard.map(drop).ok_or(Trouble::Busy.into())
}

/// The band is not paired with these headphones any more, and the player does not know them. If
/// Play would have called them, it calls those of the pairing before.
fn unpair(ui: &mut Ui, address: Address) -> Result<(), Outcome> {
    ui.paired.read(None);
    let others = ui.paired.headphones.iter().flatten();
    let next = others.copied().find(|peer| peer.address != address);
    let forgotten = with_core_within(TAP, |core| {
        let done = core.controller.forget(address, next);
        if done {
            volume_store::drop_unsaved(address.0);
        }
        done
    });
    if forgotten != Some(true) {
        return Err(Trouble::Busy.into());
    }
    bluetooth::forget(address.0);
    // The band takes a moment for it, so it is not asked right away.
    for peer in &mut ui.paired.headphones {
        *peer = peer.filter(|peer| peer.address != address);
    }
    volume_store::remove(address.0);
    match with_core_within(TAP, |core| core.controller.model.remembered) {
        Some(None) => peer_store::clear(),
        Some(last) => save_headphones((last, None)),
        None => {}
    }
    pages::refresh();
    Ok(())
}
