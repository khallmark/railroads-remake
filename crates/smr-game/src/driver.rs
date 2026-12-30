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
    Metal,
}

static ACTIVE: OnceLock<Driver> = OnceLock::new();

pub(crate) fn is_metal() -> bool {
    ACTIVE.get() == Some(&Driver::Metal)
}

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
            Self::Metal => "Native Metal",
        }
    }

    pub fn description(self) -> [&'static str; 2] {
        match self {
            Self::OpenGl => ["Uses Apple's built-in graphics driver.", "No translation, but a legacy API."],
            Self::Metal => ["Direct Metal rendering, no translation.", "No MSAA or depth-based effects."],
            Self::Angle => ["Runs GL shaders on Metal.", "Translation can add overhead."],
        }
    }

    fn resolve(saved: Option<Self>, angle_available: bool) -> Self {
        match saved {
            Some(Self::OpenGl) => Self::OpenGl,
            Some(Self::Angle) if angle_available => Self::Angle,
            _ => Self::Metal,
        }
    }

    pub fn choices() -> &'static [Self] {
        static CHOICES: OnceLock<&[Driver]> = OnceLock::new();
        CHOICES.get_or_init(|| {
            if mq::native::angle_dir().is_some() { &[Self::Metal, Self::Angle, Self::OpenGl] } else { &[Self::Metal, Self::OpenGl] }
        })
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
                Some("metal") => Some(Self::Metal),
                _ => saved,
            };
            let active = Self::resolve(requested, Self::choices().contains(&Self::Angle));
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
        assert_eq!(Driver::resolve(None, true), Metal);
        assert_eq!(Driver::resolve(Some(Metal), false), Metal);
        assert_eq!(Driver::resolve(Some(OpenGl), true), OpenGl);
        assert_eq!(Driver::resolve(Some(Angle), true), Angle);
        assert_eq!(Driver::resolve(Some(Angle), false), Metal);
    }
}
