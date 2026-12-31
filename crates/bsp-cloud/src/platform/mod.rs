//! The Windows calls of the cloud module: the Credential Manager. Every unsafe call of the
//! crate lives here behind a safe function.
//!
//! The network interface's counters (`net`) and the connection's cost (`net_cost`) are here
//! too (`docs/architecture.md`, Cloud, The crate); both only read what Windows knows. A network
//! share's connection with the user's sign-in and its free space are `share`'s. MD5 in the lanes of an
//! AVX2 register is `md5`'s. A connection's end from another thread is `socket`'s. A name's addresses
//! of one family are `names`'.
#![expect(
    unsafe_code,
    reason = "CredWriteW, CredReadW, CredDeleteW and CredFree for a target's keys in Windows' \
              Credential Manager; GetBestInterfaceEx and GetIfEntry2 for the line's counters; \
              WNetAddConnection2W, GetDiskFreeSpaceExW and GetDriveTypeW for a network share; \
              the AVX2 instructions of the MD5s side by side; DeviceIoControl and MoveFileExW \
              for a video on its way back; GetFileInformationByHandleEx for when a file changed, and in tests \
              SetFileInformationByHandle for one that changed and does not tell; \
              CancelIoEx for a read or write that waits on a connection given up; \
              WSAStartup, GetAddrInfoW and FreeAddrInfoW for a name's addresses of one family"
)]

mod credentials;
mod files;
pub(crate) mod md5;
mod names;
mod net;
mod net_cost;
mod share;
mod socket;

pub use credentials::KeyStore;
#[cfg(any(test, feature = "test-support"))]
pub use files::damage;
pub(crate) use files::{changed, move_to_free, set_sparse};
#[cfg(test)]
pub(crate) use files::{room_of, written_on};
pub(crate) use names::look_up;
pub use net::LineCounters;
pub(crate) use net::has_route;
pub use net_cost::connection;
pub(crate) use share::{connect_share, free_space, is_remote};
pub use socket::hang_up;
