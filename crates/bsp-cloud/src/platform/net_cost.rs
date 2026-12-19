//! Whether this PC reaches the internet and what the connection costs
//! (`docs/architecture.md`, Cloud, The gates, Connection).
//!
//! Windows' own answer, from the `WinRT` class `NetworkInformation`: the profile of the connection
//! it would use for the internet, that profile's connectivity level and its cost. The class answers
//! in a desktop process without package identity \[measured: a test binary on Windows 11\], so the
//! COM route (`INetworkCostManager`) is not needed.
//!
//! **Metered** is what Windows' own settings mean by it: the cost type is `Fixed` or
//! `Variable` (the user's "Metered connection" switch sets `Fixed` \[docs:
//! `NetworkCostType`\]), or the PC is roaming, or over its data limit. `Unknown`, "cost
//! information is not available", is not metered: a desktop on a cable that reports no cost
//! must not wait for ever.
//!
//! The calls read the system's network list; nothing is sent. One call takes about 5 ms
//! \[measured, same run: 4.9 ms a call over 100 calls\], so the uploader asks every few
//! seconds, not with every counter sample.

use std::io;

use windows::Networking::Connectivity::{
    ConnectionProfile, NetworkConnectivityLevel, NetworkCostType, NetworkInformation,
};

use crate::gate::Connection;

/// What Windows says of the connection to the internet now. No connection at all is
/// `internet: false`, not an error.
pub fn connection() -> io::Result<Connection> {
    let profile = match NetworkInformation::GetInternetConnectionProfile() {
        Ok(profile) => profile,
        // No profile: the call succeeded and returned null, which `windows` reports as an
        // error without a failure code.
        Err(error) if error.code().is_ok() => {
            return Ok(Connection { internet: false, metered: false });
        }
        Err(error) => return Err(io::Error::other(error)),
    };
    let level = profile.GetNetworkConnectivityLevel().map_err(io::Error::other)?;
    let internet = level == NetworkConnectivityLevel::InternetAccess;
    Ok(Connection { internet, metered: metered(&profile).map_err(io::Error::other)? })
}

fn metered(profile: &ConnectionProfile) -> windows::core::Result<bool> {
    let cost = profile.GetConnectionCost()?;
    let kind = cost.NetworkCostType()?;
    let by_volume = kind == NetworkCostType::Fixed || kind == NetworkCostType::Variable;
    Ok(by_volume || cost.Roaming()? || cost.OverDataLimit()?)
}

#[cfg(test)]
mod tests {
    use bsp_model::time::{Clock, QpcClock};

    use super::*;

    /// The class answers without package identity.
    #[test]
    fn windows_answers_the_connection_and_its_cost_in_a_plain_desktop_process() {
        let clock = QpcClock;
        let start = clock.now();
        let found = connection().expect("NetworkInformation answers without a package");
        let first = clock.now().since(start);
        for _ in 0..100 {
            connection().expect("it answers every time");
        }
        let later = clock.now().since(start + first).as_secs_f64() * 1e6 / 100.0;
        let first = first.as_secs_f64() * 1e3;
        println!("observed: {found:?}; first call {first:.1} ms, then {later:.0} us per call");
    }
}
