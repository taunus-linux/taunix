//! Wi-Fi (iwd) and Bluetooth (BlueZ) for Settings and the shell.
//!
//! `start(on_event)` runs a worker thread with its own system-bus connection. The UI sends
//! commands through the returned `Net` handle and gets `Event`s back on the worker thread (the
//! caller forwards them to its UI thread, e.g. with `slint::invoke_from_event_loop`).
//! Any signal from iwd/BlueZ triggers a refresh (150 ms debounce).
taunus_i18n::load!();

mod attempt;
pub mod autopair;
mod dbus;
mod handle;
mod iwd_agent;
mod objects;
mod pairing;
pub mod radio;
mod state;
mod worker;

pub use attempt::{Attempts, Status};
pub use handle::{BtAction, Event, Net};
pub use objects::{Objects, Prop};
pub use pairing::PairRequest;
pub use state::{bt_state, station, wifi_state, Bluetooth, Device, Network, Wifi};
pub use worker::{start, start_quiet, start_with};

/// D-Bus name of iwd.
pub const IWD: &str = "net.connman.iwd";
/// D-Bus name of BlueZ.
pub const BLUEZ: &str = "org.bluez";
