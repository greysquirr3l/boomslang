//! The terminal interface.
//!
//! [`app`] holds the state, [`ui`] draws it, [`messages`] draws the
//! conversation and [`sidebar`] the chat list. The look itself — palettes,
//! motion, rich text, the editor, the splash, toasts, bubbles — comes from
//! [cornichon](https://github.com/greysquirr3l/cornichon); [`theme`] picks
//! boomslang's palettes and [`fx`] holds the few visual pieces that are
//! about Teams.

pub mod app;
pub mod demo;
pub mod files;
pub mod fuzzy;
pub mod fx;
pub mod messages;
pub mod mentions;
pub mod reactions;
pub mod sidebar;
pub mod status;
pub mod theme;
pub mod ui;
