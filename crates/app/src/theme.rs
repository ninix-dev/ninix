//! 每个进程只使用一套启动器配置，GPUI 在同一 UI 线程上绘制所有窗口。
use serde::{Deserialize, Serialize};
use std::{cell::Cell, time::Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[serde(rename = "PhiLia093")]
    Philia093,
    Castorice,
    Animula,
    Shorekeeper,
    Miyabi,
    Aemeath,
    Acheron,
    #[default]
    #[serde(rename = "LV.999", other)]
    Lv999,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub primary: u32,
    pub secondary: u32,
    pub accent: u32,
    pub background: u32,
    pub sidebar: u32,
    pub surface: u32,
    pub elevated: u32,
    pub hover: u32,
    pub selection: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub disabled: u32,
    pub success: u32,
    pub warning: u32,
    pub error: u32,
}

const LV_999: Palette = Palette {
    primary: 0xa78bfa,
    secondary: 0x67e8f9,
    accent: 0xc4c9d6,
    background: 0x121118,
    sidebar: 0x17161f,
    surface: 0x1c1b25,
    elevated: 0x252331,
    hover: 0x282536,
    selection: 0x38304d,
    border: 0x302d3d,
    text: 0xedeaf5,
    muted: 0x9c98ab,
    disabled: 0x777183,
    success: 0x6ee7b7,
    warning: 0xfbbf24,
    error: 0xfb7185,
};

// 各主题沿用相同的状态色，统一表示游戏状态、余额和警告。
const PHILIA_093: Palette = Palette {
    primary: 0xe6a4c9,
    secondary: 0xb6a0ef,
    accent: 0xdac6d6,
    background: 0x181119,
    sidebar: 0x1f1621,
    surface: 0x251c29,
    elevated: 0x2d2231,
    hover: 0x342638,
    selection: 0x492f46,
    border: 0x392b3d,
    text: 0xf6ecf4,
    muted: 0xb19caf,
    disabled: 0x826f82,
    ..LV_999
};

const CASTORICE: Palette = Palette {
    primary: 0xb9a2f1,
    secondary: 0xe4cc9d,
    accent: 0xd0c9df,
    background: 0x14121d,
    sidebar: 0x1a1726,
    surface: 0x211d30,
    elevated: 0x2a243b,
    hover: 0x302942,
    selection: 0x3d3256,
    border: 0x352e49,
    text: 0xf1edf9,
    muted: 0xaaa0bd,
    disabled: 0x7e758f,
    ..LV_999
};

const ANIMULA: Palette = Palette {
    primary: 0x83abf5,
    secondary: 0xd4e4f8,
    accent: 0xc0cde3,
    background: 0x101725,
    sidebar: 0x141d2d,
    surface: 0x192335,
    elevated: 0x202d44,
    hover: 0x25334c,
    selection: 0x2a4062,
    border: 0x2a3952,
    text: 0xeaf1fc,
    muted: 0x9aaac5,
    disabled: 0x707e98,
    ..LV_999
};

const SHOREKEEPER: Palette = Palette {
    primary: 0x7cd5dc,
    secondary: 0x91b8f5,
    accent: 0xbcd5da,
    background: 0x101a20,
    sidebar: 0x142127,
    surface: 0x18292f,
    elevated: 0x1f333b,
    hover: 0x233a42,
    selection: 0x284850,
    border: 0x294049,
    text: 0xe8f5f6,
    muted: 0x98b1b9,
    disabled: 0x6e858e,
    ..LV_999
};

const MIYABI: Palette = Palette {
    primary: 0x9fddeb,
    secondary: 0xe68c99,
    accent: 0xc4d4dd,
    background: 0x10181d,
    sidebar: 0x151f25,
    surface: 0x1b252d,
    elevated: 0x24313b,
    hover: 0x293844,
    selection: 0x314854,
    border: 0x30404b,
    text: 0xedf6fa,
    muted: 0x9daebc,
    disabled: 0x70818b,
    ..LV_999
};

const AEMEATH: Palette = Palette {
    primary: 0xf2a0a4,
    secondary: 0xf5ce98,
    accent: 0xe1c9ca,
    background: 0x1a1318,
    sidebar: 0x21191f,
    surface: 0x292026,
    elevated: 0x33272d,
    hover: 0x3a2b32,
    selection: 0x50323a,
    border: 0x443039,
    text: 0xf8eeec,
    muted: 0xbb9fa4,
    disabled: 0x886f76,
    ..LV_999
};

const ACHERON: Palette = Palette {
    primary: 0xde839a,
    secondary: 0xa394cb,
    accent: 0xdbc5d5,
    background: 0x171218,
    sidebar: 0x1f171f,
    surface: 0x261c28,
    elevated: 0x302331,
    hover: 0x372737,
    selection: 0x452a3b,
    border: 0x402b3d,
    text: 0xf5eaf2,
    muted: 0xb09bab,
    disabled: 0x806b7a,
    ..LV_999
};

thread_local! {
    static ACTIVE: Cell<Palette> = const { Cell::new(LV_999) };
}

impl Theme {
    pub const ALL: [(Self, &'static str, &'static str); 8] = [
        (Self::Lv999, "LV.999", "银狼·狼尊"),
        (Self::Philia093, "PhiLia093", "昔涟"),
        (Self::Castorice, "Castorice", "遐蝶"),
        (Self::Animula, "Animula", "芙宁娜"),
        (Self::Shorekeeper, "Shorekeeper", "守岸人"),
        (Self::Miyabi, "Miyabi", "星见雅"),
        (Self::Aemeath, "Aemeath", "爱弥斯"),
        (Self::Acheron, "Acheron", "黄泉"),
    ];

    pub const fn colors(self) -> &'static Palette {
        match self {
            Self::Lv999 => &LV_999,
            Self::Philia093 => &PHILIA_093,
            Self::Castorice => &CASTORICE,
            Self::Animula => &ANIMULA,
            Self::Shorekeeper => &SHOREKEEPER,
            Self::Miyabi => &MIYABI,
            Self::Aemeath => &AEMEATH,
            Self::Acheron => &ACHERON,
        }
    }

    pub fn apply(self) {
        ACTIVE.set(*self.colors());
    }
}

pub fn colors() -> Palette {
    ACTIVE.get()
}

/// 即使上一次切换主题的动画尚未结束，也从当前显示的颜色开始过渡。
pub struct Transition {
    from: Palette,
    start: Instant,
}

impl Transition {
    pub fn begin() -> Self {
        Self {
            from: colors(),
            start: Instant::now(),
        }
    }

    pub fn advance(&self, target: Theme) -> bool {
        let t = (self.start.elapsed().as_secs_f32() / 0.23).min(1.);
        let eased = t * t * (3. - 2. * t);
        ACTIVE.set(self.from.blend(target.colors(), eased));
        t < 1.
    }
}

pub fn blend(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let x = ((a >> shift) & 255) as f32;
        let y = ((b >> shift) & 255) as f32;
        ((x + (y - x) * t.clamp(0., 1.)).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

pub const fn tint(rgb: u32, alpha: u8) -> u32 {
    (rgb << 8) | alpha as u32
}

impl Palette {
    fn blend(self, to: &Self, t: f32) -> Self {
        macro_rules! interpolate {
            ($($field:ident),*) => { Self { $($field: blend(self.$field, to.$field, t)),* } };
        }
        interpolate!(
            primary, secondary, accent, background, sidebar, surface, elevated, hover, selection,
            border, text, muted, disabled, success, warning, error
        )
    }

    pub fn on_primary(&self) -> u32 {
        self.background
    }

    pub fn subtle_text(&self) -> u32 {
        self.accent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_transition_can_be_interrupted_and_finishes_exactly() {
        let partial = LV_999.blend(&SHOREKEEPER, 0.4);
        assert_ne!(partial, LV_999);
        assert_ne!(partial, SHOREKEEPER);
        for (theme, _, _) in Theme::ALL {
            assert_eq!(partial.blend(theme.colors(), 0.), partial);
            assert_eq!(partial.blend(theme.colors(), 1.), *theme.colors());
        }
    }

    #[test]
    fn each_picker_entry_round_trips_as_its_saved_name() {
        for (theme, name, _) in Theme::ALL {
            assert_eq!(serde_json::to_value(theme).unwrap(), name);
            let restored: Theme = serde_json::from_value(name.into()).unwrap();
            assert_eq!(restored, theme);
        }
    }

    #[test]
    fn dark_palettes_keep_controls_and_captions_legible() {
        fn luminance(color: u32) -> f64 {
            let channel = |value: u32| {
                let c = f64::from(value & 255) / 255.;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            channel(color >> 16) * 0.2126 + channel(color >> 8) * 0.7152 + channel(color) * 0.0722
        }
        for (theme, name, _) in Theme::ALL {
            let p = theme.colors();
            for (fg, bg) in [
                (p.text, p.surface),
                (p.subtle_text(), p.hover),
                (p.primary, p.on_primary()),
                (p.primary, p.surface),
                (p.secondary, p.surface),
                (p.muted, p.surface),
            ] {
                let contrast = (luminance(fg) + 0.05) / (luminance(bg) + 0.05);
                assert!(contrast >= 4.5, "{name} {fg:06x} over {bg:06x}: {contrast}");
            }
        }
    }
}
