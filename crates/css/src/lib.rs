//! Computed style. **Status: not implemented; this crate is empty.**
//!
//! Planned scope: Stylo, run lazily and sequentially inside a shard, and only
//! for the nodes a snapshot is about to include. Its one job is to answer
//! "can a human see this text?" (`display`, `visibility`, `opacity`, colours,
//! font size, clipping). There is no painting.
