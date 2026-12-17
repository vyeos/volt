//! Icons compiled into the binary, so Volt is a single self-contained exe. Fonts
//! are Windows' own (see `family::look`).

use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, SharedString};

use crate::family::icons::ICONS;

macro_rules! own_icons {
    ($($name:literal),* $(,)?) => {
        /// What only Volt draws, to the same rules as the shared set (docs/DESIGN.md, Icons).
        const OWN_ICONS: &[(&str, &[u8])] = &[
            $((concat!("icons/", $name, ".svg"), include_bytes!(concat!("../assets/icons/", $name, ".svg")))),*
        ];
    };
}

own_icons!(
    "background", "battery", "bolt", "chip", "driver", "external", "fan", "gauge-high", "gauge-low", "gauge-mid",
    "gpu", "graphics", "laptop", "leaf", "minus", "plug", "refresh", "screen", "shield", "tray",
);

/// The app icon, for the tray's panel: `build.rs` renders it from `assets/brand`.
pub const LOGO: &str = "brand/logo.png";
const BRAND: &[(&str, &[u8])] = &[(LOGO, include_bytes!(concat!(env!("OUT_DIR"), "/icon-64.png")))];

fn all() -> impl Iterator<Item = &'static (&'static str, &'static [u8])> {
    ICONS.iter().chain(OWN_ICONS).chain(BRAND)
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(all().find(|(p, _)| *p == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(all().filter(|(p, _)| p.starts_with(path)).map(|(p, _)| SharedString::from(*p)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shared set's rules, for Volt's own: 24 px, strokes of 1.7 with round ends.
    #[test]
    fn own_icons_follow_the_house_rules() {
        for (path, bytes) in OWN_ICONS {
            let svg = std::str::from_utf8(bytes).unwrap();
            for rule in [r#"viewBox="0 0 24 24""#, r#"fill="none""#, r#"stroke-width="1.7""#, r#"stroke-linecap="round""#] {
                assert!(svg.contains(rule), "{path}: {rule}");
            }
            assert!(!ICONS.iter().any(|(p, _)| p == path), "{path} is in the shared set already");
        }
    }

    #[test]
    fn pages_have_their_icons() {
        for page in crate::viewer::Page::ALL {
            let path = format!("icons/{}.svg", page.icon());
            assert!(all().any(|(p, _)| *p == path), "{path}");
        }
    }
}
