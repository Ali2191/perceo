//! `perceo mcp`: the browser as a Model Context Protocol server over stdio.
//!
//! Seven tools: `open`, `snapshot` (levels 0, 1, 2), `find`, `extract`,
//! `click` and `fill` by reference, and `close`. Pages are read statically
//! first and with their scripts only when an answer is missing; the
//! [`fallback`] rule decides which reading an agent gets. See [`browser`]
//! for what each tool does and [`server`] for the protocol side.

pub mod browser;
pub mod fallback;
pub mod robot_check;
pub mod server;
mod tokens;

pub use browser::{Browser, Command, Config, JavaScript};
pub use server::{serve_stdio, BrowserHandle, PerceoServer};
