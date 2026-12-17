use bevy::math::{Dir2, Vec2};

use crate::{HalfArc, Length};

/// The wedge of ground an attack covers.
///
/// ```
/// use bevy::math::{Dir2, Vec2};
/// use hns_combat::{HalfArc, Length, Strike};
///
/// let strike = Strike {
///     origin: Vec2::ZERO,
///     facing: Dir2::X,
///     reach: Length::try_from(2.0).unwrap(),
///     half_arc: HalfArc::try_from(45.0).unwrap(),
/// };
///
/// assert!(strike.hits(Vec2::new(1.5, 0.0), 0.5));
/// assert!(!strike.hits(Vec2::new(-1.5, 0.0), 0.5));
/// assert!(!strike.hits(Vec2::new(3.0, 0.0), 0.5));
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Strike {
    pub origin: Vec2,
    pub facing: Dir2,
    pub reach: Length,
    pub half_arc: HalfArc,
}

impl Strike {
    /// Whether the wedge touches a body. The body's width widens the arc, so a blade that clips
    /// an edge still counts.
    pub fn hits(&self, target: Vec2, radius: f32) -> bool {
        let offset = target - self.origin;
        let distance = offset.length();
        if distance > self.reach.get() + radius {
            return false;
        }
        if distance <= radius {
            return true;
        }
        let slack = (radius / distance).asin();
        self.facing.angle_to(offset).abs() <= self.half_arc.radians() + slack
    }
}
