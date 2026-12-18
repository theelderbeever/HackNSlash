mod config;
mod duel;

use std::path::PathBuf;

use anyhow::{Result, bail};
use bevy::{
    prelude::*,
    window::{PresentMode, WindowResolution},
};
use clap::Parser;
use hns_ai::AiPlugin;
use hns_combat::CombatPlugin;
use hns_player::{CameraSettings, PlayerPlugin};
use hns_presentation::PresentationPlugin;

use crate::{config::Config, duel::DuelPlugin};

/// Isometric action game with combo-driven combat.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// TOML file whose values override the built-in settings.
    #[arg(long)]
    config: Option<PathBuf>,
    /// Watch two AI fighters instead of playing.
    #[arg(long)]
    spectate: bool,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let config = Config::load(cli.config.as_deref())?;

    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title: "Hack'N'Slash".into(),
            resolution: WindowResolution::new(config.window.width, config.window.height),
            present_mode: PresentMode::AutoVsync,
            ..default()
        }),
        ..default()
    }))
    .insert_resource(ClearColor(Color::srgb(0.07, 0.08, 0.1)))
    .add_plugins((
        CombatPlugin,
        AiPlugin,
        DuelPlugin {
            settings: config.duel,
            spectate: cli.spectate,
        },
        PlayerPlugin {
            camera: CameraSettings {
                view_height: config.camera.view_height,
                follow_rate: config.camera.follow_rate,
                shake: config.camera.shake,
                shake_decay: config.camera.shake_decay,
            },
        },
        PresentationPlugin,
    ));
    app.world_mut()
        .resource_mut::<Time<Virtual>>()
        .set_relative_speed_f64(config.simulation.pace.get());
    let exit = app.run();
    if exit.is_error() {
        bail!("the game exited with an error");
    }
    Ok(())
}
