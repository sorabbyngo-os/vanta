//! Read-only GeoClue2 system location-service integration.
//!
//! This module only reads Manager properties. It does not create or start
//! GeoClue clients, register an authorization agent, or request a location.

use serde::de::DeserializeOwned;
use zbus::{Connection, Proxy};

const GEOCLUE_BUS: &str = "org.freedesktop.GeoClue2";
const MANAGER_PATH: &str = "/org/freedesktop/GeoClue2/Manager";
const MANAGER_INTERFACE: &str = "org.freedesktop.GeoClue2.Manager";

#[derive(Debug, Clone)]
pub struct GeolocationSnapshot {
    /// Whether at least one GeoClue client is currently using location.
    pub in_use: bool,

    /// Maximum accuracy level currently available from GeoClue.
    ///
    /// This is a service capability, not the accuracy of a location fix.
    pub available_accuracy_level: u32,
}

async fn property<T>(proxy: &Proxy<'_>, name: &str) -> Result<T, String>
where
    T: DeserializeOwned + zbus::zvariant::Type,
{
    proxy
        .get_property(name)
        .await
        .map_err(|error| format!("{name}: {error}"))
}

pub(crate) async fn read_geolocation_snapshot(
    connection: &Connection,
) -> Result<GeolocationSnapshot, String> {
    let manager = Proxy::new(connection, GEOCLUE_BUS, MANAGER_PATH, MANAGER_INTERFACE)
        .await
        .map_err(|error| format!("GeoClue2 Manager: {error}"))?;

    let in_use = property(&manager, "InUse").await?;
    let available_accuracy_level = property(&manager, "AvailableAccuracyLevel").await?;

    Ok(GeolocationSnapshot {
        in_use,
        available_accuracy_level,
    })
}
