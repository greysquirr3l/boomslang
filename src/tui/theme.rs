//! boomslang's palettes.
//!
//! The palettes themselves come from cornichon; boomslang's own is
//! cornichon's `VENOM` under the client's name.

use cornichon::domain::palette::{AURORA, DAYLIGHT, EMBER, MONO, Palette, SYNTHWAVE, VENOM};

/// Venom green on jungle black, under boomslang's own name.
pub const BOOMSLANG: Palette = Palette {
    name: "boomslang",
    ..VENOM
};

/// Every theme, in the order `T` cycles through them.
pub const THEMES: [Palette; 6] = [BOOMSLANG, SYNTHWAVE, AURORA, EMBER, DAYLIGHT, MONO];

/// A theme by name, case-insensitively.
pub fn named(name: &str) -> Option<Palette> {
    Palette::named_in(&THEMES, name)
}

/// The theme after `theme`.
pub fn next(theme: &Palette) -> Palette {
    theme.next_in(&THEMES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boomslang_is_the_default_and_every_theme_is_reachable() {
        assert_eq!(named("Boomslang"), Some(BOOMSLANG));
        let mut theme = BOOMSLANG;
        for _ in 0..THEMES.len() {
            theme = next(&theme);
        }
        assert_eq!(theme, BOOMSLANG);
    }
}
