use bevy::prelude::FloatExt;
use serde::Deserialize;
use thiserror::Error;

#[derive(Debug, Error, PartialEq)]
#[non_exhaustive]
pub enum QuantityError {
    #[error("{0} is not a finite number greater than or equal to zero")]
    Length(f32),
    #[error("{0} is not an angle above 0 and up to 180 degrees")]
    HalfArc(f32),
    #[error("{0} is not a share from 0 to 1")]
    Share(f32),
    #[error("window {from}..{until} is empty")]
    EmptyWindow { from: u16, until: u16 },
}

/// A finite, non-negative amount.
///
/// ```
/// use hns_combat::Length;
///
/// assert_eq!(Length::try_from(1.5).unwrap().get(), 1.5);
/// assert!(Length::try_from(-1.0).is_err());
/// assert!(Length::try_from(f32::NAN).is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f32")]
pub struct Length(f32);

impl Length {
    pub fn get(self) -> f32 {
        self.0
    }
}

/// A fraction of a whole, from 0 to 1.
///
/// ```
/// use hns_combat::{Length, Share};
///
/// let half = Share::try_from(0.5).unwrap();
/// assert_eq!(Length::try_from(8.0).unwrap().scaled(half).get(), 4.0);
/// assert!(Share::try_from(1.5).is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f32")]
pub struct Share(f32);

impl Share {
    pub fn get(self) -> f32 {
        self.0
    }

    /// How much of `whole` is covered by `part`, capped at all of it.
    pub(crate) fn of(part: f32, whole: Length) -> Self {
        if whole.0 > 0.0 {
            Self((part / whole.0).clamp(0.0, 1.0))
        } else {
            Self(1.0)
        }
    }

    /// Goes from `self` to the whole as `progress` does from none to all.
    pub(crate) fn rising(self, progress: Share) -> Self {
        Self(self.0.lerp(1.0, progress.0))
    }
}

impl TryFrom<f32> for Share {
    type Error = QuantityError;

    fn try_from(value: f32) -> Result<Self, Self::Error> {
        if (0.0..=1.0).contains(&value) {
            Ok(Self(value))
        } else {
            Err(QuantityError::Share(value))
        }
    }
}

impl Length {
    pub fn scaled(self, share: Share) -> Self {
        Self(self.0 * share.0)
    }
}

impl TryFrom<f32> for Length {
    type Error = QuantityError;

    fn try_from(value: f32) -> Result<Self, Self::Error> {
        if value.is_finite() && value >= 0.0 {
            Ok(Self(value))
        } else {
            Err(QuantityError::Length(value))
        }
    }
}

/// Half the opening of a cone, written in degrees and held in radians.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "f32")]
pub struct HalfArc(f32);

impl HalfArc {
    pub fn radians(self) -> f32 {
        self.0
    }
}

impl TryFrom<f32> for HalfArc {
    type Error = QuantityError;

    fn try_from(degrees: f32) -> Result<Self, Self::Error> {
        if degrees > 0.0 && degrees <= 180.0 {
            Ok(Self(degrees.to_radians()))
        } else {
            Err(QuantityError::HalfArc(degrees))
        }
    }
}

/// A non-empty, half-open span of ticks.
///
/// ```
/// use hns_combat::Window;
///
/// let window = Window::new(4, 6).unwrap();
/// assert!(!window.contains(3));
/// assert!(window.contains(5));
/// assert!(!window.contains(6));
/// assert!(Window::new(6, 6).is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "(u16, u16)")]
pub struct Window {
    from: u16,
    until: u16,
}

impl Window {
    pub fn new(from: u16, until: u16) -> Result<Self, QuantityError> {
        if from < until {
            Ok(Self { from, until })
        } else {
            Err(QuantityError::EmptyWindow { from, until })
        }
    }

    pub fn contains(self, tick: u16) -> bool {
        (self.from..self.until).contains(&tick)
    }

    pub fn until(self) -> u16 {
        self.until
    }
}

impl TryFrom<(u16, u16)> for Window {
    type Error = QuantityError;

    fn try_from((from, until): (u16, u16)) -> Result<Self, Self::Error> {
        Self::new(from, until)
    }
}
