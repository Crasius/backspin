/*
 * Prints the size, alignment, field offsets and constants of every dynlink_cuda.h,
 * dynlink_cuviddec.h and dynlink_nvcuvid.h item that bsp-decode declares in Rust
 * (src/platform/nvdec/cuda_sys.rs and cuvid_sys.rs). The output is the fixture
 * crates/bsp-decode/tests/fixtures/nvdec_layout.txt, which the layout test compares line by line
 * with size_of, align_of and offset_of! of the Rust declarations.
 *
 * Build and run: see README.md next to this file.
 */
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

#include "dynlink_cuda.h"
#include "dynlink_nvcuvid.h"

#define SIZE(T)                                                                     \
    do {                                                                            \
        printf("size %s %u\n", #T, (unsigned)sizeof(T));                            \
        printf("align %s %u\n", #T, (unsigned)__alignof(T));                        \
    } while (0)
#define OFF(T, f) printf("offset %s %s %u\n", #T, #f, (unsigned)offsetof(T, f))
#define CONSTANT(c) printf("const %s %lu\n", #c, (unsigned long)(uint32_t)(c))

static void cuda(void)
{
    SIZE(CUresult);
    SIZE(CUdevice);
    SIZE(CUdeviceptr);
    SIZE(CUcontext);
    SIZE(CUstream);
    SIZE(CUarray);
    SIZE(CUgraphicsResource);

    SIZE(CUDA_MEMCPY2D);
    OFF(CUDA_MEMCPY2D, srcXInBytes);
    OFF(CUDA_MEMCPY2D, srcY);
    OFF(CUDA_MEMCPY2D, srcMemoryType);
    OFF(CUDA_MEMCPY2D, srcHost);
    OFF(CUDA_MEMCPY2D, srcDevice);
    OFF(CUDA_MEMCPY2D, srcArray);
    OFF(CUDA_MEMCPY2D, srcPitch);
    OFF(CUDA_MEMCPY2D, dstXInBytes);
    OFF(CUDA_MEMCPY2D, dstY);
    OFF(CUDA_MEMCPY2D, dstMemoryType);
    OFF(CUDA_MEMCPY2D, dstHost);
    OFF(CUDA_MEMCPY2D, dstDevice);
    OFF(CUDA_MEMCPY2D, dstArray);
    OFF(CUDA_MEMCPY2D, dstPitch);
    OFF(CUDA_MEMCPY2D, WidthInBytes);
    OFF(CUDA_MEMCPY2D, Height);

    CONSTANT(CUDA_SUCCESS);
    CONSTANT(CU_CTX_SCHED_BLOCKING_SYNC);
    CONSTANT(CU_MEMORYTYPE_HOST);
    CONSTANT(CU_MEMORYTYPE_DEVICE);
    CONSTANT(CU_MEMORYTYPE_ARRAY);
    CONSTANT(CU_GRAPHICS_REGISTER_FLAGS_WRITE_DISCARD);
    CONSTANT(CU_GL_DEVICE_LIST_ALL);
    CONSTANT(CU_STREAM_NON_BLOCKING);
}

static void decoder(void)
{
    SIZE(CUVIDDECODECAPS);
    OFF(CUVIDDECODECAPS, eCodecType);
    OFF(CUVIDDECODECAPS, eChromaFormat);
    OFF(CUVIDDECODECAPS, nBitDepthMinus8);
    OFF(CUVIDDECODECAPS, reserved1);
    OFF(CUVIDDECODECAPS, bIsSupported);
    OFF(CUVIDDECODECAPS, nNumNVDECs);
    OFF(CUVIDDECODECAPS, nOutputFormatMask);
    OFF(CUVIDDECODECAPS, nMaxWidth);
    OFF(CUVIDDECODECAPS, nMaxHeight);
    OFF(CUVIDDECODECAPS, nMaxMBCount);
    OFF(CUVIDDECODECAPS, nMinWidth);
    OFF(CUVIDDECODECAPS, nMinHeight);
    OFF(CUVIDDECODECAPS, bIsHistogramSupported);
    OFF(CUVIDDECODECAPS, nCounterBitDepth);
    OFF(CUVIDDECODECAPS, nMaxHistogramBins);
    OFF(CUVIDDECODECAPS, bIsDecodeStatsSupported);
    OFF(CUVIDDECODECAPS, reserved4);
    OFF(CUVIDDECODECAPS, reserved3);

    SIZE(CUVIDDECODECREATEINFO);
    OFF(CUVIDDECODECREATEINFO, ulWidth);
    OFF(CUVIDDECODECREATEINFO, ulHeight);
    OFF(CUVIDDECODECREATEINFO, ulNumDecodeSurfaces);
    OFF(CUVIDDECODECREATEINFO, CodecType);
    OFF(CUVIDDECODECREATEINFO, ChromaFormat);
    OFF(CUVIDDECODECREATEINFO, ulCreationFlags);
    OFF(CUVIDDECODECREATEINFO, bitDepthMinus8);
    OFF(CUVIDDECODECREATEINFO, ulIntraDecodeOnly);
    OFF(CUVIDDECODECREATEINFO, ulMaxWidth);
    OFF(CUVIDDECODECREATEINFO, ulMaxHeight);
    OFF(CUVIDDECODECREATEINFO, Reserved1);
    OFF(CUVIDDECODECREATEINFO, display_area);
    OFF(CUVIDDECODECREATEINFO, OutputFormat);
    OFF(CUVIDDECODECREATEINFO, DeinterlaceMode);
    OFF(CUVIDDECODECREATEINFO, ulTargetWidth);
    OFF(CUVIDDECODECREATEINFO, ulTargetHeight);
    OFF(CUVIDDECODECREATEINFO, ulNumOutputSurfaces);
    OFF(CUVIDDECODECREATEINFO, vidLock);
    OFF(CUVIDDECODECREATEINFO, target_rect);
    OFF(CUVIDDECODECREATEINFO, enableHistogram);
    OFF(CUVIDDECODECREATEINFO, enableDecodeFeatures);
    OFF(CUVIDDECODECREATEINFO, Reserved2);

    SIZE(CUVIDPICPARAMS);

    SIZE(CUVIDPROCPARAMS);
    OFF(CUVIDPROCPARAMS, progressive_frame);
    OFF(CUVIDPROCPARAMS, second_field);
    OFF(CUVIDPROCPARAMS, top_field_first);
    OFF(CUVIDPROCPARAMS, unpaired_field);
    OFF(CUVIDPROCPARAMS, reserved_flags);
    OFF(CUVIDPROCPARAMS, reserved_zero);
    OFF(CUVIDPROCPARAMS, raw_input_dptr);
    OFF(CUVIDPROCPARAMS, raw_input_pitch);
    OFF(CUVIDPROCPARAMS, raw_input_format);
    OFF(CUVIDPROCPARAMS, raw_output_dptr);
    OFF(CUVIDPROCPARAMS, raw_output_pitch);
    OFF(CUVIDPROCPARAMS, Reserved1);
    OFF(CUVIDPROCPARAMS, output_stream);
    OFF(CUVIDPROCPARAMS, Reserved);
    OFF(CUVIDPROCPARAMS, histogram_dptr);
    OFF(CUVIDPROCPARAMS, pCuvidProcExt);

    CONSTANT(cudaVideoCodec_H264);
    CONSTANT(cudaVideoCodec_HEVC);
    CONSTANT(cudaVideoCodec_AV1);
    CONSTANT(cudaVideoChromaFormat_420);
    CONSTANT(cudaVideoChromaFormat_444);
    CONSTANT(cudaVideoSurfaceFormat_NV12);
    CONSTANT(cudaVideoSurfaceFormat_P016);
    CONSTANT(cudaVideoSurfaceFormat_YUV444);
    CONSTANT(cudaVideoSurfaceFormat_YUV444_16Bit);
    CONSTANT(cudaVideoDeinterlaceMode_Weave);
    CONSTANT(cudaVideoCreate_PreferCUVID);
}

static void parser(void)
{
    SIZE(CUVIDEOFORMAT);
    OFF(CUVIDEOFORMAT, codec);
    OFF(CUVIDEOFORMAT, frame_rate);
    OFF(CUVIDEOFORMAT, progressive_sequence);
    OFF(CUVIDEOFORMAT, bit_depth_luma_minus8);
    OFF(CUVIDEOFORMAT, bit_depth_chroma_minus8);
    OFF(CUVIDEOFORMAT, min_num_decode_surfaces);
    OFF(CUVIDEOFORMAT, coded_width);
    OFF(CUVIDEOFORMAT, coded_height);
    OFF(CUVIDEOFORMAT, display_area);
    OFF(CUVIDEOFORMAT, chroma_format);
    OFF(CUVIDEOFORMAT, bitrate);
    OFF(CUVIDEOFORMAT, display_aspect_ratio);
    OFF(CUVIDEOFORMAT, video_signal_description);
    OFF(CUVIDEOFORMAT, seqhdr_data_length);

    SIZE(CUVIDEOFORMATEX);
    OFF(CUVIDEOFORMATEX, format);
    OFF(CUVIDEOFORMATEX, raw_seqhdr_data);

    SIZE(CUVIDSOURCEDATAPACKET);
    OFF(CUVIDSOURCEDATAPACKET, flags);
    OFF(CUVIDSOURCEDATAPACKET, payload_size);
    OFF(CUVIDSOURCEDATAPACKET, payload);
    OFF(CUVIDSOURCEDATAPACKET, timestamp);

    SIZE(CUVIDPARSERDISPINFO);
    OFF(CUVIDPARSERDISPINFO, picture_index);
    OFF(CUVIDPARSERDISPINFO, progressive_frame);
    OFF(CUVIDPARSERDISPINFO, top_field_first);
    OFF(CUVIDPARSERDISPINFO, repeat_first_field);
    OFF(CUVIDPARSERDISPINFO, timestamp);

    SIZE(CUVIDPARSERPARAMS);
    OFF(CUVIDPARSERPARAMS, CodecType);
    OFF(CUVIDPARSERPARAMS, ulMaxNumDecodeSurfaces);
    OFF(CUVIDPARSERPARAMS, ulClockRate);
    OFF(CUVIDPARSERPARAMS, ulErrorThreshold);
    OFF(CUVIDPARSERPARAMS, ulMaxDisplayDelay);
    OFF(CUVIDPARSERPARAMS, uReserved1);
    OFF(CUVIDPARSERPARAMS, pUserData);
    OFF(CUVIDPARSERPARAMS, pfnSequenceCallback);
    OFF(CUVIDPARSERPARAMS, pfnDecodePicture);
    OFF(CUVIDPARSERPARAMS, pfnDisplayPicture);
    OFF(CUVIDPARSERPARAMS, pfnGetOperatingPoint);
    OFF(CUVIDPARSERPARAMS, pfnGetSEIMsg);
    OFF(CUVIDPARSERPARAMS, pvReserved2);
    OFF(CUVIDPARSERPARAMS, pExtVideoInfo);

    CONSTANT(CUVID_PKT_TIMESTAMP);
    CONSTANT(CUVID_PKT_ENDOFPICTURE);
}

int main(void)
{
    cuda();
    decoder();
    parser();
    return 0;
}
