//! boomslang — a terminal UI Microsoft Teams client.
//!
//! The library half of the crate holds the client itself: the Graph
//! surface in [`api`], the authentication layer in [`auth`], the
//! configuration in [`config`], the terminal UI in [`tui`] and the
//! facade over them in [`teams`]. The binary is a thin shell around
//! it.
//!
//! The authentication layer is the interesting half. It follows the
//! design of `muss-core`: an audience is a type, a token is bound to
//! one, and the value never renders itself. Nothing here depends on
//! `muss` — it is a standalone implementation of the same idea.

pub mod api;
pub mod auth;
pub mod cache;
pub mod config;
pub mod cornichon_menu;
pub mod error;
pub mod images;
pub mod listfile;
pub mod logging;
pub mod mentions;
pub mod notify;
pub mod pins;
pub mod sections;
pub mod teams;
pub mod tui;

#[cfg(test)]
mod testkit;
