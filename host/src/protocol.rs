//! Typed messages and CDP payload builders for the native input bridge.
//!
//! The ASI and the page adapter exchange JSON objects with the Host (`t` discriminator).
//! The input bridge parses its slice of that protocol into typed structs here and builds
//! CDP payloads with serde_json instead of hand-formatting JSON strings.

use serde::Deserialize;
use serde_json::{json, Value};

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// `{"t":"native_mouse","inside":bool,"x":0..65535,"y":0..65535,"buttons":mask,"wheel":delta}`
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct NativeMouse {
    pub inside: Option<bool>,
    pub x: f64,
    pub y: f64,
    pub buttons: u32,
    pub wheel: f64,
}

impl NativeMouse {
    pub fn parse(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok()
    }
}

/// `{"t":"native_key","vk":u32,"down":bool,"ctrl":bool,"alt":bool,"shift":bool,"repeat":bool,"text":str}`
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct NativeKey {
    pub vk: u32,
    pub down: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub repeat: bool,
    pub text: String,
}

impl NativeKey {
    pub fn parse(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok()
    }

    pub fn modifiers(&self) -> u32 {
        let mut m = 0;
        if self.alt {
            m |= 1;
        }
        if self.ctrl {
            m |= 2;
        }
        if self.shift {
            m |= 8;
        }
        m
    }
}

/// `{"t":"native_geom","w":innerWidth,"h":innerHeight}` from the in-page adapter.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct PageGeom {
    pub w: f64,
    pub h: f64,
}

impl PageGeom {
    pub fn parse(v: &Value) -> Option<Self> {
        serde_json::from_value(v.clone()).ok().filter(|g: &PageGeom| {
            g.w.is_finite()
                && g.h.is_finite()
                && (50.0..=4000.0).contains(&g.w)
                && (50.0..=8000.0).contains(&g.h)
        })
    }
}

pub fn cdp_mouse_moved(x: f64, y: f64, buttons: u32) -> String {
    json!({
        "type": "mouseMoved",
        "x": round2(x),
        "y": round2(y),
        "button": "none",
        "buttons": buttons,
    })
    .to_string()
}

pub fn cdp_mouse_button(typ: &str, x: f64, y: f64, button: &str, buttons: u32, click_count: u32) -> String {
    json!({
        "type": typ,
        "x": round2(x),
        "y": round2(y),
        "button": button,
        "buttons": buttons,
        "clickCount": click_count,
    })
    .to_string()
}

pub fn cdp_mouse_wheel(x: f64, y: f64, delta_x: f64, delta_y: f64, buttons: u32) -> String {
    json!({
        "type": "mouseWheel",
        "x": round2(x),
        "y": round2(y),
        "deltaX": delta_x,
        "deltaY": delta_y,
        "button": "none",
        "buttons": buttons,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_native_mouse_messages() {
        let m = NativeMouse::parse(&json!({"t":"native_mouse","inside":true,"x":30079,"y":34815,"buttons":1,"wheel":0}))
            .unwrap();
        assert_eq!(m.inside, Some(true));
        assert_eq!((m.x, m.y, m.buttons, m.wheel), (30079.0, 34815.0, 1, 0.0));

        let leave = NativeMouse::parse(&json!({"t":"native_mouse","inside":false})).unwrap();
        assert_eq!(leave.inside, Some(false));
        assert_eq!(leave.buttons, 0);
    }

    #[test]
    fn parses_native_key_defaults() {
        let k = NativeKey::parse(&json!({"t":"native_key","vk":112,"down":true,"shift":true,"text":""})).unwrap();
        assert_eq!(k.vk, 112);
        assert!(k.down && k.shift && !k.ctrl && !k.alt);
        assert_eq!(k.modifiers(), 8);
    }

    #[test]
    fn rejects_absurd_page_geometry() {
        assert!(PageGeom::parse(&json!({"t":"native_geom","w":0,"h":603})).is_none());
        assert!(PageGeom::parse(&json!({"t":"native_geom","w":99999,"h":603})).is_none());
        let g = PageGeom::parse(&json!({"t":"native_geom","w":690,"h":1206})).unwrap();
        assert_eq!((g.w, g.h), (690.0, 1206.0));
    }

    #[test]
    fn cdp_payloads_are_valid_json_with_expected_fields() {
        let moved: Value = serde_json::from_str(&cdp_mouse_moved(85.0, 123.456, 1)).unwrap();
        assert_eq!(moved["type"], "mouseMoved");
        assert_eq!(moved["x"], 85.0);
        assert_eq!(moved["y"], 123.46);
        assert_eq!(moved["button"], "none");

        let pressed: Value = serde_json::from_str(&cdp_mouse_button("mousePressed", 1.0, 2.0, "left", 1, 1)).unwrap();
        assert_eq!(pressed["type"], "mousePressed");
        assert_eq!(pressed["button"], "left");
        assert_eq!(pressed["buttons"], 1);
        assert_eq!(pressed["clickCount"], 1);

        let wheel: Value = serde_json::from_str(&cdp_mouse_wheel(10.0, 20.0, 0.0, -120.0, 0)).unwrap();
        assert_eq!(wheel["type"], "mouseWheel");
        assert_eq!(wheel["deltaY"], -120.0);
    }
}
