//! Finds the frames of an MP3 file.

/// What a frame says about its sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    /// MPEG version 1, as opposed to 2 and 2.5.
    pub first: bool,
    pub layer: u8,
    pub hertz: u32,
    pub channels: u8,
}

/// The only kind the player on the band takes.
pub const WANTED: Kind = Kind {
    first: true,
    layer: 3,
    hertz: 44_100,
    channels: 2,
};
/// Samples in each frame of that kind, for each ear.
pub const SAMPLES: u64 = 1152;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub kind: Kind,
    pub at: usize,
    pub len: usize,
}

const KBITS: [[u16; 14]; 5] = [
    [
        32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
    ],
    [
        32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
    ],
    [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ],
    [
        32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
    ],
    [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

/// What the four bytes at `at` announce. None if no frame begins there.
fn header(file: &[u8], at: usize) -> Option<Frame> {
    let [sync, second, third, fourth] = *file.get(at..)?.first_chunk()?;
    if sync != 0xFF || second < 0xE0 {
        return None;
    }
    let (version, layer) = (second >> 3 & 3, 4 - (second >> 1 & 3));
    let (kbits, rate, padding) = (third >> 4, third >> 2 & 3, usize::from(third >> 1 & 1));
    if version == 1 || layer == 4 || kbits == 0 || kbits == 15 || rate == 3 {
        return None;
    }
    let first = version == 3;
    let slower = match version {
        3 => 0,
        2 => 1,
        _ => 2,
    };
    let hertz = [44_100, 48_000, 32_000][usize::from(rate)] >> slower;
    let table = match (first, layer) {
        (true, layer) => usize::from(layer) - 1,
        (false, 1) => 3,
        (false, _) => 4,
    };
    let bits = usize::from(KBITS[table][usize::from(kbits) - 1]) * 1000;
    let len = match (first, layer) {
        (_, 1) => (12 * bits / hertz as usize + padding) * 4,
        (false, 3) => 72 * bits / hertz as usize + padding,
        _ => 144 * bits / hertz as usize + padding,
    };
    let channels = if fourth >> 6 == 3 { 1 } else { 2 };
    Some(Frame {
        kind: Kind {
            first,
            layer,
            hertz,
            channels,
        },
        at,
        len,
    })
}

/// Some encoders begin with a silent frame that only describes the file. None if this
/// is an ordinary one, else how many frames it promises (0: it does not say).
fn described(file: &[u8], at: usize) -> Option<u64> {
    let number = |at: usize| {
        file.get(at..)
            .and_then(|rest| rest.first_chunk())
            .map_or(0, |b| u32::from_be_bytes(*b))
    };
    [36, 38, 21, 23, 13, 15].into_iter().find_map(|offset| {
        let at = at + offset;
        match file.get(at..at + 4)? {
            b"Xing" | b"Info" if file.get(at + 7)? & 1 != 0 => Some(number(at + 8).into()),
            b"Xing" | b"Info" => Some(0),
            b"VBRI" => Some(number(at + 14).into()),
            _ => None,
        }
    })
}

/// Bytes of an ID3v2 tag at `at`, with its header.
pub fn tag_len(file: &[u8], at: usize) -> Option<usize> {
    let head: &[u8; 10] = file.get(at..)?.first_chunk()?;
    if !head.starts_with(b"ID3") || head[6..].iter().any(|byte| *byte > 127) {
        return None;
    }
    let size = head[6..]
        .iter()
        .fold(0, |size, byte| size << 7 | usize::from(*byte));
    let footer = if head[5] & 0x10 != 0 { 10 } else { 0 };
    Some(10 + size + footer)
}

/// All frames with sound in them, without tags and describing frames, and how many
/// there should be (0: unknown).
pub fn frames(file: &[u8]) -> (Vec<Frame>, u64) {
    let (mut found, mut promised) = (Vec::new(), 0);
    let (mut at, mut after, mut last) = (0, 0, None);
    while at < file.len() {
        if let Some(len) = tag_len(file, at) {
            let end = at + len;
            // A tag with a wrong size: go on searching inside.
            at = if header(file, end).is_some() {
                end
            } else {
                at + 10
            };
            continue;
        }
        if let Some(frame) = header(file, at)
            && at + frame.len <= file.len()
        {
            let end = at + frame.len;
            let second = header(file, end).filter(|second| second.kind == frame.kind);
            let third = second.and_then(|second| header(file, end + second.len));
            let rest = &file[end..];
            let over = rest.first().is_none_or(|byte| *byte == 0)
                || [&b"TAG"[..], b"ID3", b"APETAGEX", b"LYRICSBEGIN"]
                    .iter()
                    .any(|word| rest.starts_with(word));
            // Right behind a frame of the same kind, one more frame or the end of the
            // sound is proof enough. Anywhere else it takes two more.
            if last == Some(frame.kind) && at == after && (second.is_some() || over)
                || third.is_some_and(|third| third.kind == frame.kind)
            {
                (last, after) = (Some(frame.kind), end);
                match described(file, at) {
                    Some(frames) => promised += frames,
                    None => found.push(frame),
                }
                at = end;
                continue;
            }
        }
        let next = file[at + 1..].iter().position(|byte| *byte == 0xFF);
        at = next.map_or(file.len(), |next| at + 1 + next);
    }
    (found, promised)
}

/// 64 places in the music: the first frame that starts at or after i/64 of the length.
/// If a very short song has none, its last frame.
pub fn seek_points(frames: &[Frame]) -> [u32; 64] {
    let mut points = [0; 64];
    let mut starts = Vec::with_capacity(frames.len());
    let mut at = 0;
    for frame in frames {
        starts.push(at);
        at += frame.len as u32;
    }
    for (point, to) in points.iter_mut().enumerate() {
        let frame = (point * frames.len())
            .div_ceil(64)
            .min(frames.len().saturating_sub(1));
        *to = starts.get(frame).copied().unwrap_or(0);
    }
    points
}
