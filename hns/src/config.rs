use std::path::Path;

use anyhow::{Context, Result};
use figment::{
    Figment,
    providers::{Env, Format, Toml},
};
use serde::Deserialize;

const BUILT_IN: &str = include_str!("../hns.toml");

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub window: Window,
    pub camera: Camera,
    pub duel: Duel,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    pub view_height: f32,
    pub follow_rate: f32,
    pub shake: f32,
    pub shake_decay: f32,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Duel {
    pub arena_radius: f32,
    /// Metres between the fighters at the start of a round.
    pub separation: f32,
    pub rematch_seconds: f32,
}

impl Config {
    /// Layers `file`, then `HNS_` environment variables, over the built-in settings.
    pub fn load(file: Option<&Path>) -> Result<Self> {
        let mut figment = Figment::from(Toml::string(BUILT_IN));
        if let Some(file) = file {
            figment = figment.merge(Toml::file_exact(file));
        }
        figment
            .merge(Env::prefixed("HNS_").split("__"))
            .extract()
            .context("invalid configuration")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_settings_are_complete() {
        Config::load(None).unwrap();
    }
}
