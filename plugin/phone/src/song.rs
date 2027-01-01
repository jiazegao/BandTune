//! Makes a song for the band from an MP3 file,
//! except that nothing is converted: a file of another kind is refused.

use band_upload::wire::{BLOCK, Plan, RECORD};

use crate::cover::{Cover, Picture};
use crate::{mp3, tags};

/// Bytes for a title or an artist in the record, with the zero at the end.
const TEXT: usize = 96;

pub struct Song {
    pub title: String,
    pub artist: String,
    pub length_ms: u32,
    pub plan: Plan,
    /// What goes over to the band, see `band_upload::wire`.
    pub stream: Vec<u8>,
}

/// Why a file cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unusable {
    /// It could not be opened at all.
    Unreadable,
    Empty,
    NotMp3,
    /// An MP3 file, but not with 44.1 kHz and two channels.
    OtherKind(mp3::Kind),
    /// Frames of several kinds in one file.
    Mixed,
    TooShort,
    /// So much of the promised length is there, in milliseconds.
    CutOff {
        there: u32,
        promised: u32,
    },
}

/// `name` is the file's name; it helps where the tags say nothing. `decode` turns a
/// picture file into pixels, or gives up.
pub fn prepare(
    name: &str,
    file: &[u8],
    decode: impl FnOnce(&[u8]) -> Option<Picture>,
) -> Result<Song, Unusable> {
    if file.is_empty() {
        return Err(Unusable::Empty);
    }
    let (frames, promised) = mp3::frames(file);
    let Some(first) = frames.first() else {
        return Err(Unusable::NotMp3);
    };
    if frames.iter().any(|frame| frame.kind != first.kind) {
        return Err(Unusable::Mixed);
    }
    if first.kind != mp3::WANTED {
        return Err(Unusable::OtherKind(first.kind));
    }
    let millis = |frames: u64| (frames * mp3::SAMPLES * 1000 + 22_050) / 44_100;
    let (there, promised) = (millis(frames.len() as u64), millis(promised));
    if there < 1000 {
        return Err(Unusable::TooShort);
    }
    if promised.saturating_sub(there) > (promised / 20).max(3000) {
        let short = |ms: u64| u32::try_from(ms).unwrap_or(u32::MAX);
        return Err(Unusable::CutOff {
            there: short(there),
            promised: short(promised),
        });
    }

    let tags = tags::read(file);
    let (title, artist) = names(name, &tags);
    let cover = tags
        .picture
        .as_deref()
        .and_then(decode)
        .and_then(|p| Cover::new(&p));
    let music: usize = frames.iter().map(|frame| frame.len).sum();
    let plan = Plan {
        cover: cover.as_ref().map_or(0, |cover| cover.file.len() as u32),
        music: u32::try_from(music).map_err(|_| Unusable::NotMp3)?,
    };
    let length_ms = there as u32;
    let mut stream = Vec::with_capacity(plan.total() as usize);
    stream.extend(plan.music.to_le_bytes());
    stream.extend(length_ms.to_le_bytes());
    stream.extend(1u16.to_le_bytes()); // the band puts its own number there
    stream.extend(u16::from(cover.is_some()).to_le_bytes());
    stream.extend(cover.as_ref().map_or(0, |cover| cover.tint).to_le_bytes());
    stream.extend([0; 16]);
    stream.extend(field(&title));
    stream.extend(field(&artist));
    stream.extend([0; 32]);
    mp3::seek_points(&frames)
        .iter()
        .for_each(|point| stream.extend(point.to_le_bytes()));
    debug_assert_eq!(stream.len(), RECORD);
    stream.resize(BLOCK, 0);
    if let Some(cover) = cover {
        stream.extend(cover.file);
        stream.resize(plan.music_at() as usize, 0);
    }
    for frame in &frames {
        stream.extend(&file[frame.at..frame.at + frame.len]);
    }
    Ok(Song {
        title,
        artist,
        length_ms,
        plan,
        stream,
    })
}

/// One line of ordinary text.
fn clean(text: &str) -> String {
    let text: String = text
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                c
            }
        })
        .collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Title and artist, from the tags or else from the file's name.
fn names(name: &str, tags: &tags::Tags) -> (String, String) {
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    };
    let stem = if stem.contains(' ') {
        stem.to_owned()
    } else {
        stem.replace('_', " ")
    };
    let stem = without_number(&stem);
    let (by, called) = match split_at_dash(stem) {
        Some((left, right)) if !clean(left).is_empty() && !clean(right).is_empty() => {
            (clean(left), clean(right))
        }
        _ => (String::new(), clean(stem)),
    };
    let (title, artist) = (
        clean(tags.title.as_deref().unwrap_or_default()),
        clean(tags.artist.as_deref().unwrap_or_default()),
    );
    let same = title.to_lowercase() == called.to_lowercase();
    let artist = match artist.is_empty() {
        true if title.is_empty() || same => by,
        _ => artist,
    };
    let title = [title, called, name.to_owned()]
        .into_iter()
        .find(|title| !title.is_empty());
    (title.unwrap_or_else(|| "?".into()), artist)
}

/// Without the number of the track, as in "01. Title" or "3 - Title".
fn without_number(stem: &str) -> &str {
    let text = stem.trim_start();
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let rest = text[digits..].trim_start();
    let after = rest.strip_prefix(['.', ')', '-']).unwrap_or_default();
    let title = after.trim_start();
    if (1..=3).contains(&digits) && title.len() < after.len() && !title.is_empty() {
        title
    } else {
        stem
    }
}

/// At the first dash with spaces around it.
fn split_at_dash(stem: &str) -> Option<(&str, &str)> {
    stem.char_indices().find_map(|(at, c)| {
        let (left, right) = (&stem[..at], &stem[at + c.len_utf8()..]);
        let dash = matches!(c, '-' | '\u{2013}' | '\u{2014}');
        (dash && left.ends_with(char::is_whitespace) && right.starts_with(char::is_whitespace))
            .then_some((left, right))
    })
}

/// As much of the text as fits. An accent or a joined sign is not torn from its letter.
fn field(text: &str) -> [u8; TEXT] {
    let joins = |c: char| {
        matches!(
            c,
            '\u{300}'..='\u{36F}' | '\u{200D}' | '\u{FE0E}' | '\u{FE0F}'
        )
    };
    let mut end = text.len();
    while end >= TEXT || !text.is_char_boundary(end) || {
        let torn = text[end..].chars().next().is_some_and(joins);
        torn || end < text.len() && text[..end].ends_with('\u{200D}')
    } {
        end -= 1;
    }
    let mut field = [0; TEXT];
    let text = text[..end].trim_end();
    field[..text.len()].copy_from_slice(text.as_bytes());
    field
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_tags_or_the_file() {
        let tags = |title: &str, artist: &str| tags::Tags {
            title: (!title.is_empty()).then(|| title.into()),
            artist: (!artist.is_empty()).then(|| artist.into()),
            picture: None,
        };
        for (file, title, artist, want) in [
            ("x.mp3", "Tides", "Mara Lind", ("Tides", "Mara Lind")),
            ("Mara Lind - Tides.mp3", "", "", ("Tides", "Mara Lind")),
            ("Mara Lind - Tides.mp3", "tides", "", ("tides", "Mara Lind")),
            ("Mara Lind - Tides.mp3", "Other", "", ("Other", "")),
            ("Mara Lind - Tides.mp3", "", "Someone", ("Tides", "Someone")),
            ("01. Mara_Lind – Tides.mp3", "", "", ("Tides", "Mara_Lind")),
            ("03 - Tides.mp3", "", "", ("Tides", "")),
            ("Slow_Tide.mp3", "", "", ("Slow Tide", "")),
            ("1999.mp3", "", "", ("1999", "")),
            ("99-steps.mp3", "", "", ("99-steps", "")),
            ("7 .mp3", "", "", ("7", "")),
            (".mp3", "", "", (".mp3", "")),
            ("", "", "", ("?", "")),
            ("a - b - c.mp3", "", "", ("b - c", "a")),
            ("x.mp3", "Two\nlines\t here", "", ("Two lines here", "")),
        ] {
            let found = names(file, &tags(title, artist));
            assert_eq!((found.0.as_str(), found.1.as_str()), want, "{file} {title}");
        }
    }

    #[test]
    fn texts_are_cut_between_characters() {
        let text = |field: [u8; TEXT]| {
            let end = field
                .iter()
                .position(|byte| *byte == 0)
                .expect("a zero at the end");
            String::from_utf8(field[..end].to_vec()).expect("whole characters")
        };
        assert_eq!(text(field("Tides")), "Tides");
        assert_eq!(text(field(&"x".repeat(95))), "x".repeat(95));
        assert_eq!(text(field(&"x".repeat(96))), "x".repeat(95));
        assert_eq!(text(field(&"字".repeat(40))), "字".repeat(31));
        // An accent that does not fit any more takes its letter with it.
        let accent = format!("{}e\u{301}", "x".repeat(93));
        assert_eq!(text(field(&accent)), "x".repeat(93));
        let family = format!("{}👨\u{200D}👩", "x".repeat(88));
        assert_eq!(text(field(&family)), "x".repeat(88));
        assert_eq!(text(field("")), "");
    }
}
