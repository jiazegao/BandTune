//! The player's settings, playlists and headphones, as the phone sees and changes them.
//!
//! The phone never says "the next one", as a tap on the band does, but what it wants to have. So a
//! question that comes twice does no harm, and every answer tells how things are afterwards.

use crate::wire::{
    self, Change, Edit, Headset, HeadsetsMessage, Link, Message, Outcome, Request, Settings, Wish,
};

/// What the player has to offer for this. All of it on the task that gets the messages.
pub trait Remote {
    fn settings(&mut self) -> Result<Settings, Outcome>;
    fn change(&mut self, change: Change) -> Result<(), Outcome>;
    /// Shows the headphones, those that matter most first.
    fn headphones(&mut self, see: &mut dyn FnMut(&Headset)) -> Result<Link, Outcome>;
    /// Only begins it. What comes of it is seen later, in the [`Link`].
    fn wish(&mut self, wish: Wish) -> Result<(), Outcome>;
    /// The keys of the songs in a playlist, in its order.
    fn playlist(&mut self, list: u8) -> Result<&[u64], Outcome>;
    fn edit(&mut self, list: u8, edit: Edit) -> Result<(), Outcome>;
}

/// The answer to a request, which was read from the message `to`. None: it is not about these
/// things.
pub fn answer<P: Remote>(
    player: &mut P,
    to: &[u8],
    request: &Request,
    pace: u8,
) -> Option<Message> {
    let answer = match *request {
        Request::Settings => settings(player, to, pace),
        Request::Change(change) => player
            .change(change)
            .and_then(|()| settings(player, to, pace)),
        Request::Headphones => headphones(player, to, pace),
        Request::Wish(wish) => player
            .wish(wish)
            .and_then(|()| headphones(player, to, pace)),
        Request::Playlist { list, from } => playlist(player, to, pace, list, from),
        Request::Edit { list, edit } => player
            .edit(list, edit)
            .and_then(|()| playlist(player, to, pace, list, 0)),
        _ => return None,
    };
    Some(answer.unwrap_or_else(|outcome| wire::answer(to, pace, outcome, 0)))
}

fn settings<P: Remote>(player: &mut P, to: &[u8], pace: u8) -> Result<Message, Outcome> {
    let now = player.settings()?;
    Ok(wire::settings(to, pace, &now))
}

fn headphones<P: Remote>(player: &mut P, to: &[u8], pace: u8) -> Result<Message, Outcome> {
    let mut message = HeadsetsMessage::new(to, pace);
    let link = player.headphones(&mut |headset| {
        message.add(headset);
    })?;
    Ok(message.finish(&link))
}

fn playlist<P: Remote>(
    player: &mut P,
    to: &[u8],
    pace: u8,
    list: u8,
    from: u16,
) -> Result<Message, Outcome> {
    let keys = player.playlist(list)?;
    Ok(wire::playlist(to, pace, list, keys, from))
}
