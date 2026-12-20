mod wifi;
#[cfg(test)]
pub(crate) use wifi::test_personal_network;
pub use wifi::{Network, WifiAction, networks, scan_networks};
