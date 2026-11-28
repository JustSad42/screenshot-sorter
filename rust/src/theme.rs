//! Colours (0xAARRGGBB), the same light and dark sets the old web window used.

#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub bg: u32,
    pub panel: u32,
    pub panel2: u32,
    pub sidebar: u32,
    pub line: u32,
    pub line2: u32,
    pub text: u32,
    pub text2: u32,
    pub text3: u32,
    pub accent: u32,
    pub accent2: u32,
    pub accent_soft: u32,
    pub good: u32,
    pub danger: u32,
    pub warn: u32,
    /// Chart series.
    pub s1: u32,
    pub s2: u32,
}

const fn c(rgb: u32) -> u32 {
    0xFF00_0000 | rgb
}

impl Theme {
    /// `choice`: "light", "dark" or anything else to follow Windows.
    pub fn current(choice: &str) -> Theme {
        Theme::build(match choice {
            "dark" => true,
            "light" => false,
            _ => system_is_dark(),
        })
    }

    pub fn build(dark: bool) -> Theme {
        let p = |d: u32, l: u32| c(if dark { d } else { l });
        Theme {
            dark,
            bg: p(0x0f1115, 0xf4f5f8),
            panel: p(0x171a21, 0xffffff),
            panel2: p(0x1c2029, 0xf8f9fb),
            sidebar: p(0x12141a, 0xeef0f5),
            line: p(0x262b36, 0xe3e6ec),
            line2: p(0x323846, 0xd5d9e2),
            text: p(0xeceef3, 0x14161c),
            text2: p(0xa5abb9, 0x545a68),
            text3: p(0x727a8c, 0x8a90a0),
            accent: p(0x7c7cf0, 0x5b5bd6),
            accent2: p(0x9393f5, 0x4848c4),
            accent_soft: p(0x25264a, 0xececfd),
            good: c(0x0ca30c),
            danger: c(0xd03b3b),
            warn: c(if dark { 0xd99100 } else { 0xb07400 }),
            s1: c(0x2a78d6),
            s2: p(0xdd5f2b, 0xeb6834),
        }
    }
}

fn system_is_dark() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
        .map(|v| v == 0)
        .unwrap_or(false)
}

/// "#2a78d6" → 0xFF2A78D6.
pub fn hex(s: &str) -> u32 {
    c(u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0x8a90a0))
}
