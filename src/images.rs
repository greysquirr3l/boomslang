//! Pictures in a conversation, made small enough to draw.
//!
//! Teams keeps a pasted picture as hosted content on the message and
//! links to it from the body. The bytes come down whole, so they are
//! shrunk once, here; drawing the message afterwards is a matter of
//! reading a few pixels out of the result.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use sha2::Digest;

use crate::error::{Error, Result};

/// The longest side a thumbnail keeps, in pixels.
const MAX_SIDE: u32 = 240;

/// How many pictures are kept at once.
const MAX_PICTURES: usize = 48;

/// A picture, shrunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumb {
    width: usize,
    height: usize,
    /// The pixels, four bytes each: red, green, blue, alpha.
    pixels: Vec<u8>,
}

impl Thumb {
    /// Its width in pixels.
    pub const fn width(&self) -> usize {
        self.width
    }

    /// Its height in pixels.
    pub const fn height(&self) -> usize {
        self.height
    }

    /// A thumbnail of one colour, for the tests that need a picture
    /// without the bytes of a real one.
    #[cfg(test)]
    pub fn solid(width: usize, height: usize, colour: [u8; 4]) -> Self {
        let mut pixels = Vec::with_capacity(width * height * 4);
        for _ in 0..width * height {
            pixels.extend_from_slice(&colour);
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// One pixel's colour, as red, green, blue and alpha.
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let x = x.min(self.width.saturating_sub(1));
        let y = y.min(self.height.saturating_sub(1));
        let at = (y * self.width + x) * 4;
        self.pixels
            .get(at..at + 4)
            .and_then(|slice| slice.try_into().ok())
            .unwrap_or([0, 0, 0, 0])
    }
}

/// Read a picture and shrink it to something a message can carry.
pub fn decode(bytes: &[u8]) -> Result<Thumb> {
    let picture = ::image::load_from_memory(bytes).map_err(|err| Error::Api {
        code: "image".to_string(),
        message: format!("could not read the picture: {err}"),
        status: 0,
    })?;
    let rgba = picture.to_rgba8();
    let (width, height) = (rgba.width(), rgba.height());
    if width == 0 || height == 0 {
        return Err(Error::Api {
            code: "image".to_string(),
            message: "the picture has no pixels".to_string(),
            status: 0,
        });
    }
    let (w, h) = fit(width, height);
    let pixels = if (w, h) == (width, height) {
        rgba.into_raw()
    } else {
        ::image::imageops::resize(&rgba, w, h, ::image::imageops::FilterType::Triangle).into_raw()
    };
    Ok(Thumb {
        width: usize::try_from(w).unwrap_or(0),
        height: usize::try_from(h).unwrap_or(0),
        pixels,
    })
}

/// The size a picture is shrunk to: the same shape, no longer than
/// [`MAX_SIDE`] on its longer side.
fn fit(width: u32, height: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= MAX_SIDE {
        return (width, height);
    }
    let side = u64::from(MAX_SIDE);
    let scaled = |value: u32| {
        u32::try_from(u64::from(value) * side / u64::from(longest))
            .unwrap_or(MAX_SIDE)
            .max(1)
    };
    (scaled(width), scaled(height))
}

/// How many rows a picture wants, at `cols` columns wide.
///
/// A terminal cell is about twice as tall as it is wide, so a picture
/// that is `cols` wide and `rows` tall on screen covers `cols` by
/// `2 * rows` squares. The rows that keep the shape are therefore
/// `cols * height / (2 * width)`.
pub fn rows_for(thumb: &Thumb, cols: usize) -> usize {
    let cols = cols.max(1);
    let width = thumb.width().max(1);
    ((cols * thumb.height()) / (2 * width)).max(1)
}

/// A picture drawn on a grid of cells: each cell holds the two pixels
/// it covers, the upper one first.
pub fn cells(thumb: &Thumb, cols: usize, rows: usize) -> Vec<Vec<([u8; 4], [u8; 4])>> {
    let cols = cols.max(1);
    let rows = rows.max(1);
    (0..rows)
        .map(|row| {
            let top = row * thumb.height() / rows;
            let bottom = ((row + 1) * thumb.height() / rows)
                .saturating_sub(1)
                .max(top);
            (0..cols)
                .map(|col| {
                    let x = col * thumb.width() / cols;
                    (thumb.pixel(x, top), thumb.pixel(x, bottom))
                })
                .collect()
        })
        .collect()
}

/// How pictures are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pictures {
    /// As coloured blocks, with a link to the picture itself.
    Both,
    /// As coloured blocks.
    Blocks,
    /// As a link to the picture.
    Link,
}

impl Pictures {
    /// What the setting says, if it says anything.
    #[must_use]
    pub fn parse(setting: &str) -> Option<Self> {
        match setting {
            "auto" | "both" => Some(Self::Both),
            "blocks" => Some(Self::Blocks),
            "link" => Some(Self::Link),
            _ => None,
        }
    }
}

/// A picture, ready to be drawn.
#[derive(Debug, Clone)]
pub struct Picture {
    /// The picture, shrunk for the block drawing.
    pub thumb: Thumb,
    /// A link to the picture on disk, so the picture itself can be seen.
    pub link: Option<String>,
}

/// Where pictures are kept, so that a link can point at one.
pub fn picture_dir() -> Option<PathBuf> {
    dirs::cache_dir().map(|dir| dir.join("boomslang").join("pictures"))
}

/// The name a picture is kept under: a digest of where it came from,
/// and the kind of picture it is.
pub fn file_name(url: &str, bytes: &[u8]) -> String {
    let digest = sha2::Sha256::digest(url.as_bytes());
    let mut name = String::new();
    for byte in digest {
        let _ = write!(name, "{byte:02x}");
    }
    let kind = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "png"
    } else {
        "jpg"
    };
    format!("{name}.{kind}")
}

/// Keep a picture on disk, and say where it is.
pub fn save_picture(dir: &Path, name: &str, bytes: &[u8]) -> Option<String> {
    std::fs::create_dir_all(dir).ok()?;
    let path = dir.join(name);
    std::fs::write(&path, bytes).ok()?;
    Some(format!("file://{}", path.display()))
}

/// The pictures already fetched, oldest first.
#[derive(Debug, Clone, Default)]
pub struct Cache {
    pictures: Vec<(String, Picture)>,
}

impl Cache {
    /// The picture at `url`, if it has arrived.
    pub fn get(&self, url: &str) -> Option<&Thumb> {
        self.picture(url).map(|picture| &picture.thumb)
    }

    /// The whole picture at `url`, if it has arrived.
    pub fn picture(&self, url: &str) -> Option<&Picture> {
        self.pictures
            .iter()
            .find(|(key, _)| key == url)
            .map(|(_, picture)| picture)
    }

    /// Keep a picture, dropping the oldest when there are too many.
    pub fn put(&mut self, url: &str, thumb: Thumb, link: Option<String>) {
        self.pictures.retain(|(key, _)| key != url);
        self.pictures.push((url.to_string(), Picture { thumb, link }));
        while self.pictures.len() > MAX_PICTURES {
            self.pictures.remove(0);
        }
    }

    /// How many pictures are kept.
    pub const fn len(&self) -> usize {
        self.pictures.len()
    }

    /// Whether there are none.
    pub const fn is_empty(&self) -> bool {
        self.pictures.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thumb(width: usize, height: usize) -> Thumb {
        let mut pixels = Vec::with_capacity(width * height * 4);
        for i in 0..width * height {
            pixels.push(u8::try_from(i % 256).unwrap_or(0));
            pixels.push(200);
            pixels.push(100);
            pixels.push(255);
        }
        Thumb {
            width,
            height,
            pixels,
        }
    }

    #[test]
    fn a_picture_is_shrunk_to_its_longest_side() {
        assert_eq!(fit(100, 50), (100, 50));
        assert_eq!(fit(480, 240), (240, 120));
        assert_eq!(fit(10, 1000), (2, 240));
    }

    #[test]
    fn rows_keep_the_shape_of_the_picture() {
        // A picture twice as wide as it is tall takes half as many rows
        // as columns, because a cell is twice as tall as it is wide.
        let wide = thumb(40, 20);
        assert_eq!(rows_for(&wide, 40), 10);
        let square = thumb(20, 20);
        assert_eq!(rows_for(&square, 20), 10);
        assert_eq!(rows_for(&square, 1), 1);
    }

    #[test]
    fn cells_hold_two_pixels_each() {
        const EMPTY: ([u8; 4], [u8; 4]) = ([0; 4], [0; 4]);
        static EMPTY_ROW: Vec<([u8; 4], [u8; 4])> = Vec::new();
        let picture = thumb(4, 2);
        let grid = cells(&picture, 2, 1);
        assert_eq!(grid.len(), 1);
        let row = grid.first().unwrap_or(&EMPTY_ROW);
        assert_eq!(row.len(), 2);
        let first = row.first().unwrap_or(&EMPTY);
        let second = row.get(1).unwrap_or(&EMPTY);
        // The first cell covers the left half, top to bottom.
        assert_eq!(first.0, picture.pixel(0, 0));
        assert_eq!(first.1, picture.pixel(0, 1));
        // The second covers the right half.
        assert_eq!(second.0, picture.pixel(2, 0));
    }

    #[test]
    fn a_picture_outside_the_grid_is_still_readable() {
        let picture = thumb(2, 2);
        assert_eq!(picture.pixel(99, 99), picture.pixel(1, 1));
    }

    #[test]
    fn the_cache_keeps_the_newest_pictures() {
        let mut cache = Cache::default();
        assert!(cache.is_empty());
        for i in 0..(MAX_PICTURES + 4) {
            cache.put(&format!("{i}"), thumb(2, 2), None);
        }
        assert_eq!(cache.len(), MAX_PICTURES);
        assert!(cache.get("0").is_none());
        assert!(cache.get(&format!("{}", MAX_PICTURES + 3)).is_some());
    }

    #[test]
    fn a_picture_that_is_not_an_image_is_an_error() {
        let result = decode(b"not a picture at all");
        assert!(
            matches!(
                &result,
                Err(Error::Api {
                    code: _,
                    message: _,
                    status: _
                })
            ),
            "{result:?}"
        );
    }
}