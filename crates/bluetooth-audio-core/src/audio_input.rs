//! The music between its file and the decoder: a ring of bytes, and how far the song has come.

use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};

/// Nothing is opened.
pub const STATE_CLOSED: u32 = 0;
/// Opened; the first bytes may come.
pub const STATE_READY: u32 = 1;
/// The stream may take from it, but has too little.
pub const STATE_BUFFERING: u32 = 2;
pub const STATE_PLAYING: u32 = 3;
/// The file has come to its end, and what is here is the rest.
pub const STATE_DRAINING: u32 = 4;
pub const STATE_STOPPED: u32 = 5;
pub const STATE_ERROR: u32 = 6;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputError {
    Busy,
    Invalid,
    /// Not open, or nothing more is wanted.
    Pipe,
    Again,
    Io,
}

impl InputError {
    pub const fn errno(self) -> i32 {
        match self {
            Self::Busy => -16,
            Self::Invalid => -22,
            Self::Pipe => -32,
            Self::Again => -11,
            Self::Io => -5,
        }
    }
}

/// A ring of bytes without a lock, for one writer and one reader.
pub struct InputRing<const N: usize> {
    bytes: UnsafeCell<[u8; N]>,
    head: AtomicU32,
    tail: AtomicU32,
}

// SAFETY: only the writer changes free places and only the reader takes from the others.
// Release and Acquire hand the contents over.
unsafe impl<const N: usize> Sync for InputRing<N> {}

impl<const N: usize> InputRing<N> {
    pub const fn new() -> Self {
        assert!(N > 0 && N.is_power_of_two() && N <= u32::MAX as usize);
        Self {
            bytes: UnsafeCell::new([0; N]),
            head: AtomicU32::new(0),
            tail: AtomicU32::new(0),
        }
    }

    pub fn used(&self) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let tail = self.tail.load(Ordering::Acquire);
        head.wrapping_sub(tail).min(N as u32) as usize
    }

    pub fn free(&self) -> usize {
        N - self.used()
    }

    pub fn write(&self, input: &[u8]) -> usize {
        let tail = self.tail.load(Ordering::Acquire);
        let head = self.head.load(Ordering::Relaxed);
        let free = N - head.wrapping_sub(tail).min(N as u32) as usize;
        let count = input.len().min(free);
        let mask = N - 1;
        for (offset, byte) in input[..count].iter().copied().enumerate() {
            let index = (head as usize + offset) & mask;
            // SAFETY: the producer owns all slots from head up to tail+N.
            unsafe { (*self.bytes.get())[index] = byte };
        }
        if self
            .head
            .compare_exchange(
                head,
                head.wrapping_add(count as u32),
                Ordering::Release,
                Ordering::Relaxed,
            )
            .is_err()
        {
            return 0;
        }
        count
    }

    pub fn read(&self, output: &mut [u8]) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let tail = self.tail.load(Ordering::Relaxed);
        let count = output
            .len()
            .min(head.wrapping_sub(tail).min(N as u32) as usize);
        let mask = N - 1;
        for (offset, byte) in output[..count].iter_mut().enumerate() {
            let index = (tail as usize + offset) & mask;
            // SAFETY: the consumer owns all published slots before head.
            *byte = unsafe { (*self.bytes.get())[index] };
        }
        if self
            .tail
            .compare_exchange(
                tail,
                tail.wrapping_add(count as u32),
                Ordering::Release,
                Ordering::Relaxed,
            )
            .is_err()
        {
            return 0;
        }
        count
    }

    /// Discards all published bytes and invalidates an in-flight producer or
    /// consumer commit. Advancing both monotonic cursors by one capacity keeps
    /// their physical ring indices unchanged while making stale CAS commits
    /// fail instead of resurrecting data from the previous session.
    pub fn reset(&self) {
        let head = self
            .head
            .fetch_add(N as u32, Ordering::AcqRel)
            .wrapping_add(N as u32);
        self.tail.store(head, Ordering::Release);
    }
}

impl<const N: usize> Default for InputRing<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// One song at a time. Whatever belongs to an earlier one is told apart by its generation.
pub struct AudioInput<const N: usize> {
    pub ring: InputRing<N>,
    opened: AtomicBool,
    state: AtomicU32,
    generation: AtomicU32,
}

impl<const N: usize> AudioInput<N> {
    pub const fn new() -> Self {
        Self {
            ring: InputRing::new(),
            opened: AtomicBool::new(false),
            state: AtomicU32::new(STATE_CLOSED),
            generation: AtomicU32::new(1),
        }
    }

    /// Makes one in memory from the heap, without a copy of the ring on the caller's stack.
    ///
    /// # Safety
    ///
    /// `destination` must be aligned and writable, and must not hold a live value.
    pub unsafe fn initialize_at(destination: *mut Self) {
        // All zeros are a valid ring, a valid number and "false". Only the generation begins
        // with another value.
        unsafe {
            destination
                .cast::<u8>()
                .write_bytes(0, core::mem::size_of::<Self>());
            core::ptr::addr_of_mut!((*destination).generation).write(AtomicU32::new(1));
        }
    }

    /// For a new song.
    pub fn open(&self) -> Result<(), InputError> {
        self.opened
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| InputError::Busy)?;
        self.begin_anew(STATE_READY);
        Ok(())
    }

    pub fn close(&self) {
        self.begin_anew(STATE_CLOSED);
        self.opened.store(false, Ordering::Release);
    }

    /// Enough is there for the stream to begin.
    pub fn start(&self) -> Result<(), InputError> {
        if self.state() != STATE_READY {
            return Err(InputError::Invalid);
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.state.store(STATE_BUFFERING, Ordering::Release);
        Ok(())
    }

    /// Nothing more will be written.
    pub fn drain(&self) -> Result<(), InputError> {
        if !matches!(self.state(), STATE_BUFFERING | STATE_PLAYING) {
            return Err(InputError::Invalid);
        }
        self.state.store(STATE_DRAINING, Ordering::Release);
        Ok(())
    }

    /// Answers how much of it found room.
    pub fn write(&self, input: &[u8]) -> Result<usize, InputError> {
        let generation = self.generation();
        match self.state() {
            STATE_CLOSED | STATE_DRAINING => return Err(InputError::Pipe),
            STATE_ERROR => return Err(InputError::Io),
            _ => {}
        }
        let count = self.ring.write(input);
        if self.generation() != generation {
            self.ring.reset();
            return Err(InputError::Pipe);
        }
        if count == 0 && !input.is_empty() {
            return Err(InputError::Again);
        }
        Ok(count)
    }

    pub fn state(&self) -> u32 {
        self.state.load(Ordering::Acquire)
    }

    pub fn generation(&self) -> u32 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn consume(&self, output: &mut [u8]) -> usize {
        self.ring.read(output)
    }

    pub fn mark_playing(&self, generation: u32) {
        if self.generation() == generation && self.state() != STATE_DRAINING {
            self.state.store(STATE_PLAYING, Ordering::Release);
        }
    }

    pub fn mark_underrun(&self, generation: u32) {
        if self.generation() == generation && self.state() != STATE_DRAINING {
            self.state.store(STATE_BUFFERING, Ordering::Release);
        }
    }

    /// The last of it has been decoded.
    pub fn mark_drained(&self, generation: u32) {
        if self.generation() == generation
            && self.state() == STATE_DRAINING
            && self.ring.used() == 0
        {
            self.state.store(STATE_STOPPED, Ordering::Release);
        }
    }

    pub fn fail(&self, generation: u32) {
        if self.generation() == generation {
            self.state.store(STATE_ERROR, Ordering::Release);
        }
    }

    fn begin_anew(&self, state: u32) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.ring.reset();
        self.state.store(state, Ordering::Release);
    }
}

impl<const N: usize> Default for AudioInput<N> {
    fn default() -> Self {
        Self::new()
    }
}
