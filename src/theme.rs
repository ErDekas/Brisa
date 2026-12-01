//! Temas de color de la ventana de brisa.
// EN Linux/macOS solo se usa el nombre del tema (la ventana es de Windows).
#![cfg_attr(not(any(windows, brisa_check_win)), allow(dead_code))]

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub struct Theme {
    pub name: &'static str,
    /// Barra de título oscura de Windows.
    pub dark: bool,
    pub bg: u32,
    pub block_bg: u32,
    pub fg: u32,
    pub gray: u32,
    pub green: u32,
    pub red: u32,
    pub yellow: u32,
    pub blue: u32,
    pub magenta: u32,
    pub cyan: u32,
}

/// Color en formato COLORREF de Windows (0x00BBGGRR).
const fn rgb(r: u32, g:u32, b:u32) -> u32 {
    r | (g << 8) | (b << 16)
}

pub const THEMES: &[Theme] = &[
    Theme {
        name: "oscuro",
        dark: true,
        bg: rgb(22, 22, 30),
        block_bg: rgb(34, 34, 48),
        fg: rgb(222, 222, 232),
        gray: rgb(110, 112, 135),
        green: rgb(120, 214, 140),
        red: rgb(242, 102, 112),
        yellow: rgb(232, 200, 110),
        blue: rgb(112, 162, 252),
        magenta: rgb(200, 140, 252),
        cyan: rgb(100, 212, 222),
    },
    Theme {
        name: "claro",
        dark: false,
        bg: rgb(250, 250, 250),
        block_bg: rgb(34, 34, 48),
        fg: rgb(34, 36, 46),
        gray: rgb(120, 124, 142),
        green: rgb(26, 135, 66),
        red: rgb(200, 44, 56),
        yellow: rgb(160, 110, 0),
        blue: rgb(28, 96, 214),
        magenta: rgb(136, 64, 196),
        cyan: rgb(0, 126, 146),
    },
    Theme {
        name: "warp",
        dark: true,
        bg: rgb(13, 13, 16),
        block_bg: rgb(28, 29, 35),
        fg: rgb(236, 236, 240),
        gray: rgb(122, 126, 140),
        green: rgb(98, 222, 152),
        red: rgb(255, 96, 96),
        yellow: rgb(255, 200, 92),
        blue: rgb(118, 170, 255),
        magenta: rgb(0, 190, 255),
        cyan: rgb(92, 222, 222),
    },
];

static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// Busca un tema por nombre (admite también los nombres en inglés).
pub fn find(name: &str) -> Option<usize> {
    let n = match name.trim().to_lowercase().as_str() {
        "dark" => "oscuro".to_string(),
        "light" => "claro".to_string(),
        other => other.to_string(),
    };
    THEMES.iter().position(|t| t.name == n)
}

pub fn current() -> &'static Theme {
    &THEMES[CURRENT.load(Relaxed)]
}

pub fn set(i: usize) {
    CURRENT.store(i % THEMES.len(), Relaxed);
}

/// Pasa al siguiente tema y lo devuelve.
pub fn next() -> &'static Theme {
    set(CURRENT.load(Relaxed) + 1);
    current()
}

/// "oscuro, claro, warp"
pub fn names() -> String {
    THEMES.iter().map(|t| t.name).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busca_por_nombre_y_alias() {
        assert_eq!(find("claro"), Some(1));
        assert_eq!(find(" Light "), Some(1));
        assert_eq!(find("dark"), Some(0));
        assert_eq!(find("warp"), Some(2));
        assert_eq!(find("rosa"), None);
    }

    #[test]
    fn rgb_en_formato_windows() {
        assert_eq!(rgb(0x11, 0x22, 0x33), 0x0033_2211);
    }
}
