use std::marker::PhantomData;

use bevy::{
    asset::{AssetLoader, LoadContext, io::Reader},
    prelude::*,
    reflect::TypePath,
};
use serde::de::DeserializeOwned;
use thiserror::Error;

/// An asset written as RON. Invariants belong in its `Deserialize` implementation, so a file that
/// breaks one fails to load instead of reaching the simulation.
pub trait RonAsset: Asset + DeserializeOwned {
    /// File extensions without the leading dot, such as `weapon.ron`.
    const EXTENSIONS: &'static [&'static str];
}

/// Registers a [`RonAsset`] and its loader. Must be added after Bevy's `AssetPlugin`.
///
/// ```
/// use bevy::{prelude::*, reflect::TypePath};
/// use hns_core::{RonAsset, RonAssetPlugin};
/// use serde::Deserialize;
///
/// #[derive(Asset, TypePath, Deserialize)]
/// struct Potion {
///     healing: f32,
/// }
///
/// impl RonAsset for Potion {
///     const EXTENSIONS: &'static [&'static str] = &["potion.ron"];
/// }
///
/// App::new().add_plugins((
///     MinimalPlugins,
///     AssetPlugin::default(),
///     RonAssetPlugin::<Potion>::new(),
/// ));
/// ```
pub struct RonAssetPlugin<A>(PhantomData<fn() -> A>);

impl<A: RonAsset> RonAssetPlugin<A> {
    #[expect(
        clippy::new_without_default,
        reason = "plugins are always built explicitly"
    )]
    pub fn new() -> Self {
        Self(PhantomData)
    }
}

impl<A: RonAsset> Plugin for RonAssetPlugin<A> {
    fn build(&self, app: &mut App) {
        app.init_asset::<A>()
            .register_asset_loader(RonLoader::<A>(PhantomData));
    }
}

#[derive(TypePath)]
struct RonLoader<A: RonAsset>(PhantomData<fn() -> A>);

/// Why a RON asset could not be loaded.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum RonAssetError {
    #[error("could not read asset: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid asset at {0}")]
    Ron(#[from] ron::error::SpannedError),
}

impl<A: RonAsset> AssetLoader for RonLoader<A> {
    type Asset = A;
    type Settings = ();
    type Error = RonAssetError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        _load_context: &mut LoadContext<'_>,
    ) -> Result<A, RonAssetError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        Ok(ron::de::from_bytes(&bytes)?)
    }

    fn extensions(&self) -> &[&str] {
        A::EXTENSIONS
    }
}
