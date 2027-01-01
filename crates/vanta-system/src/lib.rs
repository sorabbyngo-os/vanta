//! System D-Bus integration for Vanta.
//!
//! This crate discovers existing Linux system services. It does not
//! replace or manage those services.

use zbus::Connection;

const DBUS_DESTINATION: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const DBUS_INTERFACE: &str = "org.freedesktop.DBus";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceStatus {
    Available,
    Unavailable,
    Unknown(String),
}

impl ServiceStatus {
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }
}

#[derive(Debug, Clone)]
pub struct ServiceInfo {
    pub name: &'static str,
    pub bus_name: &'static str,
    pub status: ServiceStatus,
}

pub mod bluetooth;
pub mod bluetooth_events;
pub mod geolocation;
pub mod location;
pub mod logind;
pub mod monitor;
pub mod network;
pub mod night_light;
pub mod power;
pub mod power_events;
pub mod storage;
pub mod storage_events;
pub mod storage_state;

#[derive(Debug, Clone)]
pub struct SystemServices {
    pub upower: ServiceInfo,
    pub logind: ServiceInfo,
    pub power_profiles: ServiceInfo,
    pub network_manager: ServiceInfo,
    pub bluez: ServiceInfo,
    pub udisks2: ServiceInfo,
    pub tuned: ServiceInfo,
}

pub struct SystemBus {
    connection: Connection,
}

impl SystemBus {
    /// Connect to the system D-Bus.
    pub fn connect() -> Result<Self, String> {
        let connection = zbus::block_on(Connection::system())
            .map_err(|error| format!("System D-Bus connection failed: {error}"))?;

        Ok(Self { connection })
    }

    /// Check whether a well-known D-Bus name currently has an owner.
    pub fn service_status(&self, bus_name: &'static str) -> ServiceStatus {
        let result = zbus::block_on(self.connection.call_method(
            Some(DBUS_DESTINATION),
            DBUS_PATH,
            Some(DBUS_INTERFACE),
            "NameHasOwner",
            &(bus_name,),
        ));

        match result {
            Ok(reply) => match reply.body().deserialize::<bool>() {
                Ok(true) => ServiceStatus::Available,
                Ok(false) => ServiceStatus::Unavailable,
                Err(error) => ServiceStatus::Unknown(error.to_string()),
            },
            Err(error) => ServiceStatus::Unknown(error.to_string()),
        }
    }

    /// Subscribe to asynchronous NetworkManager events.
    pub fn subscribe_network_events(
        &self,
    ) -> Result<monitor::MonitorReceiver<network::NetworkEvent>, String> {
        network::spawn_network_monitor()
    }

    /// Subscribe to asynchronous BlueZ adapter and device events.
    pub fn subscribe_bluetooth_events(
        &self,
    ) -> Result<monitor::MonitorReceiver<bluetooth_events::BluetoothEvent>, String> {
        bluetooth_events::spawn_bluetooth_monitor()
    }

    pub fn network_snapshot(&self) -> Result<network::NetworkSnapshot, String> {
        zbus::block_on(network::read_network_snapshot(&self.connection))
    }

    pub fn set_networking_enabled(&self, enabled: bool) -> Result<(), String> {
        zbus::block_on(network::set_networking_enabled(&self.connection, enabled))
    }

    pub fn set_wifi_enabled(&self, enabled: bool) -> Result<(), String> {
        zbus::block_on(network::set_wifi_enabled(&self.connection, enabled))
    }

    /// List saved Wi-Fi profiles without retrieving their credentials.
    pub fn saved_wifi_networks(&self) -> Result<Vec<network::SavedWifiNetwork>, String> {
        zbus::block_on(network::list_saved_wifi_networks(&self.connection))
    }

    /// Activate a saved Wi-Fi profile on the specified device.
    pub fn activate_saved_wifi(&self, profile_path: &str, device_path: &str) -> Result<(), String> {
        zbus::block_on(network::activate_saved_wifi(
            &self.connection,
            profile_path,
            device_path,
        ))
    }

    /// Forget a saved Wi-Fi profile.
    pub fn forget_saved_wifi(&self, profile_path: &str) -> Result<(), String> {
        zbus::block_on(network::forget_saved_wifi(&self.connection, profile_path))
    }

    /// Start a WPA-protected Wi-Fi hotspot.
    pub fn start_wifi_hotspot(
        &self,
        device_path: &str,
        ssid: &str,
        password: &str,
    ) -> Result<String, String> {
        zbus::block_on(network::start_wifi_hotspot(
            &self.connection,
            device_path,
            ssid,
            password,
        ))
    }

    /// Find the active NetworkManager connection configured as a Wi-Fi hotspot.
    pub fn active_wifi_hotspot(&self) -> Result<Option<String>, String> {
        zbus::block_on(network::active_wifi_hotspot_path(&self.connection))
    }

    /// Stop a Wi-Fi hotspot by its active NetworkManager connection path.
    pub fn stop_wifi_hotspot(&self, active_connection_path: &str) -> Result<(), String> {
        zbus::block_on(network::stop_wifi_hotspot(
            &self.connection,
            active_connection_path,
        ))
    }

    /// Connect to a hidden Wi-Fi network.
    pub fn connect_hidden_wifi(
        &self,
        device_path: &str,
        ssid: &str,
        password: &str,
    ) -> Result<(), String> {
        zbus::block_on(network::connect_hidden_wifi(
            &self.connection,
            device_path,
            ssid,
            password,
        ))
    }

    pub fn set_wwan_enabled(&self, enabled: bool) -> Result<(), String> {
        zbus::block_on(network::set_wwan_enabled(&self.connection, enabled))
    }

    /// Request a Wi-Fi scan on the specified NetworkManager device.
    pub fn request_wifi_scan(&self, device_path: &str) -> Result<(), String> {
        zbus::block_on(network::request_wifi_scan(&self.connection, device_path))
    }

    /// Read Wi-Fi access points currently known for the specified device.
    pub fn wifi_access_points(
        &self,
        device_path: &str,
    ) -> Result<Vec<network::WifiAccessPoint>, String> {
        zbus::block_on(network::read_wifi_access_points(
            &self.connection,
            device_path,
        ))
    }

    pub fn power_snapshot(&self) -> Result<power::PowerSnapshot, String> {
        zbus::block_on(power::read_power_snapshot(&self.connection))
    }

    pub fn set_power_profile(&self, profile: &str) -> Result<(), String> {
        zbus::block_on(power::set_power_profile(&self.connection, profile))
    }

    pub fn request_power_action(&self, action: power::PowerAction) -> Result<(), String> {
        zbus::block_on(power::request_power_action(&self.connection, action))
    }

    pub fn bluetooth_snapshot(&self) -> Result<bluetooth::BluetoothSnapshot, String> {
        zbus::block_on(bluetooth::read_bluetooth_snapshot(&self.connection))
    }

    /// Read GeoClue2 service state without starting a location client.
    pub fn geolocation_snapshot(&self) -> Result<geolocation::GeolocationSnapshot, String> {
        zbus::block_on(geolocation::read_geolocation_snapshot(&self.connection))
    }

    pub fn set_bluetooth_adapter_power(
        &self,
        adapter_path: &str,
        enabled: bool,
    ) -> Result<(), String> {
        zbus::block_on(bluetooth::set_adapter_power(
            &self.connection,
            adapter_path,
            enabled,
        ))
    }

    pub fn storage_snapshot(&self) -> Result<storage::StorageSnapshot, String> {
        zbus::block_on(storage::read_storage_snapshot(&self.connection))
    }
    pub fn subscribe_storage_events(
        &self,
    ) -> Result<monitor::MonitorReceiver<storage_events::StorageEvent>, String> {
        storage_events::spawn_storage_monitor()
    }

    /// Subscribe to UPower battery and device changes.
    pub fn subscribe_power_events(
        &self,
    ) -> Result<monitor::MonitorReceiver<power_events::PowerMonitorEvent>, String> {
        power_events::spawn_power_monitor()
    }

    /// Discover the system services relevant to Vanta.
    pub fn discover_services(&self) -> SystemServices {
        fn inspect(bus: &SystemBus, name: &'static str, bus_name: &'static str) -> ServiceInfo {
            ServiceInfo {
                name,
                bus_name,
                status: bus.service_status(bus_name),
            }
        }

        SystemServices {
            upower: inspect(self, "UPower", "org.freedesktop.UPower"),
            logind: inspect(self, "systemd-logind", "org.freedesktop.login1"),
            power_profiles: inspect(self, "Power Profiles", "net.hadess.PowerProfiles"),
            network_manager: inspect(self, "NetworkManager", "org.freedesktop.NetworkManager"),
            bluez: inspect(self, "BlueZ", "org.bluez"),
            udisks2: inspect(self, "UDisks2", "org.freedesktop.UDisks2"),
            tuned: inspect(self, "TuneD", "com.redhat.tuned"),
        }
    }
}
