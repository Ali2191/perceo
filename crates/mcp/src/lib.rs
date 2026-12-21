//! `perceo mcp`: the browser as a Model Context Protocol server over stdio.
//!
//! Ten tools: `open`, `snapshot` (levels 0, 1, 2), `find`, `extract`,
//! `click`, `fill`, `press_key` and `scroll` by reference, `wait_for_text`
//! and `close`. Pages are read statically first and with their scripts only
//! when an answer is missing; the [`fallback`] rule decides which reading an
//! agent gets. A robot check is reported as one ([`robot_check`]), and a page
//! with no visible text says why in one line ([`empty`]). See [`browser`] for
//! what each tool does and [`server`] for the protocol side.

pub mod browser;
pub mod empty;
pub mod fallback;
pub mod robot_check;
pub mod server;
mod tokens;

pub use browser::{Browser, Command, Config, JavaScript};
pub use server::{serve_stdio, BrowserHandle, PerceoServer};
