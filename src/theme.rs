#[cfg(any(all(not(target_os = "macos"), not(target_os = "windows")), test))]
use std::collections::HashMap;
#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
use std::fs;
#[cfg(all(
    not(target_os = "macos"),
    not(target_os = "windows"),
    not(target_os = "android")
))]
use std::time::SystemTime;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

pub const DEFAULT_TEXT_SIZE: f32 = 16.;

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub background: u32,
    pub panel: u32,
    pub sidebar: u32,
    pub raised: u32,
    pub foreground: u32,
    pub muted: u32,
    pub accent: u32,
    pub selection: u32,
    pub border: u32,
    pub red: u32,
    pub green: u32,
    pub yellow: u32,
    pub blue: u32,
    pub purple: u32,
    pub radius: f32,
    pub font: String,
    pub prose_font: String,
    pub font_size: f32,
}

#[derive(Clone, Debug)]
pub struct ThemeEntry {
    pub name: String,
    pub background: u32,
    pub panel: u32,
    pub accent: u32,
    pub green: u32,
    pub foreground: u32,
    pub builtin: bool,
}

impl Default for Theme {
    fn default() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::macos_dark()
        }
        #[cfg(target_os = "windows")]
        {
            Self::windows_dark()
        }
        #[cfg(target_os = "android")]
        {
            Self::android_dark()
        }
        #[cfg(all(
            not(target_os = "macos"),
            not(target_os = "android"),
            not(target_os = "windows")
        ))]
        {
            Self {
                background: 0x181818,
                panel: 0x202020,
                sidebar: 0x101010,
                raised: 0x282828,
                foreground: 0xe4e4ef,
                muted: 0x999999,
                accent: 0xffd60a,
                selection: 0x484848,
                border: 0x383838,
                red: 0xf43841,
                green: 0x73d936,
                yellow: 0xffd60a,
                blue: 0x569cd6,
                purple: 0xc586c0,
                radius: 0.,
                font: "monospace".into(),
                prose_font: "sans-serif".into(),
                font_size: DEFAULT_TEXT_SIZE,
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn macos_monospace_font() -> String {
    if Path::new(
        "/System/Applications/Utilities/Terminal.app/Contents/Resources/Fonts/SFMono-Regular.otf",
    )
    .is_file()
        || Path::new("/Library/Fonts/SF-Mono-Regular.otf").is_file()
    {
        "SF Mono".into()
    } else {
        "Menlo".into()
    }
}

#[cfg(target_os = "macos")]
fn macos_is_dark_mode() -> bool {
    use objc2_foundation::{NSString, NSUserDefaults};
    objc2::rc::autoreleasepool(|_| {
        NSUserDefaults::standardUserDefaults()
            .stringForKey(&NSString::from_str("AppleInterfaceStyle"))
            .is_some_and(|s| s.to_string().eq_ignore_ascii_case("Dark"))
    })
}

#[cfg(target_os = "windows")]
fn win_reg_dword_wide(subkey: *const u16, value: *const u16) -> Option<u32> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            value,
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut data as *mut u32 as *mut std::ffi::c_void,
            &mut size,
        )
    };
    (status == ERROR_SUCCESS).then_some(data)
}

#[cfg(target_os = "windows")]
fn windows_is_dark_mode() -> bool {
    // AppsUseLightTheme == 0 means Dark Mode, 1 means Light Mode. Default to dark.
    win_reg_dword_wide(
        windows_sys::w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
        windows_sys::w!("AppsUseLightTheme"),
    )
    .is_none_or(|v| v == 0)
}

#[cfg(target_os = "windows")]
fn windows_accent_color() -> Option<u32> {
    thread_local! {
        static LAST: std::cell::Cell<Option<(std::time::Instant, Option<u32>)>> = const { std::cell::Cell::new(None) };
    }
    LAST.with(|cache| {
        if let Some((at, color)) = cache.get()
            && at.elapsed().as_millis() < 250
        {
            return color;
        }
        let value = read_windows_accent();
        cache.set(Some((std::time::Instant::now(), value)));
        value
    })
}
#[cfg(target_os = "windows")]
fn read_windows_accent() -> Option<u32> {
    // DWM AccentColor is stored as 0xAABBGGRR; convert to 0xRRGGBB.
    let abgr = win_reg_dword_wide(
        windows_sys::w!(r"Software\Microsoft\Windows\DWM"),
        windows_sys::w!("AccentColor"),
    )?;
    let r = abgr & 0xff;
    let g = (abgr >> 8) & 0xff;
    let b = (abgr >> 16) & 0xff;
    Some((r << 16) | (g << 8) | b)
}

#[cfg(target_os = "windows")]
fn adjust_windows_accent(accent: u32, dark: bool) -> u32 {
    let r = ((accent >> 16) & 0xff) as f32;
    let g = ((accent >> 8) & 0xff) as f32;
    let b = (accent & 0xff) as f32;
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if dark && luma < 90.0 {
        // Lift dark system accents slightly so they stay legible on dark Fluent surfaces.
        let lift = |c: f32| (c + (255.0 - c) * 0.35).round().clamp(0.0, 255.0) as u32;
        (lift(r) << 16) | (lift(g) << 8) | lift(b)
    } else if !dark && luma > 185.0 {
        // Darken very bright accents slightly so they stay legible on light Fluent surfaces.
        let dim = |c: f32| (c * 0.68).round().clamp(0.0, 255.0) as u32;
        (dim(r) << 16) | (dim(g) << 8) | dim(b)
    } else {
        accent
    }
}

#[cfg(target_os = "android")]
fn android_is_dark_mode() -> bool {
    crate::android_bridge::is_dark_mode()
}

impl Theme {
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn android_dark() -> Self {
        Self {
            background: 0x161618,
            panel: 0x1f1f23,
            sidebar: 0x111113,
            raised: 0x28282d,
            foreground: 0xededf2,
            muted: 0x9b9ba6,
            accent: 0xffd60a,
            selection: 0x3a3a44,
            border: 0x2e2e36,
            red: 0xf43841,
            green: 0x73d936,
            yellow: 0xffd60a,
            blue: 0x569cd6,
            purple: 0xc586c0,
            radius: 10.0,
            font: "sans-serif".into(),
            prose_font: "sans-serif".into(),
            font_size: DEFAULT_TEXT_SIZE,
        }
    }

    #[cfg(any(target_os = "android", test))]
    pub(crate) fn android_light() -> Self {
        Self {
            background: 0xf4f5f7,
            panel: 0xffffff,
            sidebar: 0xeaeaef,
            raised: 0xe5e7ec,
            foreground: 0x1a1c22,
            muted: 0x646874,
            accent: 0x1a73e8,
            selection: 0xd3e3fd,
            border: 0xd8dce3,
            red: 0xd93025,
            green: 0x1e8e3e,
            yellow: 0xc26401,
            blue: 0x1a73e8,
            purple: 0x8430ce,
            radius: 10.0,
            font: "sans-serif".into(),
            prose_font: "sans-serif".into(),
            font_size: DEFAULT_TEXT_SIZE,
        }
    }

    #[cfg(target_os = "windows")]
    fn windows_dark() -> Self {
        let accent = windows_accent_color()
            .map(|c| adjust_windows_accent(c, true))
            .unwrap_or(0x60cdff);
        Self {
            background: 0x202020,
            panel: 0x272727,
            sidebar: 0x1c1c1c,
            raised: 0x2d2d2d,
            foreground: 0xf3f3f3,
            muted: 0xa0a0a0,
            accent,
            selection: 0x3a3a3a,
            border: 0x353535,
            red: 0xff6b6b,
            green: 0x6ccb5f,
            yellow: 0xfce100,
            blue: 0x60cdff,
            purple: 0xc299ff,
            radius: 6.,
            font: "Segoe UI".into(),
            prose_font: "Segoe UI".into(),
            font_size: DEFAULT_TEXT_SIZE,
        }
    }

    #[cfg(target_os = "windows")]
    fn windows_light() -> Self {
        let accent = windows_accent_color()
            .map(|c| adjust_windows_accent(c, false))
            .unwrap_or(0x0067c0);
        Self {
            background: 0xf3f3f3,
            panel: 0xffffff,
            sidebar: 0xeaeaea,
            raised: 0xe5e5e5,
            foreground: 0x1a1a1a,
            muted: 0x5c5c5c,
            accent,
            selection: 0xd6d6d6,
            border: 0xd8d8d8,
            red: 0xc42b1c,
            green: 0x0f7b0f,
            yellow: 0x9d5d00,
            blue: 0x0067c0,
            purple: 0x744da9,
            radius: 6.,
            font: "Segoe UI".into(),
            prose_font: "Segoe UI".into(),
            font_size: DEFAULT_TEXT_SIZE,
        }
    }

    #[cfg(target_os = "macos")]
    fn macos_dark() -> Self {
        Self {
            background: 0x1e1e20,
            panel: 0x242426,
            sidebar: 0x18181a,
            raised: 0x2c2c2e,
            foreground: 0xf2f2f7,
            muted: 0x98989d,
            accent: 0x0a84ff,
            selection: 0x3a3a3c,
            border: 0x38383a,
            red: 0xff453a,
            green: 0x30d158,
            yellow: 0xffd60a,
            blue: 0x64d2ff,
            purple: 0xbf5af2,
            radius: 8.,
            font: "sans-serif".into(),
            prose_font: "sans-serif".into(),
            font_size: DEFAULT_TEXT_SIZE,
        }
    }

    #[cfg(target_os = "macos")]
    fn macos_light() -> Self {
        Self {
            background: 0xf5f5f7,
            panel: 0xffffff,
            sidebar: 0xebebef,
            raised: 0xe5e5ea,
            foreground: 0x1d1d1f,
            muted: 0x6e6e73,
            accent: 0x007aff,
            selection: 0xd1d1d6,
            border: 0xd2d2d7,
            red: 0xd70015,
            green: 0x248a3d,
            yellow: 0xb25000,
            blue: 0x0071e3,
            purple: 0x8944ab,
            radius: 8.,
            font: "sans-serif".into(),
            prose_font: "sans-serif".into(),
            font_size: DEFAULT_TEXT_SIZE,
        }
    }
}

#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
static SYSTEM_FONTS: std::sync::OnceLock<(String, String, Option<f32>)> =
    std::sync::OnceLock::new();

#[cfg(target_os = "linux")]
pub fn resolve_system_fonts() {
    SYSTEM_FONTS.get_or_init(|| {
        let radius = (|| {
            std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
            let output = crate::platform::output_within(
                std::process::Command::new("hyprctl").args([
                    "getoption",
                    "decoration:rounding",
                    "-j",
                ]),
                HELPER_LIMIT,
            )?;
            serde_json::from_slice::<serde_json::Value>(&output).ok()?["int"]
                .as_f64()
                .map(|n| n as f32)
        })();
        (
            query_font("monospace", "monospace"),
            query_font("sans-serif", "sans-serif"),
            radius,
        )
    });
}

#[cfg(target_os = "linux")]
const HELPER_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

#[cfg(target_os = "linux")]
fn query_font(generic: &str, fallback: &str) -> String {
    if let Some(output) = crate::platform::output_within(
        std::process::Command::new("fc-match").args([generic, "-f", "%{family}"]),
        HELPER_LIMIT,
    ) {
        let font = String::from_utf8_lossy(&output)
            .split(',')
            .next()
            .unwrap_or(fallback)
            .trim()
            .to_owned();
        if !font.is_empty() {
            return font;
        }
    }
    fallback.into()
}

/// Detects Omarchy's active font size in logical pixels (`pt * 4/3`) from Alacritty,
/// Ghostty, or Kitty configs, falling back to 16.0px (12pt). Cached once per process and
/// only runs when Omarchy is installed so non-Omarchy Linux desktops aren't affected.
#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
pub fn detect_omarchy_font_size() -> f32 {
    static CACHED: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *CACHED.get_or_init(|| {
        if !theme_source_path().is_file() {
            return 16.0;
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| home.join(".config"));

        let candidates: &[(&str, &str)] = &[
            ("alacritty/alacritty.toml", "size"),
            ("ghostty/config", "font-size"),
            ("kitty/kitty.conf", "font_size"),
        ];
        for (rel, key) in candidates {
            if let Ok(text) = fs::read_to_string(config.join(rel)) {
                for line in text.lines() {
                    let line = line.trim();
                    if line.starts_with('#') {
                        continue;
                    }
                    let val_str = if let Some(rest) = line.strip_prefix(key) {
                        let rest = rest.trim();
                        rest.strip_prefix('=')
                            .unwrap_or(rest)
                            .split('#')
                            .next()
                            .unwrap_or("")
                            .trim()
                    } else {
                        continue;
                    };
                    if let Ok(pt) = val_str.parse::<f32>()
                        && (7.0..=28.0).contains(&pt)
                    {
                        return (pt * 4.0 / 3.0).round().clamp(13.0, 22.0);
                    }
                }
            }
        }
        16.0
    })
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn theme_source_path() -> PathBuf {
    PathBuf::new()
}

#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
pub fn theme_source_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/state"))
        .join("omarchy/current/theme/colors.toml")
}

#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
fn find_theme_colors_path(name: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| home.join(".config"));
    for root in [
        config.join("omarchy/themes"),
        PathBuf::from("/usr/share/omarchy/themes"),
    ] {
        let p = root.join(name).join("colors.toml");
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

#[cfg(any(all(not(target_os = "macos"), not(target_os = "windows")), test))]
fn parse_colors_toml(text: &str) -> HashMap<String, u32> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.starts_with('#') {
                return None;
            }
            let (key, value) = line.split_once('=')?;
            let val = value.trim();
            let quoted = if let Some(rest) = val.strip_prefix('"') {
                rest.split('"').next()?
            } else if let Some(rest) = val.strip_prefix('\'') {
                rest.split('\'').next()?
            } else {
                val.split('#').next()?.trim()
            };
            let hex = quoted.trim().strip_prefix('#')?;
            let hex6 = if hex.len() == 8 { &hex[..6] } else { hex };
            Some((key.trim().to_owned(), u32::from_str_radix(hex6, 16).ok()?))
        })
        .collect()
}

pub fn builtin_theme(name: &str) -> Option<Theme> {
    let base = Theme::default();
    let t = match name {
        "Catppuccin Mocha" => Theme {
            background: 0x1e1e2e,
            panel: 0x242436,
            sidebar: 0x181825,
            raised: 0x313244,
            foreground: 0xcdd6f4,
            muted: 0xa6adc8,
            accent: 0x89b4fa,
            selection: 0x45475a,
            border: 0x313244,
            red: 0xf38ba8,
            green: 0xa6e3a1,
            yellow: 0xf9e2af,
            blue: 0x89b4fa,
            purple: 0xcba6f7,
            ..base
        },
        "Catppuccin Latte" => Theme {
            background: 0xeff1f5,
            panel: 0xffffff,
            sidebar: 0xe6e9ef,
            raised: 0xdce0e8,
            foreground: 0x4c4f69,
            muted: 0x6c6f85,
            accent: 0x1e66f5,
            selection: 0xccd0da,
            border: 0xccd0da,
            red: 0xd20f39,
            green: 0x40a02b,
            yellow: 0xdf8e1d,
            blue: 0x1e66f5,
            purple: 0x8839ef,
            ..base
        },
        "Tokyo Night" => Theme {
            background: 0x1a1b26,
            panel: 0x222436,
            sidebar: 0x16161e,
            raised: 0x292e42,
            foreground: 0xc0caf5,
            muted: 0x828bb8,
            accent: 0x7aa2f7,
            selection: 0x33467c,
            border: 0x292e42,
            red: 0xf7768e,
            green: 0x9ece6a,
            yellow: 0xe0af68,
            blue: 0x7aa2f7,
            purple: 0xbb9af7,
            ..base
        },
        "Gruvbox Dark" => Theme {
            background: 0x1d2021,
            panel: 0x282828,
            sidebar: 0x181a1b,
            raised: 0x3c3836,
            foreground: 0xebdbb2,
            muted: 0xa89984,
            accent: 0xfabd2f,
            selection: 0x504945,
            border: 0x3c3836,
            red: 0xfb4934,
            green: 0xb8bb26,
            yellow: 0xfabd2f,
            blue: 0x83a598,
            purple: 0xd3869b,
            ..base
        },
        "Nord" => Theme {
            background: 0x2e3440,
            panel: 0x353c4a,
            sidebar: 0x272c36,
            raised: 0x434c5e,
            foreground: 0xeceff4,
            muted: 0x9aa5b8,
            accent: 0x88c0d0,
            selection: 0x4c566a,
            border: 0x434c5e,
            red: 0xbf616a,
            green: 0xa3be8c,
            yellow: 0xebcb8b,
            blue: 0x81a1c1,
            purple: 0xb48ead,
            ..base
        },
        "Rosé Pine" => Theme {
            background: 0x191724,
            panel: 0x1f1d2e,
            sidebar: 0x14121d,
            raised: 0x26233a,
            foreground: 0xe0def4,
            muted: 0x908caa,
            accent: 0xc4a7e7,
            selection: 0x403d52,
            border: 0x26233a,
            red: 0xeb6f92,
            green: 0x9ccfd8,
            yellow: 0xf6c177,
            blue: 0x31748f,
            purple: 0xc4a7e7,
            ..base
        },
        "Kanagawa" => Theme {
            background: 0x1f1f28,
            panel: 0x262632,
            sidebar: 0x181820,
            raised: 0x363646,
            foreground: 0xdcd7ba,
            muted: 0x938aa9,
            accent: 0x7e9cd8,
            selection: 0x2d4f67,
            border: 0x363646,
            red: 0xe82424,
            green: 0x98bb6c,
            yellow: 0xe6c384,
            blue: 0x7e9cd8,
            purple: 0x957fb8,
            ..base
        },
        "Matte Black" => Theme {
            background: 0x121212,
            panel: 0x1a1a1a,
            sidebar: 0x0d0d0d,
            raised: 0x242424,
            foreground: 0xeaeaea,
            muted: 0x8e8e93,
            accent: 0xffd60a,
            selection: 0x38383a,
            border: 0x28282a,
            red: 0xff453a,
            green: 0x30d158,
            yellow: 0xffd60a,
            blue: 0x64d2ff,
            purple: 0xbf5af2,
            ..base
        },
        "Charcoal Dark" => Theme {
            background: 0x1f1f1f,
            panel: 0x242424,
            sidebar: 0x181818,
            raised: 0x2c2c2c,
            foreground: 0xe5e5e5,
            muted: 0xa4a4a4,
            accent: 0x2392eb,
            selection: 0x2b4b6b,
            border: 0x404040,
            red: 0xf44747,
            green: 0x73d936,
            yellow: 0xe5c07b,
            blue: 0x2392eb,
            purple: 0xc678dd,
            ..base
        },
        _ => return None,
    };
    Some(t)
}

const BUILTIN_THEME_NAMES: &[&str] = &[
    "Charcoal Dark",
    "Catppuccin Mocha",
    "Catppuccin Latte",
    "Tokyo Night",
    "Gruvbox Dark",
    "Nord",
    "Rosé Pine",
    "Kanagawa",
    "Matte Black",
];

pub fn available_fonts() -> Vec<String> {
    #[cfg(target_os = "android")]
    {
        vec!["sans-serif".into(), "serif".into(), "monospace".into()]
    }
    #[cfg(all(
        not(target_os = "android"),
        not(target_os = "macos"),
        not(target_os = "windows")
    ))]
    {
        let mut set = std::collections::BTreeSet::new();
        if let Ok(output) = std::process::Command::new("fc-list")
            .args([":", "family"])
            .output()
            && output.status.success()
        {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                for part in line.split(',') {
                    let name = part.trim().replace("\\-", "-");
                    if !name.is_empty() && !name.starts_with('.') {
                        set.insert(name);
                    }
                }
            }
        }
        set.into_iter().collect()
    }

    #[cfg(target_os = "windows")]
    {
        let mut set =
            std::collections::BTreeSet::from(["Segoe UI".to_owned(), "Consolas".to_owned()]);
        use windows_sys::Win32::System::Registry::*;
        let path = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts\0"
            .encode_utf16()
            .collect::<Vec<_>>();
        for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
            unsafe {
                let mut key = std::ptr::null_mut();
                if RegOpenKeyExW(root, path.as_ptr(), 0, KEY_QUERY_VALUE, &mut key) != 0 {
                    continue;
                }
                for index in 0..100000 {
                    let mut name = [0u16; 1024];
                    let mut len = name.len() as u32;
                    if RegEnumValueW(
                        key,
                        index,
                        name.as_mut_ptr(),
                        &mut len,
                        std::ptr::null(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    ) != 0
                    {
                        break;
                    }
                    let display = String::from_utf16_lossy(&name[..len as usize]);
                    for family in display.split(" (").next().unwrap_or_default().split(" & ") {
                        if !family.is_empty() {
                            set.insert(family.to_owned());
                        }
                    }
                }
                RegCloseKey(key);
            }
        }
        set.into_iter().collect()
    }

    #[cfg(target_os = "macos")]
    {
        let mut set = std::collections::BTreeSet::new();
        for base in [
            "SF Pro Display",
            "SF Pro Text",
            "SF Mono",
            "New York",
            "Helvetica Neue",
            "Avenir Next",
            "Menlo",
            "Inter",
            "JetBrains Mono",
        ] {
            set.insert(base.to_owned());
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        for dir in [PathBuf::from("/Library/Fonts"), home.join("Library/Fonts")] {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for entry in rd.flatten() {
                    let path = entry.path();
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        let clean = stem.split('-').next().unwrap_or(stem).trim();
                        if !clean.is_empty() && !clean.starts_with('.') {
                            set.insert(clean.to_owned());
                        }
                    }
                }
            }
        }
        set.into_iter().collect()
    }
}

pub fn builtin_theme_entries() -> Vec<ThemeEntry> {
    BUILTIN_THEME_NAMES
        .iter()
        .filter_map(|&name| {
            let t = builtin_theme(name)?;
            Some(ThemeEntry {
                name: name.to_owned(),
                background: t.background,
                panel: t.panel,
                accent: t.accent,
                green: t.green,
                foreground: t.foreground,
                builtin: true,
            })
        })
        .collect()
}

static PREVIEWS: std::sync::Mutex<Vec<(Option<String>, Theme)>> = std::sync::Mutex::new(Vec::new());

pub fn preview_theme(name: Option<&str>) -> Option<Theme> {
    PREVIEWS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(n, _)| n.as_deref() == name)
        .map(|(_, t)| t.clone())
        .or_else(|| name.and_then(builtin_theme))
}

pub fn available_themes() -> Vec<ThemeEntry> {
    let entries = scan_themes();
    let system = Theme::load_with_overrides(None, None, None);
    let mut previews = vec![(None, system.clone())];
    for entry in &entries {
        let t = Theme::load_with_overrides(Some(&entry.name), None, Some(system.font_size));
        previews.push((Some(entry.name.clone()), t));
    }
    *PREVIEWS.lock().unwrap_or_else(|e| e.into_inner()) = previews;
    entries
}

fn scan_themes() -> Vec<ThemeEntry> {
    #[cfg_attr(target_os = "android", allow(unused_mut))]
    let mut entries = builtin_theme_entries();

    #[cfg(target_os = "macos")]
    {
        let dark = Theme::macos_dark();
        let light = Theme::macos_light();
        entries.insert(
            0,
            ThemeEntry {
                name: "macOS Light".into(),
                background: light.background,
                panel: light.panel,
                accent: light.accent,
                green: light.green,
                foreground: light.foreground,
                builtin: true,
            },
        );
        entries.insert(
            0,
            ThemeEntry {
                name: "macOS Dark".into(),
                background: dark.background,
                panel: dark.panel,
                accent: dark.accent,
                green: dark.green,
                foreground: dark.foreground,
                builtin: true,
            },
        );
        entries
    }

    #[cfg(target_os = "windows")]
    {
        let dark = Theme::windows_dark();
        let light = Theme::windows_light();
        entries.insert(
            0,
            ThemeEntry {
                name: "Windows Light".into(),
                background: light.background,
                panel: light.panel,
                accent: light.accent,
                green: light.green,
                foreground: light.foreground,
                builtin: true,
            },
        );
        entries.insert(
            0,
            ThemeEntry {
                name: "Windows Dark".into(),
                background: dark.background,
                panel: dark.panel,
                accent: dark.accent,
                green: dark.green,
                foreground: dark.foreground,
                builtin: true,
            },
        );
        entries
    }

    #[cfg(target_os = "android")]
    {
        let dark = Theme::android_dark();
        let light = Theme::android_light();
        entries.insert(
            0,
            ThemeEntry {
                name: "Android Light".into(),
                background: light.background,
                panel: light.panel,
                accent: light.accent,
                green: light.green,
                foreground: light.foreground,
                builtin: true,
            },
        );
        entries.insert(
            0,
            ThemeEntry {
                name: "Android Dark".into(),
                background: dark.background,
                panel: dark.panel,
                accent: dark.accent,
                green: dark.green,
                foreground: dark.foreground,
                builtin: true,
            },
        );
        entries
    }
    #[cfg(all(
        not(target_os = "android"),
        not(target_os = "macos"),
        not(target_os = "windows")
    ))]
    {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| home.join(".config"));
        let mut seen: std::collections::HashSet<String> =
            entries.iter().map(|e| e.name.to_lowercase()).collect();
        let mut omarchy = Vec::new();
        for root in [
            config.join("omarchy/themes"),
            PathBuf::from("/usr/share/omarchy/themes"),
        ] {
            let Ok(rd) = fs::read_dir(&root) else {
                continue;
            };
            for item in rd.flatten() {
                let name = item.file_name().to_string_lossy().to_string();
                let colors_path = item.path().join("colors.toml");
                if !colors_path.is_file() || !seen.insert(name.to_lowercase()) {
                    continue;
                }
                let Ok(text) = fs::read_to_string(&colors_path) else {
                    continue;
                };
                let values = parse_colors_toml(&text);
                let bg = values.get("background").copied().unwrap_or(0x181818);
                omarchy.push(ThemeEntry {
                    name,
                    background: bg,
                    panel: values.get("lighter_background").copied().unwrap_or(bg),
                    accent: values.get("accent").copied().unwrap_or(0xffd60a),
                    green: values
                        .get("bright_green")
                        .or_else(|| values.get("green"))
                        .copied()
                        .unwrap_or(0x73d936),
                    foreground: values.get("foreground").copied().unwrap_or(0xe4e4ef),
                    builtin: false,
                });
            }
        }
        omarchy.sort_by_key(|a| a.name.to_lowercase());
        entries.extend(omarchy);
        entries
    }
}

/// Fingerprint of the active system theme so we only reload when it actually changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeStamp {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "android"))]
    dark_mode: bool,
    #[cfg(target_os = "windows")]
    accent: Option<u32>,
    #[cfg(all(
        not(target_os = "macos"),
        not(target_os = "windows"),
        not(target_os = "android")
    ))]
    modified: Option<SystemTime>,
    #[cfg(all(
        not(target_os = "macos"),
        not(target_os = "windows"),
        not(target_os = "android")
    ))]
    canonical: Option<PathBuf>,
}

impl ThemeStamp {
    pub fn current(path: &Path) -> Self {
        #[cfg(target_os = "macos")]
        {
            let _ = path;
            Self {
                dark_mode: macos_is_dark_mode(),
            }
        }
        #[cfg(target_os = "windows")]
        {
            let _ = path;
            Self {
                dark_mode: windows_is_dark_mode(),
                accent: windows_accent_color(),
            }
        }
        #[cfg(target_os = "android")]
        {
            let _ = path;
            Self {
                dark_mode: android_is_dark_mode(),
            }
        }
        #[cfg(all(
            not(target_os = "macos"),
            not(target_os = "windows"),
            not(target_os = "android")
        ))]
        {
            let canonical = fs::canonicalize(path).ok();
            let modified = fs::metadata(path).and_then(|m| m.modified()).ok();
            Self {
                modified,
                canonical,
            }
        }
    }
}

impl Theme {
    pub fn load_with_overrides(
        theme_override: Option<&str>,
        font_override: Option<&str>,
        font_size_override: Option<f32>,
    ) -> Self {
        #[cfg(target_os = "macos")]
        let mut theme = {
            if let Some(name) = theme_override {
                match name {
                    "macOS Dark" => Self::macos_dark(),
                    "macOS Light" => Self::macos_light(),
                    other => builtin_theme(other).unwrap_or_else(|| {
                        if macos_is_dark_mode() {
                            Self::macos_dark()
                        } else {
                            Self::macos_light()
                        }
                    }),
                }
            } else if macos_is_dark_mode() {
                Self::macos_dark()
            } else {
                Self::macos_light()
            }
        };

        #[cfg(target_os = "windows")]
        let mut theme = {
            if let Some(name) = theme_override {
                match name {
                    "Windows Dark" => Self::windows_dark(),
                    "Windows Light" => Self::windows_light(),
                    other => builtin_theme(other)
                        .map(|mut t| {
                            t.font = "Segoe UI".into();
                            t.prose_font = "Segoe UI".into();
                            t.radius = 6.;
                            t
                        })
                        .unwrap_or_else(|| {
                            if windows_is_dark_mode() {
                                Self::windows_dark()
                            } else {
                                Self::windows_light()
                            }
                        }),
                }
            } else if windows_is_dark_mode() {
                Self::windows_dark()
            } else {
                Self::windows_light()
            }
        };

        #[cfg(target_os = "android")]
        let mut theme = {
            let mut t = if let Some(name) = theme_override {
                match name {
                    "Android Dark" => Self::android_dark(),
                    "Android Light" => Self::android_light(),
                    other => builtin_theme(other).unwrap_or_else(|| {
                        if android_is_dark_mode() {
                            Self::android_dark()
                        } else {
                            Self::android_light()
                        }
                    }),
                }
            } else if android_is_dark_mode() {
                Self::android_dark()
            } else {
                Self::android_light()
            };
            t.font = "sans-serif".into();
            t.prose_font = "sans-serif".into();
            t.radius = 10.0;
            t
        };

        #[cfg(all(
            not(target_os = "macos"),
            not(target_os = "android"),
            not(target_os = "windows")
        ))]
        let mut theme = {
            let mut t = if let Some(name) = theme_override
                && let Some(built) = builtin_theme(name)
            {
                built
            } else {
                let mut t = Self::default();
                let source = theme_override
                    .and_then(find_theme_colors_path)
                    .unwrap_or_else(theme_source_path);
                if let Ok(text) = fs::read_to_string(source) {
                    let values = parse_colors_toml(&text);
                    let get =
                        |key: &str, fallback: u32| values.get(key).copied().unwrap_or(fallback);
                    t.background = get("background", t.background);
                    t.panel = t.background;
                    t.sidebar = get("dark_background", t.sidebar);
                    t.raised = get("lighter_background", t.raised);
                    t.foreground = get("foreground", t.foreground);
                    t.muted = get("dark_foreground", get("muted", t.muted));
                    t.accent = get("accent", t.accent);
                    t.selection = get("selection", t.selection);
                    t.border = t.raised;
                    t.red = get("bright_red", get("red", t.red));
                    t.green = get("bright_green", get("green", t.green));
                    t.yellow = get("bright_yellow", get("yellow", t.yellow));
                    t.blue = get("bright_blue", get("blue", get("cyan", t.blue)));
                    t.purple = get("bright_magenta", get("magenta", t.purple));
                }
                t
            };
            if let Some((mono, sans, radius)) = SYSTEM_FONTS.get() {
                t.font = mono.clone();
                t.prose_font = sans.clone();
                if let Some(radius) = radius {
                    t.radius = *radius;
                }
            }
            t
        };

        if let Some(f) = font_override.map(str::trim).filter(|s| !s.is_empty()) {
            theme.font = f.to_owned();
        }

        #[cfg(any(target_os = "macos", target_os = "android", target_os = "windows"))]
        {
            theme.font_size = font_size_override
                .unwrap_or(if cfg!(target_os = "android") {
                    15.0
                } else {
                    DEFAULT_TEXT_SIZE
                })
                .clamp(12.0, 22.0);
        }
        #[cfg(all(
            not(target_os = "macos"),
            not(target_os = "android"),
            not(target_os = "windows")
        ))]
        {
            theme.font_size = font_size_override
                .unwrap_or_else(detect_omarchy_font_size)
                .clamp(12.0, 22.0);
        }

        theme
    }
}

struct ThemeCrossfade {
    from: Theme,
    to: Theme,
    started: std::time::Instant,
    duration_secs: f32,
}

fn srgb_to_linear(u: u8) -> f32 {
    let c = u as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(l: f32) -> u8 {
    let c = l.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

fn lerp_hex_linear(a: u32, b: u32, t: f32) -> u32 {
    if a == b {
        return b;
    }
    let mix = |shift: u32| -> u32 {
        let la = srgb_to_linear(((a >> shift) & 0xff) as u8);
        let lb = srgb_to_linear(((b >> shift) & 0xff) as u8);
        u32::from(linear_to_srgb(la + (lb - la) * t))
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

fn theme_colors_eq(a: &Theme, b: &Theme) -> bool {
    a.background == b.background
        && a.panel == b.panel
        && a.sidebar == b.sidebar
        && a.raised == b.raised
        && a.foreground == b.foreground
        && a.muted == b.muted
        && a.accent == b.accent
        && a.selection == b.selection
        && a.border == b.border
        && a.red == b.red
        && a.green == b.green
        && a.yellow == b.yellow
        && a.blue == b.blue
        && a.purple == b.purple
}

fn lerp_theme(from: &Theme, to: &Theme, t: f32) -> Theme {
    Theme {
        background: lerp_hex_linear(from.background, to.background, t),
        panel: lerp_hex_linear(from.panel, to.panel, t),
        sidebar: lerp_hex_linear(from.sidebar, to.sidebar, t),
        raised: lerp_hex_linear(from.raised, to.raised, t),
        foreground: lerp_hex_linear(from.foreground, to.foreground, t),
        muted: lerp_hex_linear(from.muted, to.muted, t),
        accent: lerp_hex_linear(from.accent, to.accent, t),
        selection: lerp_hex_linear(from.selection, to.selection, t),
        border: lerp_hex_linear(from.border, to.border, t),
        red: lerp_hex_linear(from.red, to.red, t),
        green: lerp_hex_linear(from.green, to.green, t),
        yellow: lerp_hex_linear(from.yellow, to.yellow, t),
        blue: lerp_hex_linear(from.blue, to.blue, t),
        purple: lerp_hex_linear(from.purple, to.purple, t),
        radius: to.radius,
        font: to.font.clone(),
        prose_font: to.prose_font.clone(),
        font_size: to.font_size,
    }
}

thread_local! {
    // Share the immutable palette instead of locking and allocating a font string
    // for every element in every frame.
    static THEME: RefCell<Rc<Theme>> = RefCell::new(Rc::new(Theme::default()));
    static THEME_CROSSFADE: RefCell<Option<ThemeCrossfade>> = const { RefCell::new(None) };
}

pub fn palette() -> Rc<Theme> {
    THEME.with(|theme| Rc::clone(&theme.borrow()))
}

fn set_theme_immediate(theme: Theme) {
    #[cfg(target_os = "android")]
    {
        let bg = theme.background;
        let luma = (((bg >> 16) & 0xff) as f32 * 0.299)
            + (((bg >> 8) & 0xff) as f32 * 0.587)
            + ((bg & 0xff) as f32 * 0.114);
        crate::android_bridge::set_light_system_bars(luma > 128.0);
    }
    THEME.with(|current| *current.borrow_mut() = Rc::new(theme));
}

pub fn apply(theme: Theme) {
    THEME_CROSSFADE.with(|slot| *slot.borrow_mut() = None);
    set_theme_immediate(theme);
}

/// Smoothly crossfades theme colors in linear sRGB space,
/// falling back to an immediate swap when reduced motion is active or colors match.
pub fn apply_animated(theme: Theme) {
    let current = palette();
    if crate::motion::reduced_motion() || theme_colors_eq(&current, &theme) {
        apply(theme);
        return;
    }
    let from = (*current).clone();
    // Immediately apply non-color properties (font, font_size, radius) while crossfading colors.
    let initial = lerp_theme(&from, &theme, 0.0);
    set_theme_immediate(initial);
    THEME_CROSSFADE.with(|slot| {
        *slot.borrow_mut() = Some(ThemeCrossfade {
            from,
            to: theme,
            started: std::time::Instant::now(),
            duration_secs: 0.18,
        });
    });
}

/// Advances an active theme crossfade. Returns `true` if the theme changed this tick.
pub fn tick_transition() -> bool {
    THEME_CROSSFADE.with(|slot| {
        let mut guard = slot.borrow_mut();
        let Some(xf) = guard.as_ref() else {
            return false;
        };
        let elapsed = xf.started.elapsed().as_secs_f32();
        let raw = (elapsed / xf.duration_secs).clamp(0.0, 1.0);
        if raw >= 1.0 || crate::motion::reduced_motion() {
            let final_theme = xf.to.clone();
            *guard = None;
            drop(guard);
            set_theme_immediate(final_theme);
            return true;
        }
        // Smooth exponential ease-out curve.
        let eased = 1.0 - (1.0 - raw).powi(3);
        let blended = lerp_theme(&xf.from, &xf.to, eased);
        drop(guard);
        set_theme_immediate(blended);
        true
    })
}

pub fn is_transitioning() -> bool {
    THEME_CROSSFADE.with(|slot| slot.borrow().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_omarchy_colors_toml() {
        let toml = r##"
            # Theme comment
            accent = "#7aa2f7"
            background = "#1a1b26"
            foreground = "#c0caf5"
            color2 = "#9ece6a"
        "##;
        let parsed = parse_colors_toml(toml);
        assert_eq!(parsed.get("accent"), Some(&0x7aa2f7));
        assert_eq!(parsed.get("background"), Some(&0x1a1b26));
        assert_eq!(parsed.get("foreground"), Some(&0xc0caf5));
        assert_eq!(parsed.get("color2"), Some(&0x9ece6a));
    }

    #[test]
    fn android_light_and_dark_themes_have_distinct_luminance() {
        let luma = |c: u32| {
            (((c >> 16) & 0xff) as f32 * 0.299)
                + (((c >> 8) & 0xff) as f32 * 0.587)
                + ((c & 0xff) as f32 * 0.114)
        };
        let dark = Theme::android_dark();
        let light = Theme::android_light();
        assert!(luma(dark.background) < 64.0);
        assert!(luma(dark.foreground) > 200.0);
        assert!(luma(light.background) > 220.0);
        assert!(luma(light.foreground) < 64.0);
    }

    #[test]
    fn linear_hex_lerp_preserves_endpoints_and_blends_midpoint() {
        assert_eq!(lerp_hex_linear(0x000000, 0xffffff, 0.0), 0x000000);
        assert_eq!(lerp_hex_linear(0x000000, 0xffffff, 1.0), 0xffffff);
        let mid = lerp_hex_linear(0x000000, 0xffffff, 0.5);
        // Linear midpoint 0.5 encodes to ~0xbc in sRGB (brighter than naive 0x80).
        let r = (mid >> 16) & 0xff;
        assert!((0xb8..=0xc0).contains(&r), "got {r:#x}");
    }
}

#[cfg(windows)]
pub(crate) fn has_cascadia() -> bool {
    static HAS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let mut dirs = Vec::new();
        if let Some(root) = std::env::var_os("WINDIR").or_else(|| std::env::var_os("SystemRoot")) {
            dirs.push(PathBuf::from(root).join("Fonts"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join(r"Microsoft\Windows\Fonts"));
        }
        dirs.into_iter().any(|dir| {
            ["CascadiaMono.ttf", "CascadiaMonoPL.ttf", "CascadiaCode.ttf"]
                .iter()
                .any(|f| dir.join(f).is_file())
        })
    });
    *HAS
}
