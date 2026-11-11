//! WebIDL bindings generator. **Status: not implemented; this crate is empty.**
//!
//! Planned scope: a build-time program that parses the official WebIDL files
//! with `weedle` and emits the V8 glue between JavaScript and the `perceo-dom`
//! arena: interface templates, lazy wrappers, argument conversion and V8 Fast
//! API signatures for hot methods. All `unsafe` V8 callback code is meant to
//! live in its output, so it is generated once and audited once.
