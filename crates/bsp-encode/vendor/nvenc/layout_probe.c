/*
 * Prints the size, field offsets, bit-field positions, constants and GUIDs of every
 * nvEncodeAPI.h item that bsp-encode declares in Rust (src/platform/nvenc_sys*.rs). The output
 * is the fixture crates/bsp-encode/tests/fixtures/nvenc_layout.txt, which the layout test
 * compares field by field with size_of and offset_of! of the Rust declarations.
 *
 * A bit-field has no offsetof, so BIT() sets the field to 1 in a zeroed struct and reports the
 * byte offset of the 32-bit word that changed and the lowest bit set in it.
 *
 * Build and run: see README.md next to this file.
 */
#include <stdint.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <windows.h>

#include "nvEncodeAPI.h"

#define SIZE(T) printf("size %s %u\n", #T, (unsigned)sizeof(T))
#define OFF(T, f) printf("offset %s %s %u\n", #T, #f, (unsigned)offsetof(T, f))
#define CONSTANT(c) printf("const %s %lu\n", #c, (unsigned long)(uint32_t)(c))
#define GUIDV(g) print_guid(#g, &(g))
#define BIT(T, f)                                                                   \
    do {                                                                            \
        static T v_;                                                                \
        memset(&v_, 0, sizeof v_);                                                  \
        v_.f = 1;                                                                   \
        print_bit(#T, #f, (const unsigned char *)&v_, sizeof v_);                   \
    } while (0)

static void print_bit(const char *type, const char *field, const unsigned char *p, size_t n)
{
    size_t i;
    for (i = 0; i < n; i++) {
        if (p[i] != 0) {
            size_t word_at = i & ~(size_t)3;
            uint32_t word;
            unsigned bit = 0;
            memcpy(&word, p + word_at, sizeof word);
            while ((word & (1u << bit)) == 0) {
                bit++;
            }
            printf("bit %s %s %u %u\n", type, field, (unsigned)word_at, bit);
            return;
        }
    }
    printf("bit %s %s none\n", type, field);
}

static void print_guid(const char *name, const GUID *g)
{
    printf("guid %s %08lx %04x %04x %02x%02x%02x%02x%02x%02x%02x%02x\n", name,
           (unsigned long)g->Data1, g->Data2, g->Data3, g->Data4[0], g->Data4[1], g->Data4[2],
           g->Data4[3], g->Data4[4], g->Data4[5], g->Data4[6], g->Data4[7]);
}

static void structs_session(void)
{
    SIZE(GUID);
    OFF(GUID, Data1);
    OFF(GUID, Data2);
    OFF(GUID, Data3);
    OFF(GUID, Data4);

    SIZE(NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS);
    OFF(NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS, version);
    OFF(NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS, deviceType);
    OFF(NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS, device);
    OFF(NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS, reserved);
    OFF(NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS, apiVersion);
    OFF(NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS, reserved1);
    OFF(NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS, reserved2);

    SIZE(NV_ENC_CAPS_PARAM);
    OFF(NV_ENC_CAPS_PARAM, version);
    OFF(NV_ENC_CAPS_PARAM, capsToQuery);
    OFF(NV_ENC_CAPS_PARAM, reserved);

    SIZE(NV_ENC_EVENT_PARAMS);
    OFF(NV_ENC_EVENT_PARAMS, version);
    OFF(NV_ENC_EVENT_PARAMS, reserved);
    OFF(NV_ENC_EVENT_PARAMS, completionEvent);
    OFF(NV_ENC_EVENT_PARAMS, reserved1);
    OFF(NV_ENC_EVENT_PARAMS, reserved2);

    SIZE(NV_ENC_SEQUENCE_PARAM_PAYLOAD);
    OFF(NV_ENC_SEQUENCE_PARAM_PAYLOAD, version);
    OFF(NV_ENC_SEQUENCE_PARAM_PAYLOAD, inBufferSize);
    OFF(NV_ENC_SEQUENCE_PARAM_PAYLOAD, spsId);
    OFF(NV_ENC_SEQUENCE_PARAM_PAYLOAD, ppsId);
    OFF(NV_ENC_SEQUENCE_PARAM_PAYLOAD, spsppsBuffer);
    OFF(NV_ENC_SEQUENCE_PARAM_PAYLOAD, outSPSPPSPayloadSize);
    OFF(NV_ENC_SEQUENCE_PARAM_PAYLOAD, reserved);
    OFF(NV_ENC_SEQUENCE_PARAM_PAYLOAD, reserved2);
}

static void structs_function_list(void)
{
    SIZE(NV_ENCODE_API_FUNCTION_LIST);
    OFF(NV_ENCODE_API_FUNCTION_LIST, version);
    OFF(NV_ENCODE_API_FUNCTION_LIST, reserved);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncOpenEncodeSession);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetEncodeGUIDCount);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetEncodeProfileGUIDCount);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetEncodeProfileGUIDs);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetEncodeGUIDs);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetInputFormatCount);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetInputFormats);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetEncodeCaps);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetEncodePresetCount);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetEncodePresetGUIDs);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetEncodePresetConfig);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncInitializeEncoder);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncCreateInputBuffer);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncDestroyInputBuffer);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncCreateBitstreamBuffer);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncDestroyBitstreamBuffer);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncEncodePicture);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncLockBitstream);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncUnlockBitstream);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncLockInputBuffer);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncUnlockInputBuffer);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetEncodeStats);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetSequenceParams);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncRegisterAsyncEvent);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncUnregisterAsyncEvent);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncMapInputResource);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncUnmapInputResource);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncDestroyEncoder);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncInvalidateRefFrames);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncOpenEncodeSessionEx);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncRegisterResource);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncUnregisterResource);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncReconfigureEncoder);
    OFF(NV_ENCODE_API_FUNCTION_LIST, reserved1);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncCreateMVBuffer);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncDestroyMVBuffer);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncRunMotionEstimationOnly);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetLastErrorString);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncSetIOCudaStreams);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetEncodePresetConfigEx);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncGetSequenceParamEx);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncRestoreEncoderState);
    OFF(NV_ENCODE_API_FUNCTION_LIST, nvEncLookaheadPicture);
    OFF(NV_ENCODE_API_FUNCTION_LIST, reserved2);
}

static void structs_config(void)
{
    SIZE(NV_ENC_QP);
    OFF(NV_ENC_QP, qpInterP);
    OFF(NV_ENC_QP, qpInterB);
    OFF(NV_ENC_QP, qpIntra);

    SIZE(NV_ENC_RC_PARAMS);
    OFF(NV_ENC_RC_PARAMS, version);
    OFF(NV_ENC_RC_PARAMS, rateControlMode);
    OFF(NV_ENC_RC_PARAMS, constQP);
    OFF(NV_ENC_RC_PARAMS, averageBitRate);
    OFF(NV_ENC_RC_PARAMS, maxBitRate);
    OFF(NV_ENC_RC_PARAMS, vbvBufferSize);
    OFF(NV_ENC_RC_PARAMS, vbvInitialDelay);
    BIT(NV_ENC_RC_PARAMS, enableMinQP);
    BIT(NV_ENC_RC_PARAMS, enableLookahead);
    BIT(NV_ENC_RC_PARAMS, enableExtLookahead);
    OFF(NV_ENC_RC_PARAMS, minQP);
    OFF(NV_ENC_RC_PARAMS, maxQP);
    OFF(NV_ENC_RC_PARAMS, initialRCQP);
    OFF(NV_ENC_RC_PARAMS, temporallayerIdxMask);
    OFF(NV_ENC_RC_PARAMS, temporalLayerQP);
    OFF(NV_ENC_RC_PARAMS, targetQuality);
    OFF(NV_ENC_RC_PARAMS, targetQualityLSB);
    OFF(NV_ENC_RC_PARAMS, lookaheadDepth);
    OFF(NV_ENC_RC_PARAMS, lowDelayKeyFrameScale);
    OFF(NV_ENC_RC_PARAMS, yDcQPIndexOffset);
    OFF(NV_ENC_RC_PARAMS, uDcQPIndexOffset);
    OFF(NV_ENC_RC_PARAMS, vDcQPIndexOffset);
    OFF(NV_ENC_RC_PARAMS, qpMapMode);
    OFF(NV_ENC_RC_PARAMS, multiPass);
    OFF(NV_ENC_RC_PARAMS, alphaLayerBitrateRatio);
    OFF(NV_ENC_RC_PARAMS, cbQPIndexOffset);
    OFF(NV_ENC_RC_PARAMS, crQPIndexOffset);
    OFF(NV_ENC_RC_PARAMS, reserved2);
    OFF(NV_ENC_RC_PARAMS, lookaheadLevel);
    OFF(NV_ENC_RC_PARAMS, viewBitrateRatios);
    OFF(NV_ENC_RC_PARAMS, reserved3);
    OFF(NV_ENC_RC_PARAMS, reserved1);

    SIZE(NV_ENC_CONFIG_AV1);
    OFF(NV_ENC_CONFIG_AV1, level);
    OFF(NV_ENC_CONFIG_AV1, tier);
    OFF(NV_ENC_CONFIG_AV1, minPartSize);
    OFF(NV_ENC_CONFIG_AV1, maxPartSize);
    BIT(NV_ENC_CONFIG_AV1, outputAnnexBFormat);
    BIT(NV_ENC_CONFIG_AV1, disableSeqHdr);
    BIT(NV_ENC_CONFIG_AV1, repeatSeqHdr);
    BIT(NV_ENC_CONFIG_AV1, enableIntraRefresh);
    BIT(NV_ENC_CONFIG_AV1, chromaFormatIDC);
    BIT(NV_ENC_CONFIG_AV1, enableLTR);
    OFF(NV_ENC_CONFIG_AV1, idrPeriod);
    OFF(NV_ENC_CONFIG_AV1, intraRefreshPeriod);
    OFF(NV_ENC_CONFIG_AV1, intraRefreshCnt);
    OFF(NV_ENC_CONFIG_AV1, maxNumRefFramesInDPB);
    OFF(NV_ENC_CONFIG_AV1, numTileColumns);
    OFF(NV_ENC_CONFIG_AV1, numTileRows);
    OFF(NV_ENC_CONFIG_AV1, reserved2);
    OFF(NV_ENC_CONFIG_AV1, tileWidths);
    OFF(NV_ENC_CONFIG_AV1, tileHeights);
    OFF(NV_ENC_CONFIG_AV1, maxTemporalLayersMinus1);
    OFF(NV_ENC_CONFIG_AV1, colorPrimaries);
    OFF(NV_ENC_CONFIG_AV1, transferCharacteristics);
    OFF(NV_ENC_CONFIG_AV1, matrixCoefficients);
    OFF(NV_ENC_CONFIG_AV1, colorRange);
    OFF(NV_ENC_CONFIG_AV1, chromaSamplePosition);
    OFF(NV_ENC_CONFIG_AV1, useBFramesAsRef);
    OFF(NV_ENC_CONFIG_AV1, filmGrainParams);
    OFF(NV_ENC_CONFIG_AV1, numFwdRefs);
    OFF(NV_ENC_CONFIG_AV1, numBwdRefs);
    OFF(NV_ENC_CONFIG_AV1, outputBitDepth);
    OFF(NV_ENC_CONFIG_AV1, inputBitDepth);
    OFF(NV_ENC_CONFIG_AV1, ltrNumFrames);
    OFF(NV_ENC_CONFIG_AV1, numTemporalLayers);
    OFF(NV_ENC_CONFIG_AV1, tfLevel);
    OFF(NV_ENC_CONFIG_AV1, reserved1);
    OFF(NV_ENC_CONFIG_AV1, reserved3);

    SIZE(NV_ENC_CONFIG_H264_VUI_PARAMETERS);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, overscanInfoPresentFlag);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, overscanInfo);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, videoSignalTypePresentFlag);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, videoFormat);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, videoFullRangeFlag);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, colourDescriptionPresentFlag);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, colourPrimaries);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, transferCharacteristics);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, colourMatrix);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, chromaSampleLocationFlag);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, chromaSampleLocationTop);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, chromaSampleLocationBot);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, bitstreamRestrictionFlag);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, timingInfoPresentFlag);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, numUnitInTicks);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, timeScale);
    OFF(NV_ENC_CONFIG_H264_VUI_PARAMETERS, reserved);

    SIZE(NV_ENC_CONFIG_H264);
    BIT(NV_ENC_CONFIG_H264, enableTemporalSVC);
    BIT(NV_ENC_CONFIG_H264, hierarchicalPFrames);
    BIT(NV_ENC_CONFIG_H264, hierarchicalBFrames);
    BIT(NV_ENC_CONFIG_H264, outputBufferingPeriodSEI);
    BIT(NV_ENC_CONFIG_H264, outputPictureTimingSEI);
    BIT(NV_ENC_CONFIG_H264, outputAUD);
    BIT(NV_ENC_CONFIG_H264, disableSPSPPS);
    BIT(NV_ENC_CONFIG_H264, enableIntraRefresh);
    BIT(NV_ENC_CONFIG_H264, repeatSPSPPS);
    BIT(NV_ENC_CONFIG_H264, enableLTR);
    BIT(NV_ENC_CONFIG_H264, enableFillerDataInsertion);
    OFF(NV_ENC_CONFIG_H264, level);
    OFF(NV_ENC_CONFIG_H264, idrPeriod);
    OFF(NV_ENC_CONFIG_H264, separateColourPlaneFlag);
    OFF(NV_ENC_CONFIG_H264, disableDeblockingFilterIDC);
    OFF(NV_ENC_CONFIG_H264, numTemporalLayers);
    OFF(NV_ENC_CONFIG_H264, spsId);
    OFF(NV_ENC_CONFIG_H264, ppsId);
    OFF(NV_ENC_CONFIG_H264, adaptiveTransformMode);
    OFF(NV_ENC_CONFIG_H264, fmoMode);
    OFF(NV_ENC_CONFIG_H264, bdirectMode);
    OFF(NV_ENC_CONFIG_H264, entropyCodingMode);
    OFF(NV_ENC_CONFIG_H264, stereoMode);
    OFF(NV_ENC_CONFIG_H264, intraRefreshPeriod);
    OFF(NV_ENC_CONFIG_H264, intraRefreshCnt);
    OFF(NV_ENC_CONFIG_H264, maxNumRefFrames);
    OFF(NV_ENC_CONFIG_H264, sliceMode);
    OFF(NV_ENC_CONFIG_H264, sliceModeData);
    OFF(NV_ENC_CONFIG_H264, h264VUIParameters);
    OFF(NV_ENC_CONFIG_H264, ltrNumFrames);
    OFF(NV_ENC_CONFIG_H264, ltrTrustMode);
    OFF(NV_ENC_CONFIG_H264, chromaFormatIDC);
    OFF(NV_ENC_CONFIG_H264, maxTemporalLayers);
    OFF(NV_ENC_CONFIG_H264, useBFramesAsRef);
    OFF(NV_ENC_CONFIG_H264, numRefL0);
    OFF(NV_ENC_CONFIG_H264, numRefL1);
    OFF(NV_ENC_CONFIG_H264, outputBitDepth);
    OFF(NV_ENC_CONFIG_H264, inputBitDepth);
    OFF(NV_ENC_CONFIG_H264, tfLevel);
    OFF(NV_ENC_CONFIG_H264, reserved1);
    OFF(NV_ENC_CONFIG_H264, reserved2);

    SIZE(NV_ENC_CONFIG_HEVC);
    BIT(NV_ENC_CONFIG_HEVC, outputBufferingPeriodSEI);
    BIT(NV_ENC_CONFIG_HEVC, outputPictureTimingSEI);
    BIT(NV_ENC_CONFIG_HEVC, outputAUD);
    BIT(NV_ENC_CONFIG_HEVC, enableLTR);
    BIT(NV_ENC_CONFIG_HEVC, disableSPSPPS);
    BIT(NV_ENC_CONFIG_HEVC, repeatSPSPPS);
    BIT(NV_ENC_CONFIG_HEVC, enableIntraRefresh);
    BIT(NV_ENC_CONFIG_HEVC, chromaFormatIDC);
    BIT(NV_ENC_CONFIG_HEVC, enableFillerDataInsertion);
    BIT(NV_ENC_CONFIG_HEVC, enableAlphaLayerEncoding);
    BIT(NV_ENC_CONFIG_HEVC, enableTemporalSVC);
    OFF(NV_ENC_CONFIG_HEVC, level);
    OFF(NV_ENC_CONFIG_HEVC, tier);
    OFF(NV_ENC_CONFIG_HEVC, minCUSize);
    OFF(NV_ENC_CONFIG_HEVC, maxCUSize);
    OFF(NV_ENC_CONFIG_HEVC, idrPeriod);
    OFF(NV_ENC_CONFIG_HEVC, intraRefreshPeriod);
    OFF(NV_ENC_CONFIG_HEVC, intraRefreshCnt);
    OFF(NV_ENC_CONFIG_HEVC, maxNumRefFramesInDPB);
    OFF(NV_ENC_CONFIG_HEVC, ltrNumFrames);
    OFF(NV_ENC_CONFIG_HEVC, vpsId);
    OFF(NV_ENC_CONFIG_HEVC, spsId);
    OFF(NV_ENC_CONFIG_HEVC, ppsId);
    OFF(NV_ENC_CONFIG_HEVC, sliceMode);
    OFF(NV_ENC_CONFIG_HEVC, sliceModeData);
    OFF(NV_ENC_CONFIG_HEVC, maxTemporalLayersMinus1);
    OFF(NV_ENC_CONFIG_HEVC, hevcVUIParameters);
    OFF(NV_ENC_CONFIG_HEVC, ltrTrustMode);
    OFF(NV_ENC_CONFIG_HEVC, useBFramesAsRef);
    OFF(NV_ENC_CONFIG_HEVC, numRefL0);
    OFF(NV_ENC_CONFIG_HEVC, numRefL1);
    OFF(NV_ENC_CONFIG_HEVC, tfLevel);
    OFF(NV_ENC_CONFIG_HEVC, disableDeblockingFilterIDC);
    OFF(NV_ENC_CONFIG_HEVC, outputBitDepth);
    OFF(NV_ENC_CONFIG_HEVC, inputBitDepth);
    OFF(NV_ENC_CONFIG_HEVC, numTemporalLayers);
    OFF(NV_ENC_CONFIG_HEVC, numViews);
    OFF(NV_ENC_CONFIG_HEVC, reserved1);
    OFF(NV_ENC_CONFIG_HEVC, reserved2);

    SIZE(NV_ENC_CODEC_CONFIG);
    OFF(NV_ENC_CODEC_CONFIG, h264Config);
    OFF(NV_ENC_CODEC_CONFIG, hevcConfig);
    OFF(NV_ENC_CODEC_CONFIG, av1Config);
    OFF(NV_ENC_CODEC_CONFIG, reserved);

    SIZE(NV_ENC_CONFIG);
    OFF(NV_ENC_CONFIG, version);
    OFF(NV_ENC_CONFIG, profileGUID);
    OFF(NV_ENC_CONFIG, gopLength);
    OFF(NV_ENC_CONFIG, frameIntervalP);
    OFF(NV_ENC_CONFIG, monoChromeEncoding);
    OFF(NV_ENC_CONFIG, frameFieldMode);
    OFF(NV_ENC_CONFIG, mvPrecision);
    OFF(NV_ENC_CONFIG, rcParams);
    OFF(NV_ENC_CONFIG, encodeCodecConfig);
    OFF(NV_ENC_CONFIG, reserved);
    OFF(NV_ENC_CONFIG, reserved2);

    SIZE(NV_ENC_PRESET_CONFIG);
    OFF(NV_ENC_PRESET_CONFIG, version);
    OFF(NV_ENC_PRESET_CONFIG, reserved);
    OFF(NV_ENC_PRESET_CONFIG, presetCfg);
    OFF(NV_ENC_PRESET_CONFIG, reserved1);
    OFF(NV_ENC_PRESET_CONFIG, reserved2);
}

static void structs_initialize(void)
{
    SIZE(NVENC_EXTERNAL_ME_HINT_COUNTS_PER_BLOCKTYPE);
    BIT(NVENC_EXTERNAL_ME_HINT_COUNTS_PER_BLOCKTYPE, numCandsPerBlk16x16);
    OFF(NVENC_EXTERNAL_ME_HINT_COUNTS_PER_BLOCKTYPE, reserved1);

    SIZE(NV_ENC_INITIALIZE_PARAMS);
    OFF(NV_ENC_INITIALIZE_PARAMS, version);
    OFF(NV_ENC_INITIALIZE_PARAMS, encodeGUID);
    OFF(NV_ENC_INITIALIZE_PARAMS, presetGUID);
    OFF(NV_ENC_INITIALIZE_PARAMS, encodeWidth);
    OFF(NV_ENC_INITIALIZE_PARAMS, encodeHeight);
    OFF(NV_ENC_INITIALIZE_PARAMS, darWidth);
    OFF(NV_ENC_INITIALIZE_PARAMS, darHeight);
    OFF(NV_ENC_INITIALIZE_PARAMS, frameRateNum);
    OFF(NV_ENC_INITIALIZE_PARAMS, frameRateDen);
    OFF(NV_ENC_INITIALIZE_PARAMS, enableEncodeAsync);
    OFF(NV_ENC_INITIALIZE_PARAMS, enablePTD);
    BIT(NV_ENC_INITIALIZE_PARAMS, reportSliceOffsets);
    BIT(NV_ENC_INITIALIZE_PARAMS, splitEncodeMode);
    OFF(NV_ENC_INITIALIZE_PARAMS, privDataSize);
    OFF(NV_ENC_INITIALIZE_PARAMS, reserved);
    OFF(NV_ENC_INITIALIZE_PARAMS, privData);
    OFF(NV_ENC_INITIALIZE_PARAMS, encodeConfig);
    OFF(NV_ENC_INITIALIZE_PARAMS, maxEncodeWidth);
    OFF(NV_ENC_INITIALIZE_PARAMS, maxEncodeHeight);
    OFF(NV_ENC_INITIALIZE_PARAMS, maxMEHintCountsPerBlock);
    OFF(NV_ENC_INITIALIZE_PARAMS, tuningInfo);
    OFF(NV_ENC_INITIALIZE_PARAMS, bufferFormat);
    OFF(NV_ENC_INITIALIZE_PARAMS, numStateBuffers);
    OFF(NV_ENC_INITIALIZE_PARAMS, outputStatsLevel);
    OFF(NV_ENC_INITIALIZE_PARAMS, reserved1);
    OFF(NV_ENC_INITIALIZE_PARAMS, reserved2);

    SIZE(NV_ENC_RECONFIGURE_PARAMS);
    OFF(NV_ENC_RECONFIGURE_PARAMS, version);
    OFF(NV_ENC_RECONFIGURE_PARAMS, reserved);
    OFF(NV_ENC_RECONFIGURE_PARAMS, reInitEncodeParams);
    BIT(NV_ENC_RECONFIGURE_PARAMS, resetEncoder);
    BIT(NV_ENC_RECONFIGURE_PARAMS, forceIDR);
    OFF(NV_ENC_RECONFIGURE_PARAMS, reserved2);
}

static void structs_io(void)
{
    SIZE(NV_ENC_REGISTER_RESOURCE);
    OFF(NV_ENC_REGISTER_RESOURCE, version);
    OFF(NV_ENC_REGISTER_RESOURCE, resourceType);
    OFF(NV_ENC_REGISTER_RESOURCE, width);
    OFF(NV_ENC_REGISTER_RESOURCE, height);
    OFF(NV_ENC_REGISTER_RESOURCE, pitch);
    OFF(NV_ENC_REGISTER_RESOURCE, subResourceIndex);
    OFF(NV_ENC_REGISTER_RESOURCE, resourceToRegister);
    OFF(NV_ENC_REGISTER_RESOURCE, registeredResource);
    OFF(NV_ENC_REGISTER_RESOURCE, bufferFormat);
    OFF(NV_ENC_REGISTER_RESOURCE, bufferUsage);
    OFF(NV_ENC_REGISTER_RESOURCE, pInputFencePoint);
    OFF(NV_ENC_REGISTER_RESOURCE, chromaOffset);
    OFF(NV_ENC_REGISTER_RESOURCE, chromaOffsetIn);
    OFF(NV_ENC_REGISTER_RESOURCE, reserved1);
    OFF(NV_ENC_REGISTER_RESOURCE, reserved2);

    SIZE(NV_ENC_MAP_INPUT_RESOURCE);
    OFF(NV_ENC_MAP_INPUT_RESOURCE, version);
    OFF(NV_ENC_MAP_INPUT_RESOURCE, subResourceIndex);
    OFF(NV_ENC_MAP_INPUT_RESOURCE, inputResource);
    OFF(NV_ENC_MAP_INPUT_RESOURCE, registeredResource);
    OFF(NV_ENC_MAP_INPUT_RESOURCE, mappedResource);
    OFF(NV_ENC_MAP_INPUT_RESOURCE, mappedBufferFmt);
    OFF(NV_ENC_MAP_INPUT_RESOURCE, reserved1);
    OFF(NV_ENC_MAP_INPUT_RESOURCE, reserved2);

    SIZE(NV_ENC_CREATE_BITSTREAM_BUFFER);
    OFF(NV_ENC_CREATE_BITSTREAM_BUFFER, version);
    OFF(NV_ENC_CREATE_BITSTREAM_BUFFER, size);
    OFF(NV_ENC_CREATE_BITSTREAM_BUFFER, memoryHeap);
    OFF(NV_ENC_CREATE_BITSTREAM_BUFFER, reserved);
    OFF(NV_ENC_CREATE_BITSTREAM_BUFFER, bitstreamBuffer);
    OFF(NV_ENC_CREATE_BITSTREAM_BUFFER, bitstreamBufferPtr);
    OFF(NV_ENC_CREATE_BITSTREAM_BUFFER, reserved1);
    OFF(NV_ENC_CREATE_BITSTREAM_BUFFER, reserved2);

    SIZE(NV_ENC_CODEC_PIC_PARAMS);

    SIZE(NV_ENC_PIC_PARAMS);
    OFF(NV_ENC_PIC_PARAMS, version);
    OFF(NV_ENC_PIC_PARAMS, inputWidth);
    OFF(NV_ENC_PIC_PARAMS, inputHeight);
    OFF(NV_ENC_PIC_PARAMS, inputPitch);
    OFF(NV_ENC_PIC_PARAMS, encodePicFlags);
    OFF(NV_ENC_PIC_PARAMS, frameIdx);
    OFF(NV_ENC_PIC_PARAMS, inputTimeStamp);
    OFF(NV_ENC_PIC_PARAMS, inputDuration);
    OFF(NV_ENC_PIC_PARAMS, inputBuffer);
    OFF(NV_ENC_PIC_PARAMS, outputBitstream);
    OFF(NV_ENC_PIC_PARAMS, completionEvent);
    OFF(NV_ENC_PIC_PARAMS, bufferFmt);
    OFF(NV_ENC_PIC_PARAMS, pictureStruct);
    OFF(NV_ENC_PIC_PARAMS, pictureType);
    OFF(NV_ENC_PIC_PARAMS, codecPicParams);
    OFF(NV_ENC_PIC_PARAMS, meHintCountsPerBlock);
    OFF(NV_ENC_PIC_PARAMS, meExternalHints);
    OFF(NV_ENC_PIC_PARAMS, reserved2);
    OFF(NV_ENC_PIC_PARAMS, reserved5);
    OFF(NV_ENC_PIC_PARAMS, qpDeltaMap);
    OFF(NV_ENC_PIC_PARAMS, qpDeltaMapSize);
    OFF(NV_ENC_PIC_PARAMS, reservedBitFields);
    OFF(NV_ENC_PIC_PARAMS, meHintRefPicDist);
    OFF(NV_ENC_PIC_PARAMS, diffPicNumHint);
    OFF(NV_ENC_PIC_PARAMS, alphaBuffer);
    OFF(NV_ENC_PIC_PARAMS, meExternalSbHints);
    OFF(NV_ENC_PIC_PARAMS, meSbHintsCount);
    OFF(NV_ENC_PIC_PARAMS, stateBufferIdx);
    OFF(NV_ENC_PIC_PARAMS, outputReconBuffer);
    OFF(NV_ENC_PIC_PARAMS, reserved3);
    OFF(NV_ENC_PIC_PARAMS, reserved6);

    SIZE(NV_ENC_LOCK_BITSTREAM);
    OFF(NV_ENC_LOCK_BITSTREAM, version);
    BIT(NV_ENC_LOCK_BITSTREAM, doNotWait);
    OFF(NV_ENC_LOCK_BITSTREAM, outputBitstream);
    OFF(NV_ENC_LOCK_BITSTREAM, sliceOffsets);
    OFF(NV_ENC_LOCK_BITSTREAM, frameIdx);
    OFF(NV_ENC_LOCK_BITSTREAM, hwEncodeStatus);
    OFF(NV_ENC_LOCK_BITSTREAM, numSlices);
    OFF(NV_ENC_LOCK_BITSTREAM, bitstreamSizeInBytes);
    OFF(NV_ENC_LOCK_BITSTREAM, outputTimeStamp);
    OFF(NV_ENC_LOCK_BITSTREAM, outputDuration);
    OFF(NV_ENC_LOCK_BITSTREAM, bitstreamBufferPtr);
    OFF(NV_ENC_LOCK_BITSTREAM, pictureType);
    OFF(NV_ENC_LOCK_BITSTREAM, pictureStruct);
    OFF(NV_ENC_LOCK_BITSTREAM, frameAvgQP);
    OFF(NV_ENC_LOCK_BITSTREAM, frameSatd);
    OFF(NV_ENC_LOCK_BITSTREAM, ltrFrameIdx);
    OFF(NV_ENC_LOCK_BITSTREAM, ltrFrameBitmap);
    OFF(NV_ENC_LOCK_BITSTREAM, temporalId);
    OFF(NV_ENC_LOCK_BITSTREAM, intraMBCount);
    OFF(NV_ENC_LOCK_BITSTREAM, interMBCount);
    OFF(NV_ENC_LOCK_BITSTREAM, averageMVX);
    OFF(NV_ENC_LOCK_BITSTREAM, averageMVY);
    OFF(NV_ENC_LOCK_BITSTREAM, alphaLayerSizeInBytes);
    OFF(NV_ENC_LOCK_BITSTREAM, outputStatsPtrSize);
    OFF(NV_ENC_LOCK_BITSTREAM, reserved);
    OFF(NV_ENC_LOCK_BITSTREAM, outputStatsPtr);
    OFF(NV_ENC_LOCK_BITSTREAM, frameIdxDisplay);
    OFF(NV_ENC_LOCK_BITSTREAM, reserved1);
    OFF(NV_ENC_LOCK_BITSTREAM, reserved2);
    OFF(NV_ENC_LOCK_BITSTREAM, reservedInternal);
}

static void constants(void)
{
    CONSTANT(NVENCAPI_MAJOR_VERSION);
    CONSTANT(NVENCAPI_MINOR_VERSION);
    CONSTANT(NVENCAPI_VERSION);
    CONSTANT(NV_MAX_SEQ_HDR_LEN);

    CONSTANT(NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER);
    CONSTANT(NV_ENC_CAPS_PARAM_VER);
    CONSTANT(NV_ENC_EVENT_PARAMS_VER);
    CONSTANT(NV_ENC_SEQUENCE_PARAM_PAYLOAD_VER);
    CONSTANT(NV_ENCODE_API_FUNCTION_LIST_VER);
    CONSTANT(NV_ENC_CONFIG_VER);
    CONSTANT(NV_ENC_PRESET_CONFIG_VER);
    CONSTANT(NV_ENC_INITIALIZE_PARAMS_VER);
    CONSTANT(NV_ENC_RECONFIGURE_PARAMS_VER);
    CONSTANT(NV_ENC_REGISTER_RESOURCE_VER);
    CONSTANT(NV_ENC_MAP_INPUT_RESOURCE_VER);
    CONSTANT(NV_ENC_CREATE_BITSTREAM_BUFFER_VER);
    CONSTANT(NV_ENC_PIC_PARAMS_VER);
    CONSTANT(NV_ENC_LOCK_BITSTREAM_VER);

    CONSTANT(NV_ENC_SUCCESS);
    CONSTANT(NV_ENC_ERR_NO_ENCODE_DEVICE);
    CONSTANT(NV_ENC_ERR_UNSUPPORTED_DEVICE);
    CONSTANT(NV_ENC_ERR_INVALID_ENCODERDEVICE);
    CONSTANT(NV_ENC_ERR_INVALID_DEVICE);
    CONSTANT(NV_ENC_ERR_DEVICE_NOT_EXIST);
    CONSTANT(NV_ENC_ERR_INVALID_PTR);
    CONSTANT(NV_ENC_ERR_INVALID_EVENT);
    CONSTANT(NV_ENC_ERR_INVALID_PARAM);
    CONSTANT(NV_ENC_ERR_INVALID_CALL);
    CONSTANT(NV_ENC_ERR_OUT_OF_MEMORY);
    CONSTANT(NV_ENC_ERR_ENCODER_NOT_INITIALIZED);
    CONSTANT(NV_ENC_ERR_UNSUPPORTED_PARAM);
    CONSTANT(NV_ENC_ERR_LOCK_BUSY);
    CONSTANT(NV_ENC_ERR_NOT_ENOUGH_BUFFER);
    CONSTANT(NV_ENC_ERR_INVALID_VERSION);
    CONSTANT(NV_ENC_ERR_MAP_FAILED);
    CONSTANT(NV_ENC_ERR_NEED_MORE_INPUT);
    CONSTANT(NV_ENC_ERR_ENCODER_BUSY);
    CONSTANT(NV_ENC_ERR_EVENT_NOT_REGISTERD);
    CONSTANT(NV_ENC_ERR_GENERIC);
    CONSTANT(NV_ENC_ERR_INCOMPATIBLE_CLIENT_KEY);
    CONSTANT(NV_ENC_ERR_UNIMPLEMENTED);
    CONSTANT(NV_ENC_ERR_RESOURCE_REGISTER_FAILED);
    CONSTANT(NV_ENC_ERR_RESOURCE_NOT_REGISTERED);
    CONSTANT(NV_ENC_ERR_RESOURCE_NOT_MAPPED);
    CONSTANT(NV_ENC_ERR_NEED_MORE_OUTPUT);

    CONSTANT(NV_ENC_DEVICE_TYPE_DIRECTX);
    CONSTANT(NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX);
    CONSTANT(NV_ENC_INPUT_IMAGE);
    CONSTANT(NV_ENC_BUFFER_FORMAT_NV12);
    CONSTANT(NV_ENC_BUFFER_FORMAT_YUV420_10BIT);
    CONSTANT(NV_ENC_BUFFER_FORMAT_AYUV);
    CONSTANT(NV_ENC_PARAMS_RC_VBR);
    CONSTANT(NV_ENC_PARAMS_RC_CBR);
    CONSTANT(NV_ENC_QP_MAP_DISABLED);
    CONSTANT(NV_ENC_QP_MAP_DELTA);
    CONSTANT(NV_ENC_PIC_STRUCT_FRAME);
    CONSTANT(NV_ENC_PIC_TYPE_IDR);
    CONSTANT(NV_ENC_PIC_FLAG_FORCEIDR);
    CONSTANT(NV_ENC_PIC_FLAG_OUTPUT_SPSPPS);
    CONSTANT(NV_ENC_PIC_FLAG_EOS);
    CONSTANT(NV_ENC_TUNING_INFO_HIGH_QUALITY);
    CONSTANT(NV_ENC_LOOKAHEAD_LEVEL_0);
    CONSTANT(NV_ENC_BFRAME_REF_MODE_DISABLED);
    CONSTANT(NV_ENC_BIT_DEPTH_8);
    CONSTANT(NV_ENC_BIT_DEPTH_10);
    CONSTANT(NV_ENC_VUI_COLOR_PRIMARIES_BT709);
    CONSTANT(NV_ENC_VUI_COLOR_PRIMARIES_BT2020);
    CONSTANT(NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709);
    CONSTANT(NV_ENC_VUI_TRANSFER_CHARACTERISTIC_SMPTE2084);
    CONSTANT(NV_ENC_VUI_MATRIX_COEFFS_BT709);
    CONSTANT(NV_ENC_VUI_MATRIX_COEFFS_BT2020_NCL);
    CONSTANT(NV_ENC_VUI_VIDEO_FORMAT_UNSPECIFIED);
    CONSTANT(NV_ENC_LEVEL_AUTOSELECT);

    CONSTANT(NV_ENC_CAPS_WIDTH_MAX);
    CONSTANT(NV_ENC_CAPS_HEIGHT_MAX);
    CONSTANT(NV_ENC_CAPS_ASYNC_ENCODE_SUPPORT);
    CONSTANT(NV_ENC_CAPS_SUPPORT_YUV444_ENCODE);
    CONSTANT(NV_ENC_CAPS_SUPPORT_10BIT_ENCODE);
    CONSTANT(NV_ENC_CAPS_WIDTH_MIN);
    CONSTANT(NV_ENC_CAPS_HEIGHT_MIN);

    GUIDV(NV_ENC_CODEC_H264_GUID);
    GUIDV(NV_ENC_CODEC_HEVC_GUID);
    GUIDV(NV_ENC_CODEC_AV1_GUID);
    GUIDV(NV_ENC_H264_PROFILE_HIGH_GUID);
    GUIDV(NV_ENC_HEVC_PROFILE_MAIN_GUID);
    GUIDV(NV_ENC_HEVC_PROFILE_MAIN10_GUID);
    GUIDV(NV_ENC_HEVC_PROFILE_FREXT_GUID);
    GUIDV(NV_ENC_AV1_PROFILE_MAIN_GUID);
    GUIDV(NV_ENC_PRESET_P4_GUID);
}

int main(void)
{
    structs_session();
    structs_function_list();
    structs_config();
    structs_initialize();
    structs_io();
    constants();
    return 0;
}
