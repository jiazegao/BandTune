//! The next seconds of the music, kept in memory.
//!
//! The band's storage lets one task in at a time. That one can be held up for a
//! second while the screen draws, and everybody else waits with it. Whoever sends
//! the music must never wait: so the song is read ahead whenever the storage is
//! free, and after its end the song that comes next.
//!
//! All of this belongs to one task. Nothing here waits for anything.

/// What the reserve needs from the band.
pub trait Storage {
    /// Whether a file can be read now without waiting for another task.
    fn free(&mut self) -> bool;
    /// Fills the buffer from its start. Answers how many bytes there were, 0 at the
    /// end of the file, or an error below 0.
    fn read(&mut self, file: i32, to: &mut [u8]) -> i32;
    fn close(&mut self, file: i32);
}

/// What [`Reserve::take`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    Bytes(usize),
    /// There is more in the file, but it has not been read yet.
    Later,
    /// The song is over.
    End,
    /// The file could not be read any further.
    Error(i32),
}

/// One reading. Small, as the band's file system hands out small pieces from
/// memory of its own.
const PIECE: usize = 512;

/// A song in the reserve.
#[derive(Clone, Copy)]
struct Part<S> {
    song: S,
    /// Open as long as there is more to read.
    file: Option<i32>,
    /// Where its bytes end, once the file is closed.
    end: u32,
    /// 0 if it was read to its end.
    error: i32,
}

/// `S` tells the songs apart; the reserve only hands it back.
pub struct Reserve<S> {
    /// A ring. Its length is a power of two.
    room: &'static mut [u8],
    /// Bytes that were ever read and taken; they wrap around.
    read: u32,
    taken: u32,
    now: Option<Part<S>>,
    /// Begins where `now` ends.
    next: Option<Part<S>>,
    /// Files that nobody needs any more, until the storage is free.
    unneeded: [Option<i32>; 4],
    /// It is filled in one go and then left alone until a quarter is gone. That
    /// lets the storage rest in between.
    filling: bool,
}

impl<S: Copy> Default for Reserve<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Copy> Reserve<S> {
    pub const fn new() -> Self {
        Self {
            room: &mut [],
            read: 0,
            taken: 0,
            now: None,
            next: None,
            unneeded: [None; 4],
            filling: false,
        }
    }

    /// Gives it memory, once. The length has to be a power of two of at least
    /// 4096 bytes; anything else is refused.
    pub fn give(&mut self, room: &'static mut [u8]) -> bool {
        let good = room.len().is_power_of_two() && room.len() >= 8 * PIECE;
        if good && self.room.is_empty() {
            self.room = room;
        }
        good
    }

    pub fn size(&self) -> usize {
        self.room.len()
    }

    /// Bytes of the current song that lie ready.
    pub fn ready(&self) -> usize {
        self.now.map_or(0, |now| self.left(&now))
    }

    fn left(&self, now: &Part<S>) -> usize {
        let until = if now.file.is_some() {
            self.read
        } else {
            now.end
        };
        until.wrapping_sub(self.taken) as usize
    }

    /// Whether the song goes on, but nothing of it lies ready.
    pub fn waits(&self) -> bool {
        self.ready() == 0 && self.now.is_some_and(|now| now.file.is_some())
    }

    /// The song that [`Reserve::take`] takes from.
    pub fn song(&self) -> Option<S> {
        self.now.map(|now| now.song)
    }

    /// The song that was read ahead behind it.
    pub fn next(&self) -> Option<S> {
        self.next.map(|next| next.song)
    }

    /// Drops everything and begins with this file, from where it stands. It was just
    /// opened, so the storage is free.
    pub fn open(&mut self, storage: &mut impl Storage, song: S, file: i32) {
        self.clear();
        self.close(storage);
        self.now = Some(Part {
            song,
            file: Some(file),
            end: 0,
            error: 0,
        });
        self.filling = true;
    }

    /// Whether the current song is in memory to its end, and nothing after it yet.
    pub fn wants_next(&self) -> bool {
        self.next.is_none()
            && self
                .now
                .is_some_and(|now| now.file.is_none() && now.error == 0)
    }

    /// The song after the current one. Ask [`Reserve::wants_next`] first.
    pub fn then(&mut self, storage: &mut impl Storage, song: S, file: i32) {
        self.forget_next();
        self.close(storage);
        self.next = Some(Part {
            song,
            file: Some(file),
            end: 0,
            error: 0,
        });
        self.filling = true;
    }

    /// Something else comes next.
    pub fn forget_next(&mut self) {
        if let Some(next) = self.next.take() {
            self.leave(next.file);
            // The current song ended before it began.
            self.read = self.now.map_or(self.taken, |now| now.end);
        }
    }

    /// Whether the song that was read ahead goes on, but has less than this ready.
    pub fn next_is_short_of(&self, enough: usize) -> bool {
        let ready = |now: Part<S>| self.read.wrapping_sub(now.end) as usize;
        self.next.is_some_and(|next| next.file.is_some()) && self.now.map_or(0, ready) < enough
    }

    /// Goes on with the song that was read ahead, whatever is left of the current one.
    pub fn go_on(&mut self) -> Option<S> {
        let next = self.next.take()?;
        if let Some(now) = self.now {
            self.taken = now.end;
        }
        self.now = Some(next);
        Some(next.song)
    }

    /// Drops everything. The files stay open until [`Reserve::close`].
    pub fn clear(&mut self) {
        self.forget_next();
        if let Some(now) = self.now.take() {
            self.leave(now.file);
        }
        self.taken = self.read;
        self.filling = false;
    }

    fn leave(&mut self, file: Option<i32>) {
        if file.is_some()
            && let Some(place) = self.unneeded.iter_mut().find(|place| place.is_none())
        {
            *place = file;
        }
    }

    /// Closes what nobody needs any more; the storage has to be free.
    pub fn close(&mut self, storage: &mut impl Storage) {
        for place in &mut self.unneeded {
            if let Some(file) = place.take() {
                storage.close(file);
            }
        }
    }

    /// Whether files wait for [`Reserve::close`].
    pub fn has_unneeded(&self) -> bool {
        self.unneeded.iter().any(Option::is_some)
    }

    /// Whether any file is open.
    pub fn has_files(&self) -> bool {
        let open = |part: &Option<Part<S>>| part.is_some_and(|part| part.file.is_some());
        open(&self.now) || open(&self.next) || self.has_unneeded()
    }

    /// The next bytes of the current song.
    pub fn take(&mut self, to: &mut [u8]) -> Taken {
        let Some(now) = self.now else {
            return Taken::End;
        };
        let count = self.left(&now).min(to.len());
        if count == 0 && !to.is_empty() {
            return match now {
                Part { file: Some(_), .. } => Taken::Later,
                Part { error: 0, .. } => Taken::End,
                Part { error, .. } => Taken::Error(error),
            };
        }
        let from = self.place(self.taken);
        let first = count.min(self.room.len() - from);
        to[..first].copy_from_slice(&self.room[from..from + first]);
        to[first..count].copy_from_slice(&self.room[..count - first]);
        self.taken = self.taken.wrapping_add(count as u32);
        Taken::Bytes(count)
    }

    fn place(&self, position: u32) -> usize {
        position as usize & (self.room.len() - 1)
    }

    /// Reads on, about `limit` bytes at most, as long as the storage is free.
    /// Answers how many bytes there were.
    pub fn fill(&mut self, storage: &mut impl Storage, limit: usize) -> usize {
        if self.has_unneeded() && storage.free() {
            self.close(storage);
        }
        self.read_on(storage, limit, false)
    }

    /// Reads until `enough` bytes of the current song lie ready: the first `least` of them
    /// even if that means waiting, the others as long as the storage is free. For right
    /// after [`Reserve::open`].
    pub fn fill_at_once(&mut self, storage: &mut impl Storage, least: usize, enough: usize) {
        while self.ready() < enough && self.now.is_some_and(|now| now.file.is_some()) {
            let wait = self.ready() < least;
            if self.read_on(storage, PIECE, wait) == 0 {
                return; // The end, an error, or a busy storage; `take` tells.
            }
        }
    }

    fn read_on(&mut self, storage: &mut impl Storage, limit: usize, wait: bool) -> usize {
        let size = self.room.len();
        let mut got = 0;
        while got < limit {
            let free = size - self.read.wrapping_sub(self.taken) as usize;
            if free < PIECE {
                self.filling = false;
            } else if free >= size / 4 {
                self.filling = true;
            }
            let part = match (&mut self.now, &mut self.next) {
                (Some(now), _) if now.file.is_some() => now,
                (_, Some(next)) if next.file.is_some() => next,
                _ => break,
            };
            let Some(file) = part.file else { break };
            if !self.filling || !(wait || storage.free()) {
                break;
            }
            let at = self.read as usize & (size - 1);
            let count = PIECE.min(size - at);
            let there = storage.read(file, &mut self.room[at..at + count]);
            if let Ok(bytes @ 1..) = usize::try_from(there) {
                self.read = self.read.wrapping_add(bytes.min(count) as u32);
                got += bytes.min(count);
            } else {
                // Somebody may have got the storage right after this reading, so the
                // file is closed another time.
                (part.file, part.end, part.error) = (None, self.read, there);
                self.leave(Some(file));
                break;
            }
        }
        got
    }
}
