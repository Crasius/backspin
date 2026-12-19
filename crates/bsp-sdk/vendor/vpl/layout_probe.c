/*
 * Prints the size and field offsets of every oneVPL structure, the constants and the status codes
 * that bsp-sdk declares in Rust (src/platform/vpl/vpl_sys.rs and status.rs), and the DLL and
 * export names its loader uses. The output is the fixture
 * crates/bsp-sdk/tests/fixtures/vpl_layout.txt, which the layout test compares fact by fact with
 * size_of, offset_of! and the constants of the Rust side. The headers pack their structures
 * (MFX_PACK_BEGIN_*), so the offsets are the compiler's view under those packs.
 *
 * Build and run: see README.md next to this file.
 */
#include <stddef.h>
#include <stdio.h>

#include "vpl/mfxvideo.h"

#define SIZE(T) printf("size %s %u\n", #T, (unsigned)sizeof(T))
#define OFF(T, f) printf("offset %s %s %u\n", #T, #f, (unsigned)offsetof(T, f))
#define CONSTANT(c) printf("const %s %ld\n", #c, (long)(c))

static void core_structs(void)
{
    SIZE(mfxVersion);
    OFF(mfxVersion, Minor);
    OFF(mfxVersion, Major);
    SIZE(mfxExtBuffer);
    OFF(mfxExtBuffer, BufferId);
    OFF(mfxExtBuffer, BufferSz);
    SIZE(mfxInitializationParam);
    OFF(mfxInitializationParam, AccelerationMode);
    OFF(mfxInitializationParam, NumExtParam);
    OFF(mfxInitializationParam, ExtParam);
    OFF(mfxInitializationParam, VendorImplID);
    SIZE(mfxFrameId);
    OFF(mfxFrameId, TemporalId);
    OFF(mfxFrameId, PriorityId);
    OFF(mfxFrameId, DependencyId);
    OFF(mfxFrameId, QualityId);
    SIZE(mfxHDLPair);
    OFF(mfxHDLPair, first);
    OFF(mfxHDLPair, second);
}

static void frame_structs(void)
{
    SIZE(mfxFrameInfo);
    OFF(mfxFrameInfo, ChannelId);
    OFF(mfxFrameInfo, BitDepthLuma);
    OFF(mfxFrameInfo, BitDepthChroma);
    OFF(mfxFrameInfo, Shift);
    OFF(mfxFrameInfo, FrameId);
    OFF(mfxFrameInfo, FourCC);
    OFF(mfxFrameInfo, Width);
    OFF(mfxFrameInfo, Height);
    OFF(mfxFrameInfo, CropX);
    OFF(mfxFrameInfo, CropY);
    OFF(mfxFrameInfo, CropW);
    OFF(mfxFrameInfo, CropH);
    OFF(mfxFrameInfo, FrameRateExtN);
    OFF(mfxFrameInfo, FrameRateExtD);
    OFF(mfxFrameInfo, AspectRatioW);
    OFF(mfxFrameInfo, AspectRatioH);
    OFF(mfxFrameInfo, PicStruct);
    OFF(mfxFrameInfo, ChromaFormat);
    SIZE(mfxFrameData);
    OFF(mfxFrameData, ExtParam);
    OFF(mfxFrameData, NumExtParam);
    OFF(mfxFrameData, MemType);
    OFF(mfxFrameData, PitchHigh);
    OFF(mfxFrameData, TimeStamp);
    OFF(mfxFrameData, FrameOrder);
    OFF(mfxFrameData, Locked);
    OFF(mfxFrameData, PitchLow);
    OFF(mfxFrameData, Y);
    OFF(mfxFrameData, UV);
    OFF(mfxFrameData, V);
    OFF(mfxFrameData, A);
    OFF(mfxFrameData, MemId);
    OFF(mfxFrameData, Corrupted);
    OFF(mfxFrameData, DataFlag);
    SIZE(mfxFrameSurfaceInterface);
    OFF(mfxFrameSurfaceInterface, Context);
    OFF(mfxFrameSurfaceInterface, Version);
    OFF(mfxFrameSurfaceInterface, AddRef);
    OFF(mfxFrameSurfaceInterface, Release);
    OFF(mfxFrameSurfaceInterface, GetRefCounter);
    OFF(mfxFrameSurfaceInterface, Map);
    OFF(mfxFrameSurfaceInterface, Unmap);
    OFF(mfxFrameSurfaceInterface, GetNativeHandle);
    OFF(mfxFrameSurfaceInterface, GetDeviceHandle);
    OFF(mfxFrameSurfaceInterface, Synchronize);
    OFF(mfxFrameSurfaceInterface, OnComplete);
    OFF(mfxFrameSurfaceInterface, QueryInterface);
    SIZE(mfxFrameSurface1);
    OFF(mfxFrameSurface1, FrameInterface);
    OFF(mfxFrameSurface1, Version);
    OFF(mfxFrameSurface1, Info);
    OFF(mfxFrameSurface1, Data);
    SIZE(mfxFrameAllocator);
    OFF(mfxFrameAllocator, pthis);
    OFF(mfxFrameAllocator, Alloc);
    OFF(mfxFrameAllocator, Lock);
    OFF(mfxFrameAllocator, Unlock);
    OFF(mfxFrameAllocator, GetHDL);
    OFF(mfxFrameAllocator, Free);
}

static void encoder_structs(void)
{
    SIZE(mfxInfoMFX);
    OFF(mfxInfoMFX, LowPower);
    OFF(mfxInfoMFX, BRCParamMultiplier);
    OFF(mfxInfoMFX, FrameInfo);
    OFF(mfxInfoMFX, CodecId);
    OFF(mfxInfoMFX, CodecProfile);
    OFF(mfxInfoMFX, CodecLevel);
    OFF(mfxInfoMFX, NumThread);
    OFF(mfxInfoMFX, TargetUsage);
    OFF(mfxInfoMFX, GopPicSize);
    OFF(mfxInfoMFX, GopRefDist);
    OFF(mfxInfoMFX, GopOptFlag);
    OFF(mfxInfoMFX, IdrInterval);
    OFF(mfxInfoMFX, RateControlMethod);
    OFF(mfxInfoMFX, InitialDelayInKB);
    OFF(mfxInfoMFX, QPI);
    OFF(mfxInfoMFX, BufferSizeInKB);
    OFF(mfxInfoMFX, TargetKbps);
    OFF(mfxInfoMFX, QPP);
    OFF(mfxInfoMFX, MaxKbps);
    OFF(mfxInfoMFX, QPB);
    OFF(mfxInfoMFX, NumSlice);
    OFF(mfxInfoMFX, NumRefFrame);
    OFF(mfxInfoMFX, EncodedOrder);
    SIZE(mfxVideoParam);
    OFF(mfxVideoParam, AllocId);
    OFF(mfxVideoParam, AsyncDepth);
    OFF(mfxVideoParam, mfx);
    OFF(mfxVideoParam, Protected);
    OFF(mfxVideoParam, IOPattern);
    OFF(mfxVideoParam, ExtParam);
    OFF(mfxVideoParam, NumExtParam);
    SIZE(mfxBitstream);
    OFF(mfxBitstream, EncryptedData);
    OFF(mfxBitstream, ExtParam);
    OFF(mfxBitstream, NumExtParam);
    OFF(mfxBitstream, CodecId);
    OFF(mfxBitstream, DecodeTimeStamp);
    OFF(mfxBitstream, TimeStamp);
    OFF(mfxBitstream, Data);
    OFF(mfxBitstream, DataOffset);
    OFF(mfxBitstream, DataLength);
    OFF(mfxBitstream, MaxLength);
    OFF(mfxBitstream, PicStruct);
    OFF(mfxBitstream, FrameType);
    OFF(mfxBitstream, DataFlag);
    SIZE(mfxEncodeCtrl);
    OFF(mfxEncodeCtrl, Header);
    OFF(mfxEncodeCtrl, MfxNalUnitType);
    OFF(mfxEncodeCtrl, SkipFrame);
    OFF(mfxEncodeCtrl, QP);
    OFF(mfxEncodeCtrl, FrameType);
    OFF(mfxEncodeCtrl, NumExtParam);
    OFF(mfxEncodeCtrl, NumPayload);
    OFF(mfxEncodeCtrl, ExtParam);
    OFF(mfxEncodeCtrl, Payload);
}

static void extended_buffers(void)
{
    SIZE(mfxExtCodingOption);
    OFF(mfxExtCodingOption, NalHrdConformance);
    OFF(mfxExtCodingOption, AUDelimiter);
    OFF(mfxExtCodingOption, EndOfStream);
    OFF(mfxExtCodingOption, PicTimingSEI);
    OFF(mfxExtCodingOption, VuiNalHrdParameters);
    SIZE(mfxExtCodingOptionSPSPPS);
    OFF(mfxExtCodingOptionSPSPPS, SPSBuffer);
    OFF(mfxExtCodingOptionSPSPPS, PPSBuffer);
    OFF(mfxExtCodingOptionSPSPPS, SPSBufSize);
    OFF(mfxExtCodingOptionSPSPPS, PPSBufSize);
    OFF(mfxExtCodingOptionSPSPPS, SPSId);
    OFF(mfxExtCodingOptionSPSPPS, PPSId);
    SIZE(mfxExtCodingOptionVPS);
    OFF(mfxExtCodingOptionVPS, VPSBuffer);
    OFF(mfxExtCodingOptionVPS, VPSBufSize);
    OFF(mfxExtCodingOptionVPS, VPSId);
    SIZE(mfxExtVideoSignalInfo);
    OFF(mfxExtVideoSignalInfo, VideoFormat);
    OFF(mfxExtVideoSignalInfo, VideoFullRange);
    OFF(mfxExtVideoSignalInfo, ColourDescriptionPresent);
    OFF(mfxExtVideoSignalInfo, ColourPrimaries);
    OFF(mfxExtVideoSignalInfo, TransferCharacteristics);
    OFF(mfxExtVideoSignalInfo, MatrixCoefficients);
    SIZE(mfxExtEncoderResetOption);
    OFF(mfxExtEncoderResetOption, StartNewSequence);
    SIZE(mfxExtEncoderROI);
    OFF(mfxExtEncoderROI, NumROI);
    OFF(mfxExtEncoderROI, ROIMode);
    OFF(mfxExtEncoderROI, ROI);
    printf("size mfxExtEncoderROI.ROI[0] %u\n", (unsigned)sizeof(((mfxExtEncoderROI *)0)->ROI[0]));
    OFF(mfxExtEncoderROI, ROI[0].Left);
    OFF(mfxExtEncoderROI, ROI[0].Top);
    OFF(mfxExtEncoderROI, ROI[0].Right);
    OFF(mfxExtEncoderROI, ROI[0].Bottom);
    OFF(mfxExtEncoderROI, ROI[0].DeltaQP);
    OFF(mfxExtEncoderROI, ROI[0].Priority);
    SIZE(mfxExtAV1BitstreamParam);
    OFF(mfxExtAV1BitstreamParam, WriteIVFHeaders);
}

static void statuses(void)
{
    CONSTANT(MFX_ERR_NONE);
    CONSTANT(MFX_ERR_UNKNOWN);
    CONSTANT(MFX_ERR_NULL_PTR);
    CONSTANT(MFX_ERR_UNSUPPORTED);
    CONSTANT(MFX_ERR_MEMORY_ALLOC);
    CONSTANT(MFX_ERR_NOT_ENOUGH_BUFFER);
    CONSTANT(MFX_ERR_INVALID_HANDLE);
    CONSTANT(MFX_ERR_LOCK_MEMORY);
    CONSTANT(MFX_ERR_NOT_INITIALIZED);
    CONSTANT(MFX_ERR_NOT_FOUND);
    CONSTANT(MFX_ERR_MORE_DATA);
    CONSTANT(MFX_ERR_MORE_SURFACE);
    CONSTANT(MFX_ERR_ABORTED);
    CONSTANT(MFX_ERR_DEVICE_LOST);
    CONSTANT(MFX_ERR_INCOMPATIBLE_VIDEO_PARAM);
    CONSTANT(MFX_ERR_INVALID_VIDEO_PARAM);
    CONSTANT(MFX_ERR_UNDEFINED_BEHAVIOR);
    CONSTANT(MFX_ERR_DEVICE_FAILED);
    CONSTANT(MFX_ERR_MORE_BITSTREAM);
    CONSTANT(MFX_ERR_GPU_HANG);
    CONSTANT(MFX_ERR_REALLOC_SURFACE);
    CONSTANT(MFX_ERR_RESOURCE_MAPPED);
    CONSTANT(MFX_ERR_NOT_IMPLEMENTED);
    CONSTANT(MFX_ERR_MORE_EXTBUFFER);
    CONSTANT(MFX_WRN_IN_EXECUTION);
    CONSTANT(MFX_WRN_DEVICE_BUSY);
    CONSTANT(MFX_WRN_VIDEO_PARAM_CHANGED);
    CONSTANT(MFX_WRN_PARTIAL_ACCELERATION);
    CONSTANT(MFX_WRN_INCOMPATIBLE_VIDEO_PARAM);
    CONSTANT(MFX_WRN_VALUE_NOT_CHANGED);
    CONSTANT(MFX_WRN_OUT_OF_RANGE);
    CONSTANT(MFX_WRN_FILTER_SKIPPED);
    CONSTANT(MFX_ERR_NONE_PARTIAL_OUTPUT);
    CONSTANT(MFX_WRN_ALLOC_TIMEOUT_EXPIRED);
    CONSTANT(MFX_ERR_MORE_DATA_SUBMIT_TASK);
}

static void constants(void)
{
    CONSTANT(MFX_ACCEL_MODE_VIA_D3D11);
    CONSTANT(MFX_HANDLE_D3D11_DEVICE);
    CONSTANT(MFX_FOURCC_NV12);
    CONSTANT(MFX_FOURCC_P010);
    CONSTANT(MFX_FOURCC_AYUV);
    CONSTANT(MFX_FOURCC_Y410);
    CONSTANT(MFX_CODEC_AVC);
    CONSTANT(MFX_CODEC_HEVC);
    CONSTANT(MFX_CODEC_AV1);
    CONSTANT(MFX_EXTBUFF_CODING_OPTION);
    CONSTANT(MFX_EXTBUFF_CODING_OPTION_SPSPPS);
    CONSTANT(MFX_EXTBUFF_CODING_OPTION_VPS);
    CONSTANT(MFX_EXTBUFF_VIDEO_SIGNAL_INFO);
    CONSTANT(MFX_EXTBUFF_ENCODER_RESET_OPTION);
    CONSTANT(MFX_EXTBUFF_ENCODER_ROI);
    CONSTANT(MFX_EXTBUFF_AV1_BITSTREAM_PARAM);
    CONSTANT(MFX_PROFILE_AVC_HIGH);
    CONSTANT(MFX_PROFILE_HEVC_MAIN);
    CONSTANT(MFX_PROFILE_HEVC_MAIN10);
    CONSTANT(MFX_PROFILE_AV1_MAIN);
    CONSTANT(MFX_TIER_HEVC_HIGH);
    CONSTANT(MFX_TARGETUSAGE_BALANCED);
    CONSTANT(MFX_RATECONTROL_CBR);
    CONSTANT(MFX_RATECONTROL_CQP);
    CONSTANT(MFX_GOP_CLOSED);
    CONSTANT(MFX_GOP_STRICT);
    CONSTANT(MFX_CODINGOPTION_ON);
    CONSTANT(MFX_CODINGOPTION_OFF);
    CONSTANT(MFX_IOPATTERN_IN_VIDEO_MEMORY);
    CONSTANT(MFX_PICSTRUCT_PROGRESSIVE);
    CONSTANT(MFX_IOPATTERN_OUT_SYSTEM_MEMORY);
    CONSTANT(MFX_CHROMAFORMAT_YUV420);
    CONSTANT(MFX_CHROMAFORMAT_YUV444);
    CONSTANT(MFX_BITSTREAM_COMPLETE_FRAME);
    CONSTANT(MFX_MAP_READ);
    CONSTANT(MFX_IMPL_SOFTWARE);
    CONSTANT(MFX_IMPL_HARDWARE);
    CONSTANT(MFX_IMPL_HARDWARE_ANY);
    CONSTANT(MFX_IMPL_HARDWARE2);
    CONSTANT(MFX_IMPL_HARDWARE3);
    CONSTANT(MFX_IMPL_HARDWARE4);
    CONSTANT(MFX_FRAMETYPE_I);
    CONSTANT(MFX_FRAMETYPE_REF);
    CONSTANT(MFX_FRAMETYPE_IDR);
    CONSTANT(MFX_ROI_MODE_QP_DELTA);
    printf("const ROI_CAPACITY %u\n",
           (unsigned)(sizeof(((mfxExtEncoderROI *)0)->ROI) / sizeof(((mfxExtEncoderROI *)0)->ROI[0])));
    /* The runtime and its exports, by the literal names the loader uses. */
    printf("dll libmfx64-gen.dll\n");
    printf("export MFXInitialize\nexport MFXClose\nexport MFXQueryVersion\n");
    printf("export MFXVideoCORE_SetHandle\nexport MFXVideoCORE_SetFrameAllocator\n");
    printf("export MFXVideoCORE_SyncOperation\nexport MFXVideoENCODE_Query\n");
    printf("export MFXVideoENCODE_Init\nexport MFXVideoENCODE_Reset\nexport MFXVideoENCODE_Close\n");
    printf("export MFXVideoENCODE_GetVideoParam\nexport MFXVideoENCODE_EncodeFrameAsync\n");
    printf("export MFXQueryIMPL\nexport MFXVideoDECODE_DecodeHeader\nexport MFXVideoDECODE_Query\n");
    printf("export MFXVideoDECODE_Init\nexport MFXVideoDECODE_Reset\nexport MFXVideoDECODE_Close\n");
    printf("export MFXVideoDECODE_DecodeFrameAsync\n");
}

int main(void)
{
    /* The exports exist with these signatures in the headers: the assignments inside sizeof are
       type-checked but never evaluated, so the probe links without the runtime. */
    mfxStatus (*initialize)(mfxInitializationParam, mfxSession *) = 0;
    mfxStatus (*encode)(mfxSession, mfxEncodeCtrl *, mfxFrameSurface1 *, mfxBitstream *,
                        mfxSyncPoint *) = 0;
    (void)sizeof(initialize = MFXInitialize);
    mfxStatus (*decode)(mfxSession, mfxBitstream *, mfxFrameSurface1 *, mfxFrameSurface1 **,
                        mfxSyncPoint *) = 0;
    mfxStatus (*header)(mfxSession, mfxBitstream *, mfxVideoParam *) = 0;
    mfxStatus (*query_impl)(mfxSession, mfxIMPL *) = 0;
    (void)sizeof(encode = MFXVideoENCODE_EncodeFrameAsync);
    (void)sizeof(decode = MFXVideoDECODE_DecodeFrameAsync);
    (void)sizeof(header = MFXVideoDECODE_DecodeHeader);
    (void)sizeof(query_impl = MFXQueryIMPL);
    core_structs();
    frame_structs();
    encoder_structs();
    extended_buffers();
    statuses();
    constants();
    return 0;
}
