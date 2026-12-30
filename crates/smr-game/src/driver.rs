//! Resolve the preference once, before creating the window. A pending selection
//! must never change the API used by resources in the current process.
use macroquad::miniquad as mq;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Driver {
    OpenGl,
    Angle,
}

static ACTIVE: OnceLock<Driver> = OnceLock::new();

impl Driver {
    // A newer build may have saved a backend this version doesn't know.
    // Ignore that field alone so the rest of the preferences survive.
    pub fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Self>, D::Error> {
        Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).ok())
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::OpenGl if cfg!(target_os = "ios") => "OpenGL ES 3",
            Self::OpenGl => "OpenGL",
            Self::Angle => "ANGLE (Metal)",
        }
    }

    pub fn description(self) -> [&'static str; 2] {
        match self {
            Self::OpenGl => ["Uses Apple's built-in graphics driver.", "No translation, but a legacy API."],
            Self::Angle => ["Runs GL shaders on Metal.", "Translation can add overhead."],
        }
    }

    fn resolve(saved: Option<Self>, angle_available: bool, prefer_angle: bool) -> Self {
        match saved {
            Some(Self::OpenGl) => Self::OpenGl,
            Some(Self::Angle) if angle_available => Self::Angle,
            None if angle_available && prefer_angle => Self::Angle,
            _ => Self::OpenGl,
        }
    }

    pub fn choices() -> &'static [Self] {
        static CHOICES: OnceLock<&[Driver]> = OnceLock::new();
        CHOICES.get_or_init(|| if mq::native::angle_dir().is_some() { &[Self::OpenGl, Self::Angle] } else { &[Self::OpenGl] })
    }

    pub fn active() -> Self {
        *ACTIVE.get().expect("driver selected before the window opens")
    }

    pub fn start(saved: Option<Self>) -> Self {
        *ACTIVE.get_or_init(|| {
            let requested = std::env::args().skip_while(|a| a != "--driver").nth(1);
            let requested = match requested.as_deref() {
                Some("opengl") => Some(Self::OpenGl),
                Some("angle") => Some(Self::Angle),
                _ => saved,
            };
            let prefer_angle = cfg!(target_os = "ios") || std::env::var_os("SMR_ANGLE_DIR").is_some();
            let active = Self::resolve(requested, Self::choices().contains(&Self::Angle), prefer_angle);
            if requested.is_some_and(|d| d != active) {
                eprintln!("Requested driver unavailable in this build");
            }
            eprintln!("Graphics driver: {}", active.name());
            active
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Driver::{self, *};

    #[test]
    fn saved_driver_overrides_defaults_and_missing_angle_falls_back() {
        assert_eq!(Driver::resolve(None, true, true), Angle);
        assert_eq!(Driver::resolve(None, true, false), OpenGl);
        assert_eq!(Driver::resolve(Some(OpenGl), true, true), OpenGl);
        assert_eq!(Driver::resolve(Some(Angle), true, false), Angle);
        assert_eq!(Driver::resolve(Some(Angle), false, true), OpenGl);
    }
}
