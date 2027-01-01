//! Reads the picture inside a song: JPEG or PNG. Anything else, and anything damaged, is no
//! picture; the song goes without a cover then.

use std::io::Cursor;

use crate::cover::{Picture, SIDE};

/// More is no cover but a trap, and the plugin's memory is limited.
const MOST_PIXELS: usize = 5000 * 5000;

pub fn read(file: &[u8]) -> Option<Picture> {
    if file.starts_with(&[0xFF, 0xD8]) {
        jpeg(file)
    } else if file.starts_with(b"\x89PNG") {
        png(file)
    } else {
        None
    }
}

fn jpeg(file: &[u8]) -> Option<Picture> {
    use jpeg_decoder::{Decoder, PixelFormat};
    let mut decoder = Decoder::new(file);
    decoder.read_info().ok()?;
    let info = decoder.info()?;
    let (width, height) = (usize::from(info.width), usize::from(info.height));
    if width * height > MOST_PIXELS {
        return None;
    }
    // The decoder can leave out details that a small cover does not show. That saves most of
    // the time and memory. Twice the size of the cover is plenty.
    let enough = |side: u16| {
        let least = u32::from(info.width.min(info.height)).max(1);
        (u32::from(side) * 2 * SIDE as u32)
            .div_ceil(least)
            .min(u32::from(side)) as u16
    };
    decoder
        .scale(enough(info.width), enough(info.height))
        .ok()?;
    let pixels = decoder.decode().ok()?;
    let info = decoder.info()?;
    let rgba = match info.pixel_format {
        PixelFormat::L8 => pixels.iter().flat_map(|v| [*v, *v, *v, 255]).collect(),
        PixelFormat::L16 => pixels
            .chunks_exact(2)
            .flat_map(|v| [v[1], v[1], v[1], 255])
            .collect(),
        PixelFormat::RGB24 => pixels
            .chunks_exact(3)
            .flat_map(|v| [v[0], v[1], v[2], 255])
            .collect(),
        PixelFormat::CMYK32 => {
            let mix = |color: u8, black: u8| (u16::from(color) * u16::from(black) / 255) as u8;
            pixels
                .chunks_exact(4)
                .flat_map(|v| [mix(v[0], v[3]), mix(v[1], v[3]), mix(v[2], v[3]), 255])
                .collect()
        }
    };
    Some(Picture {
        width: info.width.into(),
        height: info.height.into(),
        rgba,
    })
}

fn png(file: &[u8]) -> Option<Picture> {
    use png::{ColorType, Decoder, Transformations};
    let mut decoder = Decoder::new(Cursor::new(file));
    decoder.set_transformations(Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = (reader.info().width as usize, reader.info().height as usize);
    if width.checked_mul(height)? > MOST_PIXELS {
        return None;
    }
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    pixels.truncate(frame.buffer_size());
    let rgba = match frame.color_type {
        ColorType::Rgba => pixels,
        ColorType::Rgb => pixels
            .chunks_exact(3)
            .flat_map(|v| [v[0], v[1], v[2], 255])
            .collect(),
        ColorType::GrayscaleAlpha => pixels
            .chunks_exact(2)
            .flat_map(|v| [v[0], v[0], v[0], v[1]])
            .collect(),
        ColorType::Grayscale => pixels.iter().flat_map(|v| [*v, *v, *v, 255]).collect(),
        ColorType::Indexed => return None,
    };
    Some(Picture {
        width,
        height,
        rgba,
    })
}
