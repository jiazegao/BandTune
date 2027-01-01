//! Title, artist and picture from the tags of an MP3 file: ID3v2 at its beginning, and
//! ID3v1 at its end.

use std::borrow::Cow;

use crate::mp3;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    /// A picture file as it is, JPEG or PNG in general.
    pub picture: Option<Vec<u8>>,
}

pub fn read(file: &[u8]) -> Tags {
    let mut found = Found::default();
    if let Some(len) = mp3::tag_len(file, 0) {
        found.read(&file[..len.min(file.len())]);
    }
    let mut tags = Tags {
        title: found.title,
        artist: found.artist.or(found.album_artist),
        picture: found.picture.map(|(_, picture)| picture),
    };
    if let Some(old) = file.last_chunk::<128>()
        && old.starts_with(b"TAG")
    {
        tags.title = tags.title.or_else(|| text(LATIN, &old[3..33]));
        tags.artist = tags.artist.or_else(|| text(LATIN, &old[33..63]));
    }
    tags
}

#[derive(Default)]
struct Found {
    title: Option<String>,
    artist: Option<String>,
    album_artist: Option<String>,
    /// Whether it is the front cover, and the picture.
    picture: Option<(bool, Vec<u8>)>,
}

impl Found {
    fn read(&mut self, tag: &[u8]) {
        let (version, flags) = (tag[3], tag[5]);
        if !(2..=4).contains(&version) {
            return;
        }
        // Up to version 2.3 the tag is protected as a whole, later each frame is.
        let protected = flags & 0x80 != 0;
        let body = unprotect(&tag[10..], protected && version < 4);
        let mut rest = &body[..];
        if version > 2
            && flags & 0x40 != 0
            && let Some(size) = rest.first_chunk().map(|size| u32::from_be_bytes(*size))
        {
            let size = if version == 4 {
                seven_bits(size)
            } else {
                size as usize + 4
            };
            rest = rest.get(size..).unwrap_or_default();
        }
        let head = if version == 2 { 6 } else { 10 };
        while rest.len() > head && rest[0].is_ascii_alphanumeric() {
            let (id, flags) = match version {
                2 => (&rest[..3], 0),
                _ => (&rest[..4], rest[9]),
            };
            let Some(body) = rest.get(head..head + frame_len(rest, version)) else {
                return;
            };
            self.frame(id, body, version, flags, protected);
            rest = &rest[head + body.len()..];
        }
    }

    fn frame(&mut self, id: &[u8], body: &[u8], version: u8, flags: u8, protected: bool) {
        let (packed, group, length) = match version {
            3 => (0xC0, 0x20, 0),
            _ => (0x0C, 0x40, 0x01),
        };
        if flags & packed != 0 {
            return; // Compressed or encrypted; nobody does that.
        }
        let extra = usize::from(flags & group != 0) + if flags & length != 0 { 4 } else { 0 };
        let body = body.get(extra..).unwrap_or_default();
        let body = unprotect(body, version == 4 && (protected || flags & 2 != 0));
        let words = |body: &[u8]| text(*body.first()?, &body[1..]);
        match id {
            b"TIT2" | b"TT2" => self.title = self.title.take().or_else(|| words(&body)),
            b"TPE1" | b"TP1" => self.artist = self.artist.take().or_else(|| words(&body)),
            b"TPE2" | b"TP2" => {
                self.album_artist = self.album_artist.take().or_else(|| words(&body));
            }
            b"APIC" | b"PIC" => {
                let known = self.picture.as_ref().map(|(front, _)| *front);
                if let Some((front, picture)) = picture(&body, id == b"PIC")
                    && (known.is_none() || known == Some(false) && front)
                {
                    self.picture = Some((front, picture.to_vec()));
                }
            }
            _ => {}
        }
    }
}

fn seven_bits(size: u32) -> usize {
    size.to_be_bytes()
        .iter()
        .fold(0, |size, byte| size << 7 | usize::from(byte & 127))
}

/// The length of the frame at the beginning of `rest`, without its head.
fn frame_len(rest: &[u8], version: u8) -> usize {
    if version == 2 {
        return u32::from_be_bytes([0, rest[3], rest[4], rest[5]]) as usize;
    }
    let size = u32::from_be_bytes([rest[4], rest[5], rest[6], rest[7]]);
    if version == 3 {
        return size as usize;
    }
    // Some programs write version 2.4 with sizes as in 2.3. What follows the frame
    // shows which one it is.
    let fits = |len: usize| match rest.get(10 + len..) {
        Some(next) => next
            .first()
            .is_none_or(|byte| *byte == 0 || byte.is_ascii_uppercase()),
        None => false,
    };
    let len = seven_bits(size);
    if !fits(len) && fits(size as usize) {
        size as usize
    } else {
        len
    }
}

/// Takes out the zeros that keep a tag from looking like sound.
fn unprotect(bytes: &[u8], protected: bool) -> Cow<'_, [u8]> {
    if !protected {
        return Cow::Borrowed(bytes);
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut last = 0;
    for byte in bytes {
        if !(last == 0xFF && *byte == 0) {
            out.push(*byte);
        }
        last = *byte;
    }
    Cow::Owned(out)
}

/// Whether it is the front cover, and the file.
fn picture(body: &[u8], old: bool) -> Option<(bool, &[u8])> {
    let (encoding, rest) = body.split_first()?;
    let rest = if old {
        rest.get(3..)?
    } else {
        &rest[rest.iter().position(|byte| *byte == 0)? + 1..]
    };
    let (kind, rest) = rest.split_first()?;
    // Then a description in the given encoding.
    let end = if matches!(encoding, 1 | 2) {
        2 * rest.chunks_exact(2).position(|pair| pair == [0, 0])? + 2
    } else {
        rest.iter().position(|byte| *byte == 0)? + 1
    };
    let file = &rest[end..];
    (!file.is_empty()).then_some((*kind == 3, file))
}

const LATIN: u8 = 0;

/// The words of a text field; several of them are joined with commas.
fn text(encoding: u8, bytes: &[u8]) -> Option<String> {
    let wide = |of: fn([u8; 2]) -> u16, bytes: &[u8]| {
        let units: Vec<_> = bytes
            .chunks_exact(2)
            .map(|pair| of([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    };
    let text = match (encoding, bytes) {
        (1, [0xFE, 0xFF, rest @ ..]) | (2, rest) => wide(u16::from_be_bytes, rest),
        (1, [0xFF, 0xFE, rest @ ..]) | (1, rest) => wide(u16::from_le_bytes, rest),
        (LATIN, _) if bytes.is_ascii() || std::str::from_utf8(bytes).is_err() => {
            if looks_chinese(bytes) {
                return None; // The file's name is more likely to be readable.
            }
            bytes.iter().copied().map(char::from).collect()
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    let words: Vec<_> = text
        .split('\0')
        .map(|word| word.trim_start_matches('\u{FEFF}').trim())
        .filter(|word| !word.is_empty())
        .collect();
    (!words.is_empty()).then(|| words.join(", "))
}

/// Chinese in the encoding GBK that a program has marked as Western European.
fn looks_chinese(bytes: &[u8]) -> bool {
    let (mut rest, mut pairs, mut most) = (bytes, 0, 0);
    while let Some((first, more)) = rest.split_first() {
        rest = match (first, more) {
            (0 | b' '..=b'~', _) => {
                pairs = 0;
                more
            }
            (0xA1..=0xA3 | 0xB0..=0xF7, [0xA1..=0xFE, more @ ..]) => {
                pairs = if *first >= 0xB0 { pairs + 1 } else { 0 };
                more
            }
            _ => return false,
        };
        most = most.max(pairs);
    }
    most >= 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame4(id: &[u8], flags: u8, body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend((body.len() as u32).to_be_bytes()); // under 128 it is the same either way
        out.extend([0, flags]);
        out.extend(body);
        out
    }

    fn tag(version: u8, flags: u8, frames: &[Vec<u8>]) -> Vec<u8> {
        let body: Vec<u8> = frames.concat();
        let size = body.len() as u32 + 20;
        let mut out = vec![b'I', b'D', b'3', version, 0, flags];
        out.extend([21, 14, 7, 0].map(|shift| (size >> shift & 127) as u8));
        out.extend(body);
        out.resize(out.len() + 20, 0); // room that programs leave
        out
    }

    #[test]
    fn texts_in_every_encoding() {
        let utf16 = |text: &str| {
            text.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        };
        for (bytes, want) in [
            (b"\0Caf\xE9\0".to_vec(), "Café"),
            ([b"\x01\xFF\xFE".to_vec(), utf16("夜曲")].concat(), "夜曲"),
            (b"\x02\0A\0B\0\0".to_vec(), "AB"),
            ("\u{3}Beyoncé".into(), "Beyoncé"),
            ("\0Beyoncé".into(), "Beyoncé"),
            (b"\x03One\0Two\0".to_vec(), "One, Two"),
        ] {
            for version in [3, 4] {
                let tag = tag(version, 0, &[frame4(b"TIT2", 0, &bytes)]);
                assert_eq!(read(&tag).title.as_deref(), Some(want), "{bytes:?}");
            }
        }
        // "告白气球" in GBK, marked as Western European
        let chinese = b"\0\xB8\xE6\xB0\xD7\xC6\xF8\xC7\xF2";
        assert_eq!(read(&tag(3, 0, &[frame4(b"TIT2", 0, chinese)])).title, None);
    }

    #[test]
    fn artists_and_pictures_have_an_order() {
        let picture = |kind: u8, file: &[u8]| {
            frame4(
                b"APIC",
                0,
                &[b"\0image/jpeg\0", &[kind][..], b"text\0", file].concat(),
            )
        };
        let frames = [
            frame4(b"TPE2", 0, b"\0Album artist"),
            picture(0, b"other"),
            picture(3, b"front"),
            picture(3, b"second front"),
            frame4(b"TPE1", 0, b"\0Artist"),
        ];
        let tags = read(&tag(3, 0, &frames));
        assert_eq!(tags.artist.as_deref(), Some("Artist"));
        assert_eq!(tags.picture.as_deref(), Some(&b"front"[..]));
        assert_eq!(
            read(&tag(3, 0, &frames[..2])).artist.as_deref(),
            Some("Album artist")
        );
        assert_eq!(
            read(&tag(3, 0, &frames[..2])).picture.as_deref(),
            Some(&b"other"[..])
        );
    }

    #[test]
    fn protected_frames_are_restored() {
        let body = b"\0image/png\0\x03\0\xFF\0\xD8\xFF\0\0\x01";
        let want = Some(&b"\xFF\xD8\xFF\0\x01"[..]);
        let mut frame = frame4(b"APIC", 0, body);
        frame[7] -= 2; // version 2.3 counts the restored bytes
        assert_eq!(read(&tag(3, 0x80, &[frame])).picture.as_deref(), want);
        assert_eq!(
            read(&tag(4, 0, &[frame4(b"APIC", 2, body)]))
                .picture
                .as_deref(),
            want
        );
        let long = [&[0, 0, 0, 5][..], body].concat();
        assert_eq!(
            read(&tag(4, 0, &[frame4(b"APIC", 3, &long)]))
                .picture
                .as_deref(),
            want
        );
    }

    #[test]
    fn sizes_as_in_version_3_are_noticed() {
        let long = [&b"\0"[..], &[b'x'; 299]].concat();
        let tag = tag(
            4,
            0,
            &[frame4(b"TPE1", 0, &long), frame4(b"TIT2", 0, b"\0Title")],
        );
        assert_eq!(read(&tag).title.as_deref(), Some("Title"));
        assert_eq!(read(&tag).artist.unwrap().len(), 299);
    }

    #[test]
    fn the_old_tag_fills_gaps() {
        let mut file = tag(3, 0, &[frame4(b"TIT2", 0, b"\0New title")]);
        file.resize(file.len() + 128, 0);
        let at = file.len() - 128;
        file[at..at + 12].copy_from_slice(b"TAGOld title");
        file[at + 33..at + 43].copy_from_slice(b"Old artist");
        let tags = read(&file);
        assert_eq!(tags.title.as_deref(), Some("New title"));
        assert_eq!(tags.artist.as_deref(), Some("Old artist"));
    }

    #[test]
    fn broken_tags_do_no_harm() {
        let picture = frame4(b"APIC", 0, b"\x01image/jpeg\0\x03a\0b\0\0\0rest");
        let good = tag(4, 0x40, &[picture, frame4(b"TIT2", 3, b"\0\0\0\x01\x03x")]);
        for at in 0..good.len() {
            read(&good[..at]);
            for value in [0, 1, 0x7F, 0x80, 0xFF] {
                let mut bad = good.clone();
                bad[at] = value;
                read(&bad);
            }
        }
    }
}
