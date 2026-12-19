//! Every vendor runtime call of the crate (RS-DONT-03): NVDEC and CUDA through the driver's DLLs
//! ([`nvdec`]); AMF's decoder component ([`amf`]) and oneVPL ([`vpl`]) through `bsp_sdk`'s
//! runtimes. No raw pointer leaves here.

pub(crate) mod amf;
pub(crate) mod nvdec;
pub(crate) mod vpl;
