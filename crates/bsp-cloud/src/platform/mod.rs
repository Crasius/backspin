//! The Windows calls of the cloud module: the Credential Manager. Every unsafe call of the
//! crate lives here behind a safe function.
//!
//! The network interface's counters (`net`) and the connection's cost (`net_cost`) are here
//! too (`docs/architecture.md`, Cloud, The crate); both only read what Windows knows. A network
//! share's connection with the user's sign-in and its free space are `share`'s.
#![expect(
    unsafe_code,
    reason = "CredWriteW, CredReadW, CredDeleteW and CredFree for a target's keys in Windows' \
              Credential Manager; GetBestInterfaceEx and GetIfEntry2 for the line's counters; \
              WNetAddConnection2W, GetDiskFreeSpaceExW and GetDriveTypeW for a network share"
)]

mod credentials;
mod net;
mod net_cost;
mod share;

pub use credentials::KeyStore;
pub use net::LineCounters;
pub use net_cost::connection;
pub(crate) use share::{connect_share, free_space, is_remote};
