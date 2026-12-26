//! libtaunus_ui: Taunus windows for languages other than Rust. A program hands over its `.slint`
//! file; this library compiles it with the design system and runs it exactly as `taunus_app::main!`
//! runs a Rust app's window, so the result looks and behaves the same. The C interface is in `ffi`;
//! Ruby's binding is `sdk/ruby/lib/taunus/ui.rb`.
pub mod compile;
pub mod convert;
pub mod ffi;
pub mod model;
pub mod platform;
