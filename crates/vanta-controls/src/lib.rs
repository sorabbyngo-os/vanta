//! Shared system controls backend for Vanta frontends.

pub mod audio;
pub mod controls;
pub mod protocol;

pub use controls::{
    BluetoothDevice, ControlCommand, ControlState, KeyboardBacklightState, WifiNetwork,
};
