//! Hardware encoding of D3D11 textures as AV1, HEVC or H.264 behind one backend seam: the GPU
//! vendors' native SDKs only, NVIDIA's NVENC, AMD's AMF and Intel's oneVPL, each a backend of the
//! same [`Encoder`]; no Media Foundation, no fallback. oneVPL's session is \[untested\] on an
//! Intel GPU.
//!
//! - Backends: [`encode_support`] picks the backend of a device's adapter by its vendor and asks
//!   it which codecs it encodes and which in 10-bit, so a caller offers and opens only those;
//!   [`EncoderConfig::backend`] carries the backend to the open.
//! - `shape` is the stream shaper of the backends whose header and AUD behaviour no
//!   documentation states (oneVPL): key frames from the bitstream, the header on every key frame.
//! - Zero copy: the capture's NV12 (SDR), P010 (HDR) or AYUV (4:4:4) textures are registered
//!   with the encoder once and read in place; no frame crosses to the CPU.
//! - Stream shape, the same for every codec: a closed GOP of one second with an IDR
//!   keyframe at each start, the sequence header (AV1) or the parameter sets (HEVC, H.264)
//!   repeated on every keyframe, no B-frames and no lookahead, so every second of the replay
//!   ring decodes on its own and a packet leaves about one encode time after its frame.
//! - Back-pressure, not buffering: a fixed ring of output slots (queue depth, budget 2, PL-07);
//!   a full ring makes `Encoder::submit` answer `Busy` and the caller drops its oldest frame
//!   (PL-02). Submit and drain allocate nothing in steady state (PL-03).
//! - Rate control in the session: `Encoder::set_rate_control` changes the bitrate or the quality
//!   level of the running session, without a new stream; a change the session cannot take is
//!   `EncodeError::RateChangeNeedsReopen`.
//! - Sharper regions: the config's regions go to the encoder as a map of blocks with
//!   every frame ([`regions`], with the backend's blocks and steps); `Encoder::set_regions`
//!   changes them between two frames of the running session.
//! - Reopen and loss: `Encoder::max_size` is the GPU's limit for the codec, for a caller that
//!   reopens at a larger frame; `Encoder::abandon` closes a session whose device the driver
//!   removed, without the end-of-stream flush that could only time out.
//! - `obu` is a pure walker over AV1 OBUs and `nal` one over the NAL units of HEVC and H.264
//!   streams: the encoder reads the level it keeps for a session with them, and its tests see
//!   sequence headers, parameter sets and keyframes.
//!
//! `Encoder` binds to one thread (NVENC's sequence-header query must run on the thread that
//! encodes): create it on the thread that feeds it and keep it there.

bsp_i18n::catalog!("en", "de", "es");

mod config;
mod error;
pub mod nal;
pub mod obu;
mod packet;
mod platform;
pub mod regions;
mod ring;
mod shape;

pub use config::{DEFAULT_QUEUE_DEPTH, EncoderConfig, InputFormat, MAX_QUEUE_DEPTH, StreamLevel};
pub use error::{BackendStatus, EncodeError};
pub use packet::{DrainWait, EncodedPacket, InputId, KeyframeRequest, SubmitOutcome};
pub use platform::{CompletionMode, Encoder, RateChange, backend_of, encode_support, width_step};
#[cfg(feature = "test-support")]
pub use platform::{NvencChoice, nvenc_qp_delta};
