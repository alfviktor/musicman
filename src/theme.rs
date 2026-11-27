use gpui::{Background, linear_color_stop, linear_gradient, rgb};

// Smoked blue glass and brushed gunmetal. Cyan is the display color; amber
// identifies a transport state or control that is engaged.
pub const BG: u32 = 0x0c1824;
pub const GLASS: u32 = 0x08131c;
pub const SIDE: u32 = 0x132334;
pub const PANEL: u32 = 0x213448;
pub const STATUS: u32 = 0x162838;
pub const TITLE: u32 = 0x31485c;
pub const EDGE: u32 = 0x385066;
pub const HOVER: u32 = 0x1c3547;
pub const SELECTED: u32 = 0x254559;
pub const DIM: u32 = 0x9daebc;
pub const TEXT: u32 = 0xd9e5eb;
pub const ACCENT: u32 = 0xf2c781;
pub const PHOSPHOR: u32 = 0x91d7f3;
pub const RAIL: u32 = 0x526d82;
pub const UNLIT: u32 = 0x1a3444;
pub const KEY_HIGHLIGHT: u32 = 0xd3dfe4;
pub const KEY_SHADOW: u32 = 0x869ba9;
pub const MONO: &str = "Menlo";

pub fn finish(top: u32, bottom: u32) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(color(top), 0.),
        linear_color_stop(color(bottom), 1.),
    )
}
pub fn metal() -> Background {
    finish(TITLE, SIDE)
}
pub fn keycap(lit: bool) -> Background {
    if lit {
        if LIGHT.get() {
            finish(0xffce82, 0xe5a451)
        } else {
            finish(ACCENT, 0xc19b61)
        }
    } else {
        finish(KEY_HIGHLIGHT, KEY_SHADOW)
    }
}

thread_local! { static LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

pub fn set_workout(light: bool) {
    let previous = LIGHT.replace(light);
    #[cfg(target_os = "ios")]
    if previous != light {
        gpui_ios::ios::set_status_bar_style(if light {
            gpui_ios::StatusBarContentStyle::Dark
        } else {
            gpui_ios::StatusBarContentStyle::Light
        });
    }
    #[cfg(not(target_os = "ios"))]
    let _ = previous;
}

// Keep the same material roles on the daylight rack, with dark ink on silver keys.
pub fn color(token: u32) -> gpui::Rgba {
    rgb(if LIGHT.get() {
        match token {
            BG => 0xe8e5dc,
            GLASS => 0xf9f6ea,
            SIDE => 0xdedfd5,
            PANEL => 0xe5e4d9,
            STATUS => 0xefeee4,
            TITLE => 0xd3d6c8,
            EDGE => 0xadb2a4,
            HOVER => 0xe4dcc7,
            SELECTED => 0xd8dbbc,
            DIM => 0x515b53,
            TEXT => 0x232c26,
            ACCENT => 0x934019,
            PHOSPHOR => 0x185446,
            RAIL => 0x969d8d,
            UNLIT => 0xe0e3d5,
            KEY_HIGHLIGHT => 0xf9f6eb,
            KEY_SHADOW => 0xb9beaf,
            _ => token,
        }
    } else {
        token
    })
}
