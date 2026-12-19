/*
 * Prints the size, vtable slot offsets, constants, property names and interface id of every AMF
 * header item that bsp-decode declares itself (src/platform/amf/sys.rs): the decoder component and
 * the slots bsp-sdk does not declare. The output is the fixture amf_decoder_layout.txt next to this
 * file, which the layout test compares fact by fact with size_of, offset_of! and the constants of
 * the Rust side. The headers are bsp-sdk's vendored ones (crates/bsp-sdk/vendor/amf/README.md).
 *
 * Build and run from the repository root in a `cmd` shell:
 *
 *   call "C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat"
 *   cl /nologo /W4 /WX /wd4201 /TC /I crates\bsp-sdk\vendor\amf\include /Fo:tmp\ /Fe:tmp\amf_decoder_layout_probe.exe crates\bsp-decode\tests\amf\layout_probe.c
 *   tmp\amf_decoder_layout_probe.exe > crates\bsp-decode\tests\amf\amf_decoder_layout.txt
 */
#define CINTERFACE
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <windows.h>

#include "core/Factory.h"
#include "core/Buffer.h"
#include "core/Surface.h"
#include "core/Plane.h"
#include "components/Component.h"
#include "components/ComponentCaps.h"
#include "components/VideoDecoderUVD.h"

#define SIZE(T) printf("size %s %u\n", #T, (unsigned)sizeof(T))
#define OFF(T, f) printf("offset %s %s %u\n", #T, #f, (unsigned)offsetof(T, f))
#define CONSTANT(c) printf("const %s %ld\n", #c, (long)(c))
#define PROP(p) printf("prop %s %ls\n", #p, p)

static void print_guid(const char *name, AMFGuid g)
{
    printf("guid %s %08lx %04x %04x %02x%02x%02x%02x%02x%02x%02x%02x\n", name,
           (unsigned long)g.data1, g.data2, g.data3, g.data41, g.data42, g.data43, g.data44,
           g.data45, g.data46, g.data47, g.data48);
}

int main(void)
{
    SIZE(AMFContextVtbl);
    OFF(AMFContextVtbl, Release);
    OFF(AMFContextVtbl, Terminate);
    OFF(AMFContextVtbl, InitDX11);
    OFF(AMFContextVtbl, AllocBuffer);

    SIZE(AMFComponentVtbl);
    OFF(AMFComponentVtbl, Release);
    OFF(AMFComponentVtbl, SetProperty);
    OFF(AMFComponentVtbl, Init);
    OFF(AMFComponentVtbl, Terminate);
    OFF(AMFComponentVtbl, Drain);
    OFF(AMFComponentVtbl, Flush);
    OFF(AMFComponentVtbl, SubmitInput);
    OFF(AMFComponentVtbl, QueryOutput);
    OFF(AMFComponentVtbl, GetCaps);

    SIZE(AMFCapsVtbl);
    OFF(AMFCapsVtbl, Release);
    OFF(AMFCapsVtbl, GetAccelerationType);
    OFF(AMFCapsVtbl, GetInputCaps);
    OFF(AMFCapsVtbl, GetOutputCaps);

    SIZE(AMFIOCapsVtbl);
    OFF(AMFIOCapsVtbl, Release);
    OFF(AMFIOCapsVtbl, GetWidthRange);
    OFF(AMFIOCapsVtbl, GetHeightRange);
    OFF(AMFIOCapsVtbl, GetNumOfFormats);
    OFF(AMFIOCapsVtbl, GetFormatAt);

    SIZE(AMFDataVtbl);
    OFF(AMFDataVtbl, Release);
    OFF(AMFDataVtbl, QueryInterface);

    SIZE(AMFBufferVtbl);
    OFF(AMFBufferVtbl, Release);
    OFF(AMFBufferVtbl, SetPts);
    OFF(AMFBufferVtbl, GetSize);
    OFF(AMFBufferVtbl, GetNative);

    SIZE(AMFSurfaceVtbl);
    OFF(AMFSurfaceVtbl, Release);
    OFF(AMFSurfaceVtbl, GetMemoryType);
    OFF(AMFSurfaceVtbl, Convert);
    OFF(AMFSurfaceVtbl, GetPts);
    OFF(AMFSurfaceVtbl, GetFormat);
    OFF(AMFSurfaceVtbl, GetPlanesCount);
    OFF(AMFSurfaceVtbl, GetPlaneAt);

    SIZE(AMFPlaneVtbl);
    OFF(AMFPlaneVtbl, GetNative);
    OFF(AMFPlaneVtbl, GetPixelSizeInBytes);
    OFF(AMFPlaneVtbl, GetOffsetX);
    OFF(AMFPlaneVtbl, GetOffsetY);
    OFF(AMFPlaneVtbl, GetWidth);
    OFF(AMFPlaneVtbl, GetHeight);
    OFF(AMFPlaneVtbl, GetHPitch);

    CONSTANT(AMF_NOT_FOUND);
    CONSTANT(AMF_RESOLUTION_CHANGED);
    CONSTANT(AMF_INVALID_RESOLUTION);
    CONSTANT(AMF_SURFACE_FORMAT_NOT_SUPPORTED);
    CONSTANT(AMF_DECODER_NOT_PRESENT);
    CONSTANT(AMF_DECODER_NO_FREE_SURFACES);
    CONSTANT(AMF_ACCEL_HARDWARE);
    CONSTANT(AMF_SURFACE_AYUV);
    CONSTANT(AMF_SURFACE_Y410);
    CONSTANT(AMF_VIDEO_DECODER_MODE_REGULAR);
    CONSTANT(AMF_VIDEO_DECODER_MODE_LOW_LATENCY);
    CONSTANT(AMF_TS_DECODE);

    PROP(AMFVideoDecoderUVD_H264_AVC);
    PROP(AMFVideoDecoderHW_H265_HEVC);
    PROP(AMFVideoDecoderHW_AV1);
    PROP(AMF_TIMESTAMP_MODE);
    PROP(AMF_VIDEO_DECODER_REORDER_MODE);
    PROP(AMF_VIDEO_DECODER_SURFACE_CPU);

    print_guid("AMFSurface", IID_AMFSurface());
    return 0;
}
