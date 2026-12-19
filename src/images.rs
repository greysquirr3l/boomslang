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
    /// The average colour of the pixels in `x_from..x_to` by
    /// `y_from..y_to`, as red, green, blue and alpha.
    ///
    /// Colours are weighted by how opaque each pixel is, so a clear
    /// pixel does not drag the colour of its neighbours towards black.
    pub fn average(&self, x_from: usize, x_to: usize, y_from: usize, y_to: usize) -> [u8; 4] {
        let (mut r, mut g, mut b, mut a, mut count) = (0_u64, 0_u64, 0_u64, 0_u64, 0_u64);
        for y in y_from..y_to.max(y_from + 1) {
            for x in x_from..x_to.max(x_from + 1) {
                let [pr, pg, pb, pa] = self.pixel(x, y);
                let weight = u64::from(pa);
                r += u64::from(pr) * weight;
                g += u64::from(pg) * weight;
                b += u64::from(pb) * weight;
                a += weight;
                count += 1;
            }
        }
        if count == 0 || a == 0 {
            return [0, 0, 0, 0];
        }
        let channel = |sum: u64| u8::try_from(sum / a).unwrap_or(u8::MAX);
        [
            channel(r),
            channel(g),
            channel(b),
            u8::try_from(a / count).unwrap_or(u8::MAX),
        ]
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

/// The `index`th of `parts` equal slices of `size` pixels, as a start
/// and an end, at least one pixel wide.
const fn span(index: usize, parts: usize, size: usize) -> (usize, usize) {
    let start = index * size / parts;
    let mut end = (index + 1) * size / parts;
    if end <= start {
        end = start + 1;
    }
    (start, end)
}

/// A picture drawn on a grid of cells: each cell holds the two pixels
/// it covers, the upper one first.
///
/// Each of those is the average of the region of the picture its half
/// of the cell stands over, not a single pixel picked out of it, so a
/// picture shrunk to a few dozen cells is a blend of the whole and not
/// a sprinkling of its sharpest points.
pub fn cells(thumb: &Thumb, cols: usize, rows: usize) -> Vec<Vec<([u8; 4], [u8; 4])>> {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let halves = rows * 2;
    (0..rows)
        .map(|row| {
            let (top_from, top_to) = span(row * 2, halves, thumb.height());
            let (bottom_from, bottom_to) = span(row * 2 + 1, halves, thumb.height());
            (0..cols)
                .map(|col| {
                    let (from, to) = span(col, cols, thumb.width());
                    (
                        thumb.average(from, to, top_from, top_to),
                        thumb.average(from, to, bottom_from, bottom_to),
                    )
                })
                .collect()
        })
        .collect()
}

/// The glyphs a picture is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PictureStyle {
    /// Upper half blocks: two pixels to a cell, each its own colour.
    Half,
    /// Quadrant blocks: a two by two grid to a cell, in two colours.
    #[default]
    Quadrant,
    /// Braille dots: a two by four grid to a cell, in two colours.
    Braille,
}

impl PictureStyle {
    /// What the setting says, if it says anything.
    #[must_use]
    pub fn parse(setting: &str) -> Option<Self> {
        match setting {
            "half" => Some(Self::Half),
            "quadrant" | "auto" => Some(Self::Quadrant),
            "braille" => Some(Self::Braille),
            _ => None,
        }
    }

    /// The grid of samples a cell is made from, across and down.
    const fn grid(self) -> (usize, usize) {
        match self {
            Self::Half => (1, 2),
            Self::Quadrant => (2, 2),
            Self::Braille => (2, 4),
        }
    }
}

/// One cell of a picture: a character, and the colours it is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Glyph {
    pub ch: char,
    pub fg: [u8; 4],
    pub bg: [u8; 4],
}

/// The quadrant blocks, by which quadrants are filled: upper left is
/// bit 0, upper right bit 1, lower left bit 2, lower right bit 3.
const QUADRANTS: [char; 16] = [
    ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
];

/// The bit that raises the dot at `x`, `y` in a braille cell.
const fn braille_bit(x: usize, y: usize) -> u32 {
    match (x, y) {
        (0, 0) => 0x01,
        (0, 1) => 0x02,
        (0, 2) => 0x04,
        (1, 0) => 0x08,
        (1, 1) => 0x10,
        (1, 2) => 0x20,
        (0, 3) => 0x40,
        (1, 3) => 0x80,
        _ => 0,
    }
}

/// A picture drawn on a grid of cells in the given style.
///
/// A cell can only hold two colours, so the samples under a cell are
/// split into a light group and a dark group; the glyph raises the
/// light ones, and the two colours are the averages of the groups.
pub fn glyphs(thumb: &Thumb, cols: usize, rows: usize, style: PictureStyle) -> Vec<Vec<Glyph>> {
    if style == PictureStyle::Half {
        return cells(thumb, cols, rows)
            .into_iter()
            .map(|line| {
                line.into_iter()
                    .map(|(top, bottom)| Glyph {
                        ch: '▀',
                        fg: top,
                        bg: bottom,
                    })
                    .collect()
            })
            .collect();
    }
    let cols = cols.max(1);
    let rows = rows.max(1);
    let (across, down) = style.grid();
    (0..rows)
        .map(|row| {
            (0..cols)
                .map(|col| {
                    let mut samples = Vec::with_capacity(across * down);
                    for y in 0..down {
                        let (y_from, y_to) = span(row * down + y, rows * down, thumb.height());
                        for x in 0..across {
                            let (x_from, x_to) =
                                span(col * across + x, cols * across, thumb.width());
                            samples.push(thumb.average(x_from, x_to, y_from, y_to));
                        }
                    }
                    split(&samples, style)
                })
                .collect()
        })
        .collect()
}

/// The squared distance between two colours.
fn distance(a: [u8; 4], b: [u8; 4]) -> i32 {
    let [ar, ag, ab, _] = a;
    let [br, bg, bb, _] = b;
    let channel = |x: u8, y: u8| (i32::from(x) - i32::from(y)).pow(2);
    channel(ar, br) + channel(ag, bg) + channel(ab, bb)
}

/// How bright a colour looks, in thousandths.
fn luma(pixel: [u8; 4]) -> u32 {
    let [r, g, b, _] = pixel;
    299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b)
}

/// The average of the samples in one group, weighted by how opaque
/// each is, or nothing if the group is empty.
fn group_mean(samples: &[[u8; 4]], lit: &[bool], want: bool) -> Option<[u8; 4]> {
    let members: Vec<[u8; 4]> = samples
        .iter()
        .zip(lit)
        .filter(|(_, flag)| **flag == want)
        .map(|(pixel, _)| *pixel)
        .collect();
    if members.is_empty() {
        return None;
    }
    let (mut r, mut g, mut b, mut a) = (0_u64, 0_u64, 0_u64, 0_u64);
    for [pr, pg, pb, pa] in &members {
        let weight = u64::from(*pa);
        r += u64::from(*pr) * weight;
        g += u64::from(*pg) * weight;
        b += u64::from(*pb) * weight;
        a += weight;
    }
    if a == 0 {
        return Some([0, 0, 0, 0]);
    }
    let count = u64::try_from(members.len()).unwrap_or(1);
    let channel = |sum: u64| u8::try_from(sum / a).unwrap_or(u8::MAX);
    Some([
        channel(r),
        channel(g),
        channel(b),
        u8::try_from(a / count).unwrap_or(u8::MAX),
    ])
}

/// Split a cell's samples into a light group and a dark group, and
/// draw the light one.
fn split(samples: &[[u8; 4]], style: PictureStyle) -> Glyph {
    let darkest = samples.iter().copied().min_by_key(|p| luma(*p));
    let lightest = samples.iter().copied().max_by_key(|p| luma(*p));
    let (mut dark, mut light) = (darkest.unwrap_or([0; 4]), lightest.unwrap_or([0; 4]));
    let mut lit = vec![false; samples.len()];
    // A few rounds of two-means: each sample joins the nearer group,
    // then each group moves to the average of its members.
    for _ in 0..4 {
        for (flag, pixel) in lit.iter_mut().zip(samples) {
            *flag = distance(*pixel, light) < distance(*pixel, dark);
        }
        if let Some(mean) = group_mean(samples, &lit, true) {
            light = mean;
        }
        if let Some(mean) = group_mean(samples, &lit, false) {
            dark = mean;
        }
    }
    let across = style.grid().0;
    let mask = lit
        .iter()
        .enumerate()
        .filter(|(_, flag)| **flag)
        .fold(0_u32, |mask, (index, _)| {
            let (x, y) = (index % across, index / across);
            mask | match style {
                PictureStyle::Braille => braille_bit(x, y),
                _ => 1 << (y * across + x),
            }
        });
    let ch = match style {
        _ if mask == 0 => ' ',
        PictureStyle::Braille => char::from_u32(0x2800 + mask).unwrap_or(' '),
        _ => QUADRANTS
            .get(usize::try_from(mask).unwrap_or(0))
            .copied()
            .unwrap_or(' '),
    };
    let fg = group_mean(samples, &lit, true);
    let bg = group_mean(samples, &lit, false);
    Glyph {
        ch,
        fg: fg.or(bg).unwrap_or([0; 4]),
        bg: bg.or(fg).unwrap_or([0; 4]),
    }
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
        self.pictures
            .push((url.to_string(), Picture { thumb, link }));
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
    fn cells_hold_the_average_of_what_they_cover() {
        const EMPTY: ([u8; 4], [u8; 4]) = ([0; 4], [0; 4]);
        static EMPTY_ROW: Vec<([u8; 4], [u8; 4])> = Vec::new();
        // Left column black, right column white; top row and bottom
        // row alike.
        let mut pixels = Vec::new();
        for _ in 0..2 {
            pixels.extend_from_slice(&[0, 0, 0, 255, 255, 255, 255, 255]);
        }
        let picture = Thumb {
            width: 2,
            height: 2,
            pixels,
        };
        let grid = cells(&picture, 1, 1);
        let row = grid.first().unwrap_or(&EMPTY_ROW);
        let cell = row.first().unwrap_or(&EMPTY);
        // One cell over both columns is the grey between them.
        assert_eq!(cell.0, [127, 127, 127, 255]);
        assert_eq!(cell.1, [127, 127, 127, 255]);
        // Two cells each keep their own column.
        let grid = cells(&picture, 2, 1);
        let row = grid.first().unwrap_or(&EMPTY_ROW);
        assert_eq!(row.first().unwrap_or(&EMPTY).0, [0, 0, 0, 255]);
        assert_eq!(row.get(1).unwrap_or(&EMPTY).1, [255, 255, 255, 255]);
    }

    #[test]
    fn clear_pixels_do_not_darken_their_neighbours() {
        // One red pixel beside one fully clear black one.
        let picture = Thumb {
            width: 2,
            height: 1,
            pixels: vec![200, 0, 0, 255, 0, 0, 0, 0],
        };
        assert_eq!(picture.average(0, 2, 0, 1), [200, 0, 0, 127]);
    }

    #[test]
    fn a_grid_larger_than_the_picture_still_fills() {
        let picture = Thumb::solid(2, 2, [10, 20, 30, 255]);
        let grid = cells(&picture, 6, 5);
        assert_eq!(grid.len(), 5);
        assert!(grid.iter().all(|row| row.len() == 6));
        assert!(
            grid.iter()
                .flatten()
                .all(|cell| cell.0 == [10, 20, 30, 255] && cell.1 == [10, 20, 30, 255])
        );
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

    fn two_tone(width: usize, height: usize, left: [u8; 4], right: [u8; 4]) -> Thumb {
        let mut pixels = Vec::new();
        for _ in 0..height {
            for x in 0..width {
                pixels.extend_from_slice(if x < width / 2 { &left } else { &right });
            }
        }
        Thumb {
            width,
            height,
            pixels,
        }
    }

    fn first_glyph(grid: &[Vec<Glyph>]) -> Glyph {
        grid.first()
            .and_then(|row| row.first())
            .copied()
            .unwrap_or(Glyph {
                ch: '?',
                fg: [0; 4],
                bg: [0; 4],
            })
    }

    #[test]
    fn half_blocks_are_the_cells_unchanged() {
        let picture = thumb(8, 8);
        let plain = cells(&picture, 4, 2);
        let drawn = glyphs(&picture, 4, 2, PictureStyle::Half);
        for (line, row) in plain.iter().zip(&drawn) {
            for ((top, bottom), glyph) in line.iter().zip(row) {
                assert_eq!((glyph.ch, glyph.fg, glyph.bg), ('▀', *top, *bottom));
            }
        }
    }

    #[test]
    fn a_quadrant_raises_the_light_side() {
        // Dark on the left, light on the right: the right quadrants.
        let picture = two_tone(4, 4, [0, 0, 0, 255], [255, 255, 255, 255]);
        let glyph = first_glyph(&glyphs(&picture, 1, 1, PictureStyle::Quadrant));
        assert_eq!(glyph.ch, '▐');
        assert_eq!(glyph.fg, [255, 255, 255, 255]);
        assert_eq!(glyph.bg, [0, 0, 0, 255]);
    }

    #[test]
    fn braille_raises_the_dots_of_the_light_side() {
        let picture = two_tone(4, 8, [0, 0, 0, 255], [255, 255, 255, 255]);
        let glyph = first_glyph(&glyphs(&picture, 1, 1, PictureStyle::Braille));
        // The right column of dots: 4, 5, 6 and 8.
        assert_eq!(glyph.ch, '\u{28b8}');
        assert_eq!(glyph.fg, [255, 255, 255, 255]);
        assert_eq!(glyph.bg, [0, 0, 0, 255]);
    }

    #[test]
    fn a_flat_cell_raises_nothing() {
        let picture = Thumb::solid(4, 8, [40, 90, 160, 255]);
        for style in [PictureStyle::Quadrant, PictureStyle::Braille] {
            let glyph = first_glyph(&glyphs(&picture, 1, 1, style));
            assert_eq!(glyph.ch, ' ', "{style:?}");
            assert_eq!(glyph.bg, [40, 90, 160, 255]);
        }
    }

    #[test]
    fn a_style_is_named_in_the_settings() {
        assert_eq!(PictureStyle::parse("braille"), Some(PictureStyle::Braille));
        assert_eq!(
            PictureStyle::parse("quadrant"),
            Some(PictureStyle::Quadrant)
        );
        assert_eq!(PictureStyle::parse("half"), Some(PictureStyle::Half));
        assert_eq!(PictureStyle::parse("dots"), None);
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
