//! Parsing and validation, on a minimal profile.
use crate::*;
use std::path::Path;

const MIN: &str = r#"
    id = "dev"
    name = "Some Device"
    [display]
    output = "HDMI-A-1"
    [storage]
    disk = "sda"
    system = "root"
    boot = "boot"
    userdata = "home"
    root_label = "dev-root"
    data_label = "dev-data"
    [usb]
    manufacturer = "M"
    product = "P"
"#;

#[test]
fn form_factor_is_tab_or_tv() {
    let tv = MIN.replacen("[display]", "form_factor = \"tv\"\n        [display]", 1);
    assert_eq!(Profile::parse(&tv).unwrap().form_factor, FormFactor::Tv);
    let phone = MIN.replacen("[display]", "form_factor = \"phone\"\n        [display]", 1);
    assert!(Profile::parse(&phone).is_err());
}

#[test]
fn minimal_profile_has_defaults() {
    let p = Profile::parse(MIN).unwrap();
    assert_eq!(p.display.rotation, 0);
    assert_eq!(p.form_factor, FormFactor::Tab);
    assert_eq!(p.display.backlight, None);
    assert_eq!(p.keys, Keys::default());
    assert!(p.touch.is_none() && p.audio.is_none() && p.camera.sensor_drivers.is_empty());
    assert_eq!(p.usb.serial("androidboot.serialno=X"), None);
}

#[test]
fn mistakes_are_errors() {
    assert!(Profile::parse(&MIN.replace("[display]", "[display]\nrotation = 45"))
        .unwrap_err()
        .contains("rotation"));
    assert!(Profile::parse(&MIN.replace("[usb]", "[keys]\nvolume_up = \"KEY_NOPE\"\n[usb]"))
        .unwrap_err()
        .contains("KEY_NOPE"));
    // a typo is not silently ignored
    assert!(Profile::parse(&MIN.replace("[display]", "[display]\nrotaton = 90")).is_err());
    assert!(Profile::parse(&MIN.replace("id = \"dev\"", "id = \"Dev 1\"")).is_err());
    assert!(Profile::parse("id = \"x\"").is_err());
    let refresh = |min| {
        MIN.replace(
            "[storage]",
            &format!("[display.refresh]\ncontrol = \"/x\"\nmin = {min}\nmax = 60\n[storage]"),
        )
    };
    assert_eq!(
        Profile::parse(&refresh(1)).unwrap().display.refresh.map(|r| (r.min, r.max)),
        Some((1, 60))
    );
    assert!(Profile::parse(&refresh(60)).unwrap_err().contains("refresh"));
    assert_eq!(
        Profile::parse(&MIN.replace("[usb]", "[keys]\nvolume_up = 7\n[usb]"))
            .unwrap()
            .keys
            .volume_up,
        Some(Code(7))
    );
}

#[test]
fn camera_rotation_is_a_quarter_turn() {
    let camera = |rotation| {
        format!(
            "{MIN}\n[camera.capture]\nvideo = \"v\"\npads = []\nwidth = 2\nheight = 2\n\
             bayer = \"BGGR\"\nrotation = {rotation}\n"
        )
    };
    assert!(Profile::parse(&camera(90)).is_ok());
    assert!(Profile::parse(&camera(45)).unwrap_err().contains("camera.capture.rotation"));
}

#[test]
fn missing_profile_says_so() {
    let e = Profile::load(Path::new("/nonexistent/device.toml")).unwrap_err();
    assert!(e.to_string().contains("/nonexistent/device.toml is missing"), "{e}");
}
