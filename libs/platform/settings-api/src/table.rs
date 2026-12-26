//! Every setting's name, type and tiers.
use serde_json::Value;
use taunus_companion_proto::api::{Flow, Kind, Tier};
use Tier::{C, D, L};

/// name, type, tier to turn on or set, tier to turn off, the flow of the L direction.
pub(crate) type Def = (&'static str, Kind, Tier, Tier, Option<Flow>);

const fn direct(name: &'static str, kind: Kind) -> Def {
    (name, kind, D, D, None)
}

pub(crate) const TABLE: &[Def] = &[
    ("wifi", Kind::Bool, D, C, None),
    ("bluetooth", Kind::Bool, C, C, None),
    direct("quick_share", Kind::Choice),
    direct("casting_bluetooth", Kind::Bool),
    direct("casting_airplay", Kind::Bool),
    direct("casting_spotify", Kind::Bool),
    direct("assistant_backend", Kind::Choice),
    direct("speak_answers", Kind::Bool),
    direct("volume", Kind::Int),
    direct("mute", Kind::Bool),
    direct("brightness", Kind::Int),
    direct("adaptive_brightness", Kind::Bool),
    direct("high_contrast", Kind::Bool),
    direct("wallpaper_mode", Kind::Choice),
    direct("wallpaper_collection", Kind::Choice),
    direct("wallpaper_every", Kind::Int),
    direct("text_size", Kind::Choice),
    direct("font", Kind::Choice),
    direct("banner_seconds", Kind::Int),
    direct("animations", Kind::Bool),
    direct("navigation", Kind::Choice),
    direct("aod", Kind::Bool),
    direct("aod_clock", Kind::Choice),
    direct("aod_brightness", Kind::Choice),
    direct("aod_date", Kind::Bool),
    direct("aod_wallpaper", Kind::Bool),
    direct("aod_schedule", Kind::Bool),
    direct("aod_from", Kind::Time),
    direct("aod_until", Kind::Time),
    ("aod_no_lock", Kind::Bool, L, D, Some(Flow::AodNoLock)),
    direct("language", Kind::Choice),
    direct("location", Kind::Location),
    ("browser_lock", Kind::Bool, D, L, Some(Flow::BrowserUnlock)),
    ("developer", Kind::Bool, L, C, Some(Flow::Developer)),
    ("rooted_debugging", Kind::Bool, L, C, Some(Flow::Rooted)),
    direct("launcher_apps", Kind::List),
    direct("layout_bounds", Kind::Bool),
    direct("ldac", Kind::Bool),
    ("form_factor", Kind::Choice, C, C, None),
    direct("system_bar", Kind::Bool),
    direct("bar_side", Kind::Choice),
    direct("refresh_rate", Kind::Int),
];

/// Every setting name, in the order of the schema.
pub fn names() -> impl Iterator<Item = &'static str> {
    TABLE.iter().map(|d| d.0)
}

/// The flow a change needs instead, if its direction is one for the passcode on the device.
pub fn needs_flow(name: &str, v: &Value) -> Option<Flow> {
    let def = TABLE.iter().find(|d| d.0 == name)?;
    let tier = if v.as_bool() == Some(false) { def.3 } else { def.2 };
    (tier == L).then_some(def.4).flatten()
}
