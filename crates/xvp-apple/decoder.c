// ABI glue between FFmpeg and Core Media. All state belongs to one worker.
// XVP provides AVIO callbacks. FFmpeg has no file or network protocols.
#include <CoreMedia/CoreMedia.h>
#include <CoreVideo/CoreVideo.h>
#include <VideoToolbox/VTDecompressionSession.h>
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>
#include <libavutil/avstring.h>
#include <libavutil/mathematics.h>
#include <libavutil/mastering_display_metadata.h>
#include <libavutil/hdr_dynamic_metadata.h>
#include <libavutil/intreadwrite.h>
#include <libavutil/opt.h>
#include <libavutil/pixdesc.h>
#include <libavutil/hwcontext.h>
#include <math.h>
#include <string.h>
#include <ass/ass.h>

typedef struct {
    int index;
    AVCodecContext *context;
    double next;
} Track;

// Live: queue video to reach the next audio burst. Finite, advanced
// subtitles: queue both A/V streams to reach future caption packets.
// The two policies never run together. Allocate packets only as needed.
enum { VIDEO_PACKETS = 24, CAPTION_PACKETS = 256, QUEUE_BYTES = 2 * 1024 * 1024 };
enum { MAX_PIXELS = 4096 * 2304 };
// Status of xvp_decoder_next for one skipped packet or frame. The Rust
// decoder decides how much damage to accept.
enum { DAMAGE = 4, PREROLL = 5, MIX_FAILURE = -20, HARDWARE_LOST = -21 };
typedef struct {
    AVPacket *packets[CAPTION_PACKETS];
    unsigned first, count;
    size_t bytes;
    double lead;
    int terminal;
} PacketQueue;

typedef void (*CaptionData)(void *, const uint8_t *, size_t);
typedef int (*ProcessAudio)(void *, int16_t *, uint32_t, uint32_t, uint32_t, double);
typedef int (*MapRow)(void *, int, size_t, const uint8_t *, const uint8_t *, const uint8_t *,
                      uint8_t *);
typedef int (*VerifyRpza)(void *, const uint8_t *, size_t, uint32_t, uint32_t);

typedef struct {
    VerifyRpza verify;
    int64_t pts;
    int packets, bytes;
} RpzaPreroll;

typedef struct {
    CMSampleBufferRef buffer;
    double pts, duration, timestamp;
    int video, ass, size, matrix;
    const uint8_t *text;
    int measured_pts;
    double previous_video_pts;
    uint32_t pcm_rate, pcm_frames, pcm_channels;
} Sample;

typedef struct {
    uint8_t *data[3];
    int stride[3], width[3], height[3], format;
} FieldPicture;
typedef int (*FilterFields)(void *, FieldPicture *, Sample *);
// What to add to the times of a packet, in seconds.
typedef double (*SpliceClock)(void *, int track, double at, double duration);

typedef struct {
    ProcessAudio process;
    CaptionData caption;
    MapRow map;
    FilterFields filter;
    SpliceClock splice;
    AVFormatContext *format;
    AVIOContext *io;
    AVPacket *packet;
    AVFrame *frame, *held;
    Sample candidate;
    int seeking_picture, deferred_picture;
    Track video, audio, *active;
    PacketQueue queue;
    RpzaPreroll rpza;
    AVCodecContext *bitmap;
    AVSubtitle sub;
    int drain, subtitle, second_subtitle;
    double origin, audio_end;
    double picture_start, picture_end;
    double previous_video_pts;
    SwsContext *scale;
    SwrContext *resample;
    CVPixelBufferPoolRef pool;
    int width, height, hardware, surround;
    // Whether the source cannot go back, and whether its video decoder was just renewed.
    int live, renewed;
    OSType pixel_format;
    AVChannelLayout channels;
    int rate, sample_format;
} Decoder;

// Strings belong to the demuxer. The worker copies them before the next read.
typedef struct {
    const char *codec, *language, *title;
    int kind, width, height, channels, rate, selected, flags;
    double start, end;
} MediaInfo;

static const char *tag(AVDictionary *metadata, const char *key) {
    const AVDictionaryEntry *entry = av_dict_get(metadata, key, NULL, 0);
    return entry ? entry->value : NULL;
}

// Some MP4 muxers put the mix or camera name in the handler. Ignore common
// placeholders and use only short, single-line labels from the demuxer.
static const char *track_handler(AVDictionary *metadata) {
    const char *name = tag(metadata, "handler_name");
    size_t length = name ? av_strnlen(name, 129) : 0;
    if (!length || length > 128 || name[0] == ' ' || name[length - 1] == ' ')
        return NULL;
    for (size_t i = 0; i < length; ++i)
        if ((unsigned char)name[i] < 32 || name[i] == 127)
            return NULL;
    static const char *const generic[] = {
        "SoundHandler",
        "Sound Handler",
        "Sound Media Handler",
        "Apple Sound Media Handler",
        "AudioHandler",
        "Audio Handler",
        "Audio Media Handler",
        "Core Media Audio",
        "Audio",
        "Sound",
        "Audio Track",
        "AudioTrack",
        "Default",
        "Unknown",
        "VideoHandler",
        "Video Handler",
        "Video Media Handler",
        "Core Media Video",
        "Apple Video Media Handler",
        "Video",
        "Video Track",
    };
    for (size_t i = 0; i < sizeof(generic) / sizeof(*generic); ++i)
        if (!av_strcasecmp(name, generic[i]))
            return NULL;
    return name;
}

// Borrowed until the next demuxer operation. The reader decides which
// dictionary keys to request and checks the compressed picture framing.
const char *xvp_decoder_tag(Decoder *d, const char *name) { return tag(d->format->metadata, name); }

const uint8_t *xvp_decoder_cover(Decoder *d, int *length) {
    for (unsigned i = 0; i < d->format->nb_streams && i < 64; ++i) {
        const AVStream *stream = d->format->streams[i];
        const AVPacket *picture = &stream->attached_pic;
        const enum AVCodecID codec = stream->codecpar->codec_id;
        if ((stream->disposition & AV_DISPOSITION_ATTACHED_PIC) &&
            (codec == AV_CODEC_ID_MJPEG || codec == AV_CODEC_ID_PNG) && picture->data &&
            picture->size > 0 && picture->size <= 2 * 1024 * 1024) {
            *length = picture->size;
            return picture->data;
        }
    }
    return NULL;
}

int xvp_decoder_info(Decoder *d, int chapter, unsigned index, MediaInfo *info) {
    if (chapter) {
        if (index >= d->format->nb_chapters)
            return 0;
        AVChapter *c = d->format->chapters[index];
        info->title = tag(c->metadata, "title");
        info->start = c->start * av_q2d(c->time_base);
        info->end = c->end * av_q2d(c->time_base);
        return 1;
    }
    if (index >= d->format->nb_streams)
        return 0;
    AVStream *stream = d->format->streams[index];
    AVCodecParameters *p = stream->codecpar;
    info->kind = p->codec_type == AVMEDIA_TYPE_VIDEO      ? 1
                 : p->codec_type == AVMEDIA_TYPE_AUDIO    ? 2
                 : p->codec_type == AVMEDIA_TYPE_SUBTITLE ? 3
                                                          : 0;
    info->selected = index == d->audio.index || index == d->video.index || index == d->subtitle;
    info->flags = stream->disposition;
    info->width = p->width;
    info->height = p->height;
    info->channels = p->ch_layout.nb_channels;
    info->rate = p->sample_rate;
    info->language = tag(stream->metadata, "language");
    info->title = tag(stream->metadata, "title");
    if (!info->title &&
        (p->codec_type == AVMEDIA_TYPE_AUDIO || p->codec_type == AVMEDIA_TYPE_VIDEO))
        info->title = track_handler(stream->metadata);
    info->codec = avcodec_get_name(p->codec_id);
    return 1;
}

// How to hold the pictures of a stream, or of the video that plays if the index is negative.
// These are the four numbers of the matrix that turn and flip. 1 is 65536 there.
int xvp_decoder_matrix(const Decoder *d, int index, int32_t numbers[4]) {
    if (index < 0)
        index = d->video.index;
    if (index < 0 || (unsigned)index >= d->format->nb_streams)
        return 0;
    const AVCodecParameters *p = d->format->streams[index]->codecpar;
    const AVPacketSideData *side = av_packet_side_data_get(
        p->coded_side_data, p->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
    if (!side || side->size < 9 * sizeof(int32_t))
        return 0;
    const int places[] = {0, 1, 3, 4};
    for (int i = 0; i < 4; i++)
        memcpy(numbers + i, side->data + places[i] * sizeof(int32_t), sizeof(int32_t));
    return 1;
}

// All returned byte spans are borrowed from this decoder. The Rust worker
// copies attachments before decoding and bitmap rows before the next read.
const uint8_t *xvp_extra(Decoder *d, int index, int *size) {
    int font = index >= 0;
    if (!font)
        index = d->subtitle;
    if (index < 0 || (unsigned)index >= d->format->nb_streams)
        return NULL;
    AVCodecParameters *p = d->format->streams[index]->codecpar;
    if (font ? (p->codec_id != AV_CODEC_ID_TTF && p->codec_id != AV_CODEC_ID_OTF)
             : (p->codec_id != AV_CODEC_ID_ASS && p->codec_id != AV_CODEC_ID_SSA))
        return NULL;
    *size = p->extradata_size;
    return p->extradata;
}

static int open_bitmap(Decoder *d) {
    AVStream *stream = d->format->streams[d->subtitle];
    enum AVCodecID id = stream->codecpar->codec_id;
    if (id != AV_CODEC_ID_HDMV_PGS_SUBTITLE && id != AV_CODEC_ID_DVD_SUBTITLE &&
        id != AV_CODEC_ID_DVB_SUBTITLE)
        return 0;
    const AVCodec *codec = avcodec_find_decoder(id);
    if (!codec)
        return -1;
    d->bitmap = avcodec_alloc_context3(codec);
    if (!d->bitmap || avcodec_parameters_to_context(d->bitmap, stream->codecpar) < 0)
        return -1;
    d->bitmap->pkt_timebase = stream->time_base;
    d->bitmap->max_pixels = 4096 * 2304;
    return avcodec_open2(d->bitmap, codec, NULL);
}

typedef struct {
    const uint8_t *indices;
    const uint32_t *palette;
    int x, y, width, height, stride, colors, canvas_width, canvas_height;
} Bitmap;

int xvp_bitmap(Decoder *d, unsigned index, Bitmap *out) {
    if (index >= d->sub.num_rects)
        return 0;
    AVSubtitleRect *r = d->sub.rects[index];
    if (!r || r->type != SUBTITLE_BITMAP || !r->data[0] || !r->data[1])
        return 0;
    *out = (Bitmap){r->data[0],
                    (const uint32_t *)r->data[1],
                    r->x,
                    r->y,
                    r->w,
                    r->h,
                    r->linesize[0],
                    r->nb_colors,
                    d->bitmap->width,
                    d->bitmap->height};
    return 1;
}

static int bitmap_packet(Decoder *d, Sample *s) {
    avsubtitle_free(&d->sub);
    int got = 0;
    if (avcodec_decode_subtitle2(d->bitmap, &d->sub, &got, d->packet) < 0 || !got)
        return 0;
    AVStream *st = d->format->streams[d->subtitle];
    if (d->packet->pts == AV_NOPTS_VALUE && d->sub.pts == AV_NOPTS_VALUE)
        return 0;
    double start = d->packet->pts != AV_NOPTS_VALUE ? d->packet->pts * av_q2d(st->time_base)
                                                    : d->sub.pts / (double)AV_TIME_BASE;
    s->pts = start - d->origin + d->sub.start_display_time / 1000.;
    s->duration = (d->sub.end_display_time - (double)d->sub.start_display_time) / 1000.;
    if (!(s->duration > 0 && s->duration <= 600))
        s->duration = d->packet->duration * av_q2d(st->time_base);
    if (!(s->duration > 0 && s->duration <= 600))
        s->duration = 60;
    return 1;
}

static int subtitle_packet(Decoder *d, Sample *s) {
    AVPacket *packet = d->packet;
    AVStream *stream = d->format->streams[packet->stream_index];
    if (packet->size <= 0 || packet->size > 16384 || packet->pts == AV_NOPTS_VALUE)
        return 0;
    const uint8_t *data = packet->data;
    int length = packet->size;
    switch (stream->codecpar->codec_id) {
    case AV_CODEC_ID_MOV_TEXT:
        if (length < 2)
            return 0;
        length = (data[0] << 8) | data[1];
        if (length > packet->size - 2 || !length)
            return 0;
        data += 2;
        break;
    case AV_CODEC_ID_ASS:
    case AV_CODEC_ID_SSA:
        s->ass = 1;
        break;
    case AV_CODEC_ID_WEBVTT:
    case AV_CODEC_ID_TEXT:
    case AV_CODEC_ID_SUBRIP:
        break;
    default:
        return 0;
    }
    s->pts = packet->pts * av_q2d(stream->time_base) - d->origin;
    s->duration = packet->duration * av_q2d(stream->time_base);
    if (s->duration <= 0)
        s->duration = 3;
    s->size = length;
    s->text = data;
    return 1;
}

void xvp_decoder_free(Decoder *d) {
    if (!d)
        return;
    avsubtitle_free(&d->sub);
    avcodec_free_context(&d->bitmap);
    avcodec_free_context(&d->video.context);
    avcodec_free_context(&d->audio.context);
    avformat_close_input(&d->format);
    if (d->io)
        av_freep(&d->io->buffer);
    avio_context_free(&d->io);
    av_packet_free(&d->packet);
    for (unsigned i = 0; i < CAPTION_PACKETS; i++)
        av_packet_free(&d->queue.packets[i]);
    av_frame_free(&d->frame);
    av_frame_free(&d->held);
    sws_freeContext(d->scale);
    swr_free(&d->resample);
    av_channel_layout_uninit(&d->channels);
    CVPixelBufferPoolRelease(d->pool);
    free(d);
}

// Let FFmpeg retry its software formats when VT rejects the stream profile.
static enum AVPixelFormat choose_format(AVCodecContext *ctx, const enum AVPixelFormat *formats) {
    for (const enum AVPixelFormat *f = formats; *f != AV_PIX_FMT_NONE; ++f) {
        if (*f == AV_PIX_FMT_VIDEOTOOLBOX && ctx->hw_device_ctx)
            return *f;
    }
    return avcodec_default_get_format(ctx, formats);
}

// A packet tick multiplied by the stream time base can fall just short of
// the exact sample index. CMTimeMakeWithSeconds can truncate it by one.
static CMTime sample_time(double seconds, int scale) {
    double ticks = round(seconds * scale);
    return ticks > -0x1p63 && ticks < 0x1p63 ? CMTimeMake((int64_t)ticks, scale) : kCMTimeInvalid;
}

static int wrap_picture(CVPixelBufferRef pixels, Sample *s) {
    CMVideoFormatDescriptionRef desc = NULL;
    if (!pixels || CMVideoFormatDescriptionCreateForImageBuffer(NULL, pixels, &desc))
        return -1;
    // Account for actual row strides and planes in reverse playback.
    size_t bytes = CVPixelBufferGetDataSize(pixels);
    s->size = bytes <= INT32_MAX ? (int)bytes : 0;
    CMSampleTimingInfo time = {sample_time(s->duration, 1000000), sample_time(s->pts, 1000000),
                               kCMTimeInvalid};
    int result = CMSampleBufferCreateReadyWithImageBuffer(NULL, pixels, desc, &time, &s->buffer);
    CFRelease(desc);
    return result;
}

static void attach_sei(CVPixelBufferRef pixels, CFStringRef key, const uint8_t *bytes, CFIndex n) {
    CFDataRef value = CFDataCreate(NULL, bytes, n);
    if (value) {
        CVBufferSetAttachment(pixels, key, value, kCVAttachmentMode_ShouldPropagate);
        CFRelease(value);
    }
}

// A dynamic curve belongs to one sample only, not its format or reusable
// pixel buffer. FFmpeg serializes from the application version onwards.
static void dynamic_hdr_tags(CMSampleBufferRef sample, const AVFrame *frame) {
    const AVFrameSideData *side = av_frame_get_side_data(frame, AV_FRAME_DATA_DYNAMIC_HDR_PLUS);
    if (!side || !side->data || side->size < sizeof(AVDynamicHDRPlus))
        return;
    uint8_t bytes[6 + AV_HDR_PLUS_MAX_PAYLOAD_SIZE] = {0xb5, 0, 0x3c, 0, 1, 4};
    uint8_t *payload = bytes + 6;
    size_t count = AV_HDR_PLUS_MAX_PAYLOAD_SIZE;
    if (av_dynamic_hdr_plus_to_t35((const AVDynamicHDRPlus *)side->data, &payload, &count) < 0 ||
        count == 0 || count > AV_HDR_PLUS_MAX_PAYLOAD_SIZE)
        return;
    CFArrayRef attachments = CMSampleBufferGetSampleAttachmentsArray(sample, true);
    if (!attachments || CFArrayGetCount(attachments) != 1)
        return;
    CFMutableDictionaryRef first = (CFMutableDictionaryRef)CFArrayGetValueAtIndex(attachments, 0);
    CFDataRef data = CFDataCreate(NULL, bytes, 6 + count);
    if (data) {
        CFDictionarySetValue(first, kCMSampleAttachmentKey_HDR10PlusPerFrameData, data);
        CFRelease(data);
    }
}

CVPixelBufferRef xvp_sample_picture(const Sample *s) {
    return s->buffer ? CMSampleBufferGetImageBuffer(s->buffer) : NULL;
}

// Give a sample an upright copy of its picture. The rest of it stays.
int xvp_replace_picture(Sample *s, CVPixelBufferRef pixels) {
    CMSampleBufferRef original = s->buffer;
    s->buffer = NULL;
    if (wrap_picture(pixels, s)) {
        s->buffer = original;
        return -1;
    }
    CFArrayRef from = CMSampleBufferGetSampleAttachmentsArray(original, false);
    CFArrayRef to = from ? CMSampleBufferGetSampleAttachmentsArray(s->buffer, true) : NULL;
    if (to && CFArrayGetCount(from) == 1 && CFArrayGetCount(to) == 1) {
        const CFStringRef name = kCMSampleAttachmentKey_HDR10PlusPerFrameData;
        const void *curve = CFDictionaryGetValue(CFArrayGetValueAtIndex(from, 0), name);
        if (curve)
            CFDictionarySetValue((CFMutableDictionaryRef)CFArrayGetValueAtIndex(to, 0), name,
                                 curve);
    }
    CFRelease(original);
    return 0;
}

// CVImageBuffer.h and CMFormatDescription.h require the HEVC SEI payload,
// big endian, with the three primaries ordered G, B, R (FFmpeg stores RGB).
static void static_hdr_tags(CVPixelBufferRef pixels, const AVFrame *frame) {
    const AVFrameSideData *side = av_frame_get_side_data(frame, AV_FRAME_DATA_CONTENT_LIGHT_LEVEL);
    if (side && side->data && side->size >= sizeof(AVContentLightMetadata)) {
        const AVContentLightMetadata *light = (const AVContentLightMetadata *)side->data;
        if (light->MaxCLL <= UINT16_MAX && light->MaxFALL <= UINT16_MAX) {
            uint8_t bytes[4];
            AV_WB16(bytes, light->MaxCLL);
            AV_WB16(bytes + 2, light->MaxFALL);
            attach_sei(pixels, kCVImageBufferContentLightLevelInfoKey, bytes, sizeof(bytes));
        }
    }
    side = av_frame_get_side_data(frame, AV_FRAME_DATA_MASTERING_DISPLAY_METADATA);
    if (!side || !side->data || side->size < sizeof(AVMasteringDisplayMetadata))
        return;
    const AVMasteringDisplayMetadata *m = (const AVMasteringDisplayMetadata *)side->data;
    if (!m->has_primaries || !m->has_luminance)
        return;
    uint8_t bytes[24];
    for (int i = 0; i < 4; i++) {
        const AVRational *pair = i == 3 ? m->white_point : m->display_primaries[(i + 1) % 3];
        for (int j = 0; j < 2; j++) {
            if (pair[j].den <= 0 || pair[j].num < 0 || pair[j].num > pair[j].den)
                return;
            int64_t coordinate = av_rescale(pair[j].num, 50000, pair[j].den);
            AV_WB16(bytes + 4 * i + 2 * j, coordinate);
        }
    }
    AVRational peak = m->max_luminance, black = m->min_luminance;
    if (peak.den <= 0 || black.den <= 0 || peak.num <= 0 || black.num < 0)
        return;
    int64_t high = av_rescale(peak.num, 10000, peak.den);
    int64_t low = av_rescale(black.num, 10000, black.den);
    if (high > UINT32_MAX || low >= high)
        return;
    AV_WB32(bytes + 16, high);
    AV_WB32(bytes + 20, low);
    attach_sei(pixels, kCVImageBufferMasteringDisplayColorVolumeKey, bytes, sizeof(bytes));
}

static void color_tags(CVPixelBufferRef pixels, const AVFrame *frame) {
    // A pool can reuse a surface across color-space changes.
    CVBufferRemoveAllAttachments(pixels);
    CFStringRef primaries = NULL, matrix = NULL, transfer = NULL;
    switch (frame->color_primaries) {
    case AVCOL_PRI_BT709:
        primaries = kCVImageBufferColorPrimaries_ITU_R_709_2;
        break;
    case AVCOL_PRI_BT2020:
        primaries = kCVImageBufferColorPrimaries_ITU_R_2020;
        break;
    case AVCOL_PRI_SMPTE432:
        primaries = kCVImageBufferColorPrimaries_P3_D65;
        break;
    default:
        break;
    }
    switch (frame->colorspace) {
    case AVCOL_SPC_BT709:
        matrix = kCVImageBufferYCbCrMatrix_ITU_R_709_2;
        break;
    case AVCOL_SPC_BT470BG:
    case AVCOL_SPC_SMPTE170M:
        matrix = kCVImageBufferYCbCrMatrix_ITU_R_601_4;
        break;
    case AVCOL_SPC_BT2020_NCL:
        matrix = kCVImageBufferYCbCrMatrix_ITU_R_2020;
        break;
    default:
        break;
    }
    switch (frame->color_trc) {
    case AVCOL_TRC_BT709:
        transfer = kCVImageBufferTransferFunction_ITU_R_709_2;
        break;
    case AVCOL_TRC_ARIB_STD_B67:
        transfer = kCVImageBufferTransferFunction_ITU_R_2100_HLG;
        break;
    case AVCOL_TRC_SMPTE2084:
        transfer = kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ;
        break;
    case AVCOL_TRC_IEC61966_2_1:
        transfer = kCVImageBufferTransferFunction_sRGB;
        break;
    default:
        break;
    }
    if (primaries)
        CVBufferSetAttachment(pixels, kCVImageBufferColorPrimariesKey, primaries,
                              kCVAttachmentMode_ShouldPropagate);
    if (matrix)
        CVBufferSetAttachment(pixels, kCVImageBufferYCbCrMatrixKey, matrix,
                              kCVAttachmentMode_ShouldPropagate);
    if (transfer)
        CVBufferSetAttachment(pixels, kCVImageBufferTransferFunctionKey, transfer,
                              kCVAttachmentMode_ShouldPropagate);
}

static int track_setup(Decoder *d, Track *track, enum AVMediaType type, const AVCodec *codec) {
    AVStream *st = d->format->streams[track->index];
    AVCodecContext *ctx = track->context = avcodec_alloc_context3(codec);
    if (!ctx || avcodec_parameters_to_context(ctx, st->codecpar) < 0)
        return -1;
    ctx->pkt_timebase = st->time_base;
    ctx->thread_count = type == AVMEDIA_TYPE_VIDEO ? 3 : 1;
    if (type == AVMEDIA_TYPE_VIDEO) {
        // Three frame workers can withhold two pictures. At 5 fps or
        // slower that alone fills the renderer's 400 ms audio lookahead
        // on a paused seek. Prefer parallel slices without frame delay.
        AVRational fps = st->avg_frame_rate;
        if (fps.num <= 0 || fps.den <= 0)
            fps = st->r_frame_rate;
        if (fps.num > 0 && fps.den > 0 && fps.num <= 5LL * fps.den)
            ctx->thread_type = FF_THREAD_SLICE;
    }
    // VideoToolbox decodes the 4:2:0 pictures that the compositor can draw on.
    // Other chroma layouts and pictures with an odd side take the software
    // path, which converts them, so subtitles are never silently left out.
    const int drawable =
        !((ctx->width | ctx->height) & 1) &&
        (ctx->pix_fmt == AV_PIX_FMT_YUV420P || ctx->pix_fmt == AV_PIX_FMT_YUVJ420P ||
         ctx->pix_fmt == AV_PIX_FMT_YUV420P10LE);
    // FFmpeg can create a device even when no hardware decoder exists.
    // Keep software frame threading in that case. The session can still
    // reject a specific stream later, so choose_format retains its fallback.
    if (d->hardware && type == AVMEDIA_TYPE_VIDEO && drawable &&
        (ctx->codec_id == AV_CODEC_ID_H264 || ctx->codec_id == AV_CODEC_ID_HEVC) &&
        VTIsHardwareDecodeSupported(ctx->codec_id == AV_CODEC_ID_H264 ? kCMVideoCodecType_H264
                                                                      : kCMVideoCodecType_HEVC) &&
        av_hwdevice_ctx_create(&ctx->hw_device_ctx, AV_HWDEVICE_TYPE_VIDEOTOOLBOX, NULL, NULL, 0) ==
            0) {
        ctx->get_format = choose_format;
        ctx->thread_count = 1;
    }
    ctx->max_pixels = MAX_PIXELS;
    ctx->max_samples = 1 << 22;
    if (ctx->ch_layout.nb_channels > 32)
        return -1;
    return avcodec_open2(ctx, codec, NULL);
}

// A broadcast that breaks off or changes can leave VideoToolbox with parameters it refuses.
// The hardware is fine then, and a new decoder goes on at the next keyframe. One that fails
// before its first picture is not worth another try.
static int renew(Decoder *d) {
    if (!d->live || d->renewed)
        return 0;
    const AVCodec *codec = d->video.context->codec;
    d->renewed = 1;
    avcodec_free_context(&d->video.context);
    return track_setup(d, &d->video, AVMEDIA_TYPE_VIDEO, codec) >= 0;
}

// Recordings and broadcasts carry damaged packets. Report each one to the
// caller. Allocation and transport failures are never damage.
static int damage(Decoder *d, const Track *track, int error) {
    // FFmpeg can restart a malfunctioning VT session itself. If reopening
    // fails, AVERROR_EXTERNAL is not damage to another packet. Ask the host
    // to retry once on CPU, even if earlier hardware frames succeeded.
    if (error == AVERROR_EXTERNAL && track && track->context &&
        track->context->pix_fmt == AV_PIX_FMT_VIDEOTOOLBOX)
        return renew(d) ? DAMAGE : HARDWARE_LOST;
    if (error == AVERROR(ENOMEM) || error == AVERROR(EIO) || error == AVERROR_EXIT)
        return -1;
    return DAMAGE;
}

// An automatically chosen track without a usable decoder is left out so the
// other one still plays. A track the host asked for by index must open.
static int track_open(Decoder *d, Track *track, enum AVMediaType type, int requested) {
    const AVCodec *codec = NULL;
    if (requested >= 0 && ((unsigned)requested >= d->format->nb_streams ||
                           d->format->streams[requested]->codecpar->codec_type != type))
        return -1;
    track->index = av_find_best_stream(d->format, type, requested, -1, &codec, 0);
    // Cover art is a still picture, not the video track of an audio file.
    const int cover = track->index >= 0 &&
                      (d->format->streams[track->index]->disposition & AV_DISPOSITION_ATTACHED_PIC);
    if (track->index >= 0 && !cover && codec && track_setup(d, track, type, codec) >= 0)
        return 0;
    avcodec_free_context(&track->context);
    track->index = -1;
    return requested < 0 ? 0 : -1;
}

int xvp_decoder_needs_separate_sound(const Decoder *d, int shifted) {
    // Chunks, packs and pages can put a long run of one track before the other.
    // Avoid a second demuxer for well interleaved formats at normal sync.
    const char *name = d->format->iformat->name;
    return d->video.context && d->audio.context &&
           (shifted || av_match_name("mov", name) || !strcmp(name, "mpeg") || !strcmp(name, "ogg"));
}

// Called at open or just before a seek, once a separate sound decoder is ready.
void xvp_decoder_keep_picture(Decoder *d) {
    d->audio.index = -1;
    avcodec_free_context(&d->audio.context);
}

int xvp_decoder_seek(Decoder *d, double start, double preroll, double picture_start,
                     double picture_end, VerifyRpza verify) {
    int index = -1;
    if (d->video.context) {
        const char *name = d->format->iformat->name;
        // MPEG-TS and PS can index every timestamped PES as a keyframe.
        // GXF field indexes can likewise land in the middle of a GOP.
        if (!strcmp(name, "mpegts") || !strcmp(name, "mpeg") || !strcmp(name, "gxf"))
            start = preroll;
        else
            index = d->video.index;
        // QuickTime can flag every RPZA picture as independent even though
        // skipped 4x4 blocks still refer to pixels in the previous picture.
        if (d->video.context->codec_id == AV_CODEC_ID_RPZA) {
            start = fmax(0., preroll);
            d->rpza = (RpzaPreroll){verify, AV_NOPTS_VALUE, 1024, 32 * 1024 * 1024};
        }
    }
    double timestamp = (start + d->origin) * AV_TIME_BASE;
    if (!isfinite(timestamp) || timestamp <= -0x1p63 || timestamp >= 0x1p63)
        return -1;
    int64_t tick = (int64_t)floor(timestamp);
    if (index >= 0) {
        // The default stream conversion rounds to nearest, which can select a
        // future sync sample. Rust accounts for measured composition offsets.
        AVStream *stream = d->format->streams[index];
        const AVRational base = stream->time_base;
        if (base.num <= 0 || base.den <= 0)
            return -1;
        tick = av_rescale_q_rnd(tick, AV_TIME_BASE_Q, base, AV_ROUND_DOWN);
        if (tick == INT64_MIN)
            return -1;
    }
    if (av_seek_frame(d->format, index, tick, AVSEEK_FLAG_BACKWARD) < 0)
        return -1;
    av_packet_unref(d->packet);
    PacketQueue *q = &d->queue;
    const unsigned limit = q->lead ? VIDEO_PACKETS : CAPTION_PACKETS;
    for (unsigned i = 0; i < q->count; i++)
        av_packet_unref(q->packets[(q->first + i) % limit]);
    q->first = q->count = 0;
    q->bytes = 0;
    q->terminal = 0;
    av_frame_unref(d->frame);
    av_frame_unref(d->held);
    d->deferred_picture = 0;
    // A paused A/V output can fill its audio queue before the next
    // picture arrives. Never hold its first video sample for lookahead.
    d->seeking_picture = index >= 0 && !d->audio.context && !d->rpza.verify &&
                         (av_match_name("mov", d->format->iformat->name) ||
                          av_match_name("matroska", d->format->iformat->name));
    if (d->video.context)
        avcodec_flush_buffers(d->video.context);
    if (d->audio.context)
        avcodec_flush_buffers(d->audio.context);
    swr_free(&d->resample);
    if (d->bitmap)
        avcodec_flush_buffers(d->bitmap);
    avsubtitle_free(&d->sub);
    d->video.next = d->audio.next = fmax(0., start);
    d->previous_video_pts = NAN;
    d->picture_start = picture_start;
    d->picture_end = picture_end;
    d->active = NULL;
    d->drain = 0;
    return 0;
}

// The scan opens its own decoders. Give each the picture limit used for
// playback so a small file cannot declare an enormous frame and exhaust memory.
static int scan(AVFormatContext *format) {
    const unsigned count = format->nb_streams;
    // The WAV demuxer can group ATRAC3+ or GSM-MS blocks but advance PTS
    // by only one block. Request one block before probing queues packets.
    // Keep the demuxer's timestamps intact for seeks and other formats.
    if (count && !strcmp(format->iformat->name, "wav")) {
        const AVCodecParameters *audio = format->streams[0]->codecpar;
        if ((audio->codec_id == AV_CODEC_ID_ATRAC3P || audio->codec_id == AV_CODEC_ID_GSM_MS) &&
            audio->block_align > 0) {
            int rc = av_opt_set_int(format->priv_data, "max_size", audio->block_align, 0);
            if (rc < 0)
                return rc;
        }
    }
    AVDictionary **options = count ? av_calloc(count, sizeof(*options)) : NULL;
    if (count && !options)
        return AVERROR(ENOMEM);
    for (unsigned i = 0; i < count; i++)
        av_dict_set_int(&options[i], "max_pixels", MAX_PIXELS, 0);
    int rc = avformat_find_stream_info(format, options);
    for (unsigned i = 0; i < count; i++)
        av_dict_free(&options[i]);
    av_free(options);
    return rc;
}

// Mirrors Role in codec.rs. Silent-lead analysis requires unique audio.
enum TrackMode { NORMAL = 0, UNIQUE_AUDIO = 1, PICTURE = 2, SOUND = 3 };

Decoder *xvp_decoder_open(void *source, int (*read)(void *, uint8_t *, int),
                          int64_t (*seek)(void *, int64_t, int), double start, double audio_origin,
                          double audio_end, double *duration, int video, int audio, int subtitle,
                          int second_subtitle, int hardware, int surround, double audio_lead,
                          int track_mode, ProcessAudio process, MapRow map, FilterFields filter,
                          CaptionData caption, SpliceClock splice, double *fps) {
    // The default logger prints paths and untrusted stream contents to the
    // host application's standard error.
    av_log_set_level(AV_LOG_QUIET);
    Decoder *d = calloc(1, sizeof(*d));
    if (!d)
        return NULL;
    d->previous_video_pts = NAN;
    const int size = 32768;
    uint8_t *bytes = av_malloc(size);
    if (!bytes)
        goto fail;
    d->io = avio_alloc_context(bytes, size, 0, source, read, NULL, seek);
    if (!d->io) {
        av_free(bytes);
        goto fail;
    }
    d->video.index = d->audio.index = -1;
    d->subtitle = subtitle;
    d->second_subtitle = second_subtitle;
    d->hardware = hardware;
    d->live = !seek;
    d->surround = surround;
    d->process = process;
    d->map = map;
    d->filter = filter;
    d->caption = caption;
    d->splice = splice;
    d->packet = av_packet_alloc();
    d->frame = av_frame_alloc();
    d->held = av_frame_alloc();
    d->format = avformat_alloc_context();
    if (!d->packet || !d->frame || !d->held || !d->format)
        goto fail;
    d->format->pb = d->io;
    d->format->flags |= AVFMT_FLAG_CUSTOM_IO;
    d->format->max_streams = 64;
    d->format->probesize = seek ? 4 * 1024 * 1024 : 512 * 1024;
    d->format->max_analyze_duration = seek ? 3 * AV_TIME_BASE : AV_TIME_BASE;
    if (avformat_open_input(&d->format, NULL, NULL, NULL) < 0 || scan(d->format) < 0 ||
        ((track_mode == NORMAL || track_mode == PICTURE) &&
         track_open(d, &d->video, AVMEDIA_TYPE_VIDEO, video) < 0) ||
        (track_mode != PICTURE && track_open(d, &d->audio, AVMEDIA_TYPE_AUDIO, audio) < 0) ||
        (!d->video.context && !d->audio.context))
        goto fail;
    if (filter) {
        if (!d->video.context || hardware || map)
            goto fail;
        *fps = av_q2d(d->format->streams[d->video.index]->avg_frame_rate);
    }
    if (track_mode == UNIQUE_AUDIO) {
        // Reject other audio choices rather than scanning the wrong track.
        for (unsigned i = 0; i < d->format->nb_streams; i++)
            if (d->format->streams[i]->codecpar->codec_type == AVMEDIA_TYPE_AUDIO &&
                (int)i != d->audio.index)
                goto fail;
    }
    if (subtitle >= 0 &&
        ((unsigned)subtitle >= d->format->nb_streams ||
         d->format->streams[subtitle]->codecpar->codec_type != AVMEDIA_TYPE_SUBTITLE))
        goto fail;
    if (second_subtitle >= 0 &&
        ((unsigned)second_subtitle >= d->format->nb_streams ||
         d->format->streams[second_subtitle]->codecpar->codec_type != AVMEDIA_TYPE_SUBTITLE))
        goto fail;
    if (subtitle >= 0 && open_bitmap(d) < 0)
        goto fail;
    if (d->format->start_time != AV_NOPTS_VALUE)
        d->origin = d->format->start_time / (double)AV_TIME_BASE;
    d->origin -= start;
    // A fragment opened mid-period can lose AAC priming samples a second
    // time. Keep its absolute packet clock when it agrees with the MPD to
    // within one AAC frame. Other containers can reset each fragment to zero.
    if (isfinite(audio_origin) && d->audio.context &&
        d->audio.context->codec_id == AV_CODEC_ID_AAC && d->audio.context->sample_rate > 0 &&
        !strncmp(d->format->iformat->name, "mov,", 4) &&
        fabs(d->origin - audio_origin) <= 1024. / d->audio.context->sample_rate + 0.000001)
        d->origin = audio_origin;
    d->audio_end = audio_end;
    if (!seek && d->video.context && d->audio.context)
        d->queue.lead = audio_lead;
    if (d->format->duration > 0)
        *duration = d->format->duration / (double)AV_TIME_BASE;
    return d;
fail:
    xvp_decoder_free(d);
    return NULL;
}

static int make_pool(Decoder *d, int w, int h, OSType format) {
    CVPixelBufferPoolRelease(d->pool);
    d->pool = NULL;
    CFMutableDictionaryRef attrs = CFDictionaryCreateMutable(
        NULL, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFDictionaryRef surface = CFDictionaryCreate(
        NULL, NULL, NULL, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFDictionarySetValue(attrs, kCVPixelBufferIOSurfacePropertiesKey, surface);
    CFRelease(surface);
    const CFStringRef keys[] = {kCVPixelBufferWidthKey, kCVPixelBufferHeightKey,
                                kCVPixelBufferPixelFormatTypeKey};
    const int values[] = {w, h, (int)format};
    for (int i = 0; i < 3; i++) {
        CFNumberRef n = CFNumberCreate(NULL, kCFNumberIntType, &values[i]);
        CFDictionarySetValue(attrs, keys[i], n);
        CFRelease(n);
    }
    CVReturn status = CVPixelBufferPoolCreate(NULL, NULL, attrs, &d->pool);
    CFRelease(attrs);
    d->pixel_format = format;
    d->width = w;
    d->height = h;
    return status;
}

static size_t picture_row_bytes(CVPixelBufferRef source) {
    if (!source || CVPixelBufferGetPlaneCount(source) != 2)
        return 0;
    const OSType format = CVPixelBufferGetPixelFormatType(source);
    const int deep = format == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
                     format == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange;
    if (!deep && format != kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange &&
        format != kCVPixelFormatType_420YpCbCr8BiPlanarFullRange)
        return 0;
    const size_t w = CVPixelBufferGetWidth(source), h = CVPixelBufferGetHeight(source);
    if (w < 2 || h < 2 || w > 8192 || h > 8192 || ((w | h) & 1) || w * h > MAX_PIXELS)
        return 0;
    // A luma row holds one sample for each column. A chroma row holds
    // a pair for every second column, which is the same count.
    return w * (deep ? 2 : 1);
}

// Both callers own a fresh buffer from a pool of the same size and format.
int xvp_copy_pixels(CVPixelBufferRef source, CVPixelBufferRef pixels) {
    const size_t bytes = picture_row_bytes(source);
    if (!bytes || !pixels || source == pixels || CVPixelBufferGetPlaneCount(pixels) != 2 ||
        CVPixelBufferGetPixelFormatType(pixels) != CVPixelBufferGetPixelFormatType(source) ||
        CVPixelBufferGetWidth(pixels) != CVPixelBufferGetWidth(source) ||
        CVPixelBufferGetHeight(pixels) != CVPixelBufferGetHeight(source))
        return -1;
    const size_t h = CVPixelBufferGetHeight(source);
    int result = -1;
    if (!CVPixelBufferLockBaseAddress(source, kCVPixelBufferLock_ReadOnly)) {
        if (!CVPixelBufferLockBaseAddress(pixels, 0)) {
            int copied = 1;
            for (size_t plane = 0; plane < 2; plane++) {
                const uint8_t *from = CVPixelBufferGetBaseAddressOfPlane(source, plane);
                uint8_t *to = CVPixelBufferGetBaseAddressOfPlane(pixels, plane);
                const size_t from_pitch = CVPixelBufferGetBytesPerRowOfPlane(source, plane);
                const size_t to_pitch = CVPixelBufferGetBytesPerRowOfPlane(pixels, plane);
                const size_t rows = plane ? h / 2 : h;
                if (!from || !to || from_pitch < bytes || to_pitch < bytes ||
                    from_pitch > SIZE_MAX / rows || to_pitch > SIZE_MAX / rows ||
                    CVPixelBufferGetHeightOfPlane(source, plane) < rows ||
                    CVPixelBufferGetHeightOfPlane(pixels, plane) < rows) {
                    copied = 0;
                    break;
                }
                for (size_t row = 0; row < rows; row++)
                    memcpy(to + row * to_pitch, from + row * from_pitch, bytes);
            }
            CVPixelBufferUnlockBaseAddress(pixels, 0);
            if (copied) {
                // A pool can reuse a surface across color-space changes.
                CVBufferRemoveAllAttachments(pixels);
                CVBufferPropagateAttachments(source, pixels);
                result = 0;
            }
        }
        CVPixelBufferUnlockBaseAddress(source, kCVPixelBufferLock_ReadOnly);
    }
    return result;
}

// Replace a VideoToolbox picture with a private copy that can be drawn on.
// The decoder may keep the original surface as a reference for later
// pictures, so its pixels must never change. Only pictures that receive
// subtitles or an adjustment are copied. The rest reach the display untouched.
int xvp_private_picture(Decoder *d, Sample *s) {
    CVPixelBufferRef source = s->buffer ? CMSampleBufferGetImageBuffer(s->buffer) : NULL;
    if (!picture_row_bytes(source))
        return -1;
    const OSType format = CVPixelBufferGetPixelFormatType(source);
    const size_t w = CVPixelBufferGetWidth(source), h = CVPixelBufferGetHeight(source);
    if ((!d->pool || (int)w != d->width || (int)h != d->height || format != d->pixel_format) &&
        make_pool(d, (int)w, (int)h, format))
        return -1;
    CVPixelBufferRef pixels = NULL;
    if (CVPixelBufferPoolCreatePixelBuffer(NULL, d->pool, &pixels))
        return -1;
    int result = xvp_copy_pixels(source, pixels);
    if (result == 0) {
        CMSampleBufferRef original = s->buffer;
        s->buffer = NULL;
        result = wrap_picture(pixels, s);
        if (result == 0)
            CFRelease(original);
        else
            s->buffer = original;
    }
    CVPixelBufferRelease(pixels);
    return result;
}

// The SDR route accepts only tagged, limited-range I420P10LE. Read the
// decoder frame directly into the final pool without a P010 intermediate.
static int sdr_picture(Decoder *d, Sample *s, const AVFrame *f) {
    const int w = f->width, h = f->height;
    if (((w | h) & 1) || f->format != AV_PIX_FMT_YUV420P10LE ||
        f->color_range != AVCOL_RANGE_MPEG || f->color_primaries != AVCOL_PRI_BT2020 ||
        f->colorspace != AVCOL_SPC_BT2020_NCL ||
        (f->color_trc != AVCOL_TRC_SMPTE2084 && f->color_trc != AVCOL_TRC_ARIB_STD_B67))
        return -1;
    for (int i = 0; i < 3; i++) {
        const size_t width = i ? w : w * 2, rows = i ? h / 2 : h;
        AVBufferRef *buffer = av_frame_get_plane_buffer(f, i);
        if (!buffer || !f->data[i] || f->linesize[i] < (int)width)
            return -1;
        const uintptr_t start = (uintptr_t)f->data[i] - (uintptr_t)buffer->data;
        if (start > buffer->size ||
            (rows - 1) * (size_t)f->linesize[i] + width > buffer->size - start)
            return -1;
    }
    const OSType format = kCVPixelFormatType_32BGRA;
    if ((!d->pool || w != d->width || h != d->height || format != d->pixel_format) &&
        make_pool(d, w, h, format))
        return -1;
    CVPixelBufferRef pixels = NULL;
    if (CVPixelBufferPoolCreatePixelBuffer(NULL, d->pool, &pixels))
        return -1;
    int result = -1;
    if (!CVPixelBufferLockBaseAddress(pixels, 0)) {
        uint8_t *base = CVPixelBufferGetBaseAddress(pixels);
        size_t pitch = CVPixelBufferGetBytesPerRow(pixels);
        int valid =
            base && pitch >= 4u * w && CVPixelBufferGetDataSize(pixels) / pitch >= (size_t)h;
        for (size_t row = 0; valid && row < (size_t)h; row++) {
            uint8_t *dst = base + row * pitch;
            memset(dst, 0, pitch);
            valid =
                d->map(d->io->opaque, f->color_trc == AVCOL_TRC_ARIB_STD_B67, w,
                       f->data[0] + row * f->linesize[0], f->data[1] + (row / 2) * f->linesize[1],
                       f->data[2] + (row / 2) * f->linesize[2], dst) == 0;
        }
        CVPixelBufferUnlockBaseAddress(pixels, 0);
        if (valid) {
            AVFrame tags = {.color_primaries = AVCOL_PRI_BT709,
                            .color_trc = AVCOL_TRC_IEC61966_2_1,
                            .colorspace = AVCOL_SPC_RGB};
            color_tags(pixels, &tags);
            s->matrix = AVCOL_SPC_RGB;
            result = wrap_picture(pixels, s);
        }
    }
    CVPixelBufferRelease(pixels);
    return result;
}

static int picture(Decoder *d, Sample *s, AVFrame *frame) {
    int w = frame->width, h = frame->height;
    if (w < 1 || h < 1 || w > 8192 || h > 8192 || (int64_t)w * h > 4096 * 2304)
        return -1;
    if (d->map)
        return sdr_picture(d, s, frame);
    if (frame->format == AV_PIX_FMT_VIDEOTOOLBOX) {
        s->video = 2;
        return wrap_picture((CVPixelBufferRef)frame->data[3], s);
    }
    const AVPixFmtDescriptor *desc = av_pix_fmt_desc_get(frame->format);
    if (!desc)
        return -1;
    int deep = desc->comp[0].depth > 8;
    // Subsampling RGB blends adjacent colors, including across stereo
    // boundaries. Keep opaque eight-bit RGB packed if it fits within the
    // existing maximum NV12 payload. Odd dimensions already require BGRA.
    int opaque_rgb =
        (desc->flags & (AV_PIX_FMT_FLAG_RGB | AV_PIX_FMT_FLAG_ALPHA)) == AV_PIX_FMT_FLAG_RGB;
    int packed = ((w | h) & 1) || (opaque_rgb && !deep && w * h <= MAX_PIXELS * 3 / 8);
    int full = frame->color_range == AVCOL_RANGE_JPEG;
    OSType format = packed ? kCVPixelFormatType_32BGRA
                    : deep ? (full ? kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
                                   : kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange)
                           : (full ? kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
                                   : kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
    if ((!d->pool || w != d->width || h != d->height || format != d->pixel_format) &&
        make_pool(d, w, h, format))
        return -1;
    d->scale = sws_getCachedContext(d->scale, w, h, frame->format, w, h,
                                    packed ? AV_PIX_FMT_BGRA
                                    : deep ? AV_PIX_FMT_P010LE
                                           : AV_PIX_FMT_NV12,
                                    SWS_BILINEAR, NULL, NULL, NULL);
    if (!d->scale)
        return -1;
    int space = frame->colorspace == AVCOL_SPC_BT709        ? SWS_CS_ITU709
                : frame->colorspace == AVCOL_SPC_BT2020_NCL ? SWS_CS_BT2020
                                                            : SWS_CS_DEFAULT;
    const int *coeff = sws_getCoefficients(space);
    sws_setColorspaceDetails(d->scale, coeff, full, coeff, full, 0, 1 << 16, 1 << 16);
    CVPixelBufferRef pixels = NULL;
    if (CVPixelBufferPoolCreatePixelBuffer(NULL, d->pool, &pixels))
        return -1;
    int result = -1;
    if (!CVPixelBufferLockBaseAddress(pixels, 0)) {
        uint8_t *planes[4] = {0};
        int stride[4] = {0};
        if (packed) {
            planes[0] = CVPixelBufferGetBaseAddress(pixels);
            stride[0] = (int)CVPixelBufferGetBytesPerRow(pixels);
        } else
            for (int i = 0; i < 2; i++) {
                planes[i] = CVPixelBufferGetBaseAddressOfPlane(pixels, i);
                stride[i] = (int)CVPixelBufferGetBytesPerRowOfPlane(pixels, i);
            }
        int rows = sws_scale(d->scale, (const uint8_t *const *)frame->data, frame->linesize, 0, h,
                             planes, stride);
        CVPixelBufferUnlockBaseAddress(pixels, 0);
        if (rows == h) {
            // When RGB input becomes YUV, describe the
            // actual swscale matrix instead of leaving Core Image to guess.
            // Treat untagged RGB as sRGB, retaining explicit gamut and TRC.
            if (desc->flags & AV_PIX_FMT_FLAG_RGB) {
                AVFrame tags = {.color_primaries = frame->color_primaries,
                                .color_trc = frame->color_trc,
                                .colorspace = packed                   ? AVCOL_SPC_RGB
                                              : space == SWS_CS_ITU709 ? AVCOL_SPC_BT709
                                              : space == SWS_CS_BT2020 ? AVCOL_SPC_BT2020_NCL
                                                                       : AVCOL_SPC_SMPTE170M};
                if (tags.color_primaries == AVCOL_PRI_UNSPECIFIED)
                    tags.color_primaries = AVCOL_PRI_BT709;
                if (tags.color_trc == AVCOL_TRC_UNSPECIFIED)
                    tags.color_trc = AVCOL_TRC_IEC61966_2_1;
                color_tags(pixels, &tags);
            } else {
                color_tags(pixels, frame);
            }
            int hdr = frame->color_trc == AVCOL_TRC_SMPTE2084 &&
                      frame->color_primaries == AVCOL_PRI_BT2020 &&
                      format == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange;
            if (hdr)
                static_hdr_tags(pixels, frame);
            result = wrap_picture(pixels, s);
            if (!result && hdr)
                dynamic_hdr_tags(s->buffer, frame);
        }
    }
    CVPixelBufferRelease(pixels);
    return result;
}

static int common_timescale(int scale, int ticks) {
    if (ticks <= 0)
        return scale;
    int64_t common = scale / av_gcd(scale, ticks) * ticks;
    return common <= INT32_MAX ? (int)common : scale;
}

static int sound(Decoder *d, Sample *s, int frames, double delay) {
    AVFrame *f = d->frame;
    if (f->sample_rate < 4000 || f->sample_rate > 384000 || f->nb_samples < 1 ||
        f->nb_samples > 262144 || f->ch_layout.nb_channels < 1 || f->ch_layout.nb_channels > 32)
        return -1;
    // Normalize surround to the Core Audio MPEG 5.1 A order (L R C LFE Ls Rs).
    // Mode 1 delivers surround. Mode 2 compacts the normalized channels
    // to stereo with the host's matrix. Never guess missing inputs.
    int six = d->surround && f->ch_layout.nb_channels >= 6;
    if (d->surround == 2 && !six)
        return MIX_FAILURE;
    int surround = six && d->surround == 1;
    unsigned stride = surround ? 12 : 4;
    unsigned input_stride = six ? 12 : 4;
    if (!d->resample || d->rate != f->sample_rate || d->sample_format != f->format ||
        av_channel_layout_compare(&d->channels, &f->ch_layout)) {
        swr_free(&d->resample);
        av_channel_layout_uninit(&d->channels);
        AVChannelLayout stereo = AV_CHANNEL_LAYOUT_STEREO,
                        surround_layout = AV_CHANNEL_LAYOUT_5POINT1;
        d->rate = f->sample_rate;
        d->sample_format = f->format;
        if (av_channel_layout_copy(&d->channels, &f->ch_layout) < 0 ||
            swr_alloc_set_opts2(&d->resample, six ? &surround_layout : &stereo, AV_SAMPLE_FMT_S16,
                                d->rate, &f->ch_layout, f->format, d->rate, 0, NULL) < 0 ||
            swr_init(d->resample) < 0)
            return -1;
    }
    const AudioStreamBasicDescription spec = {.mSampleRate = d->rate,
                                              .mFormatID = kAudioFormatLinearPCM,
                                              .mFormatFlags = kAudioFormatFlagIsSignedInteger |
                                                              kAudioFormatFlagIsPacked,
                                              .mBytesPerPacket = stride,
                                              .mFramesPerPacket = 1,
                                              .mBytesPerFrame = stride,
                                              .mChannelsPerFrame = stride / 2,
                                              .mBitsPerChannel = 16};
    const AudioChannelLayout layout = {.mChannelLayoutTag = kAudioChannelLayoutTag_MPEG_5_1_A};
    CMBlockBufferRef data = NULL;
    CMAudioFormatDescriptionRef desc = NULL;
    char *memory = NULL;
    int result = -1;
    if (CMBlockBufferCreateWithMemoryBlock(NULL, NULL, input_stride * f->nb_samples, NULL, NULL, 0,
                                           input_stride * f->nb_samples,
                                           kCMBlockBufferAssureMemoryNowFlag, &data))
        return -1;
    if (!CMBlockBufferGetDataPointer(data, 0, NULL, NULL, &memory) &&
        !CMAudioFormatDescriptionCreate(NULL, &spec, surround ? sizeof(layout) : 0,
                                        surround ? &layout : NULL, 0, NULL, NULL, &desc)) {
        uint8_t *out = (uint8_t *)memory;
        int count = swr_convert(d->resample, &out, f->nb_samples,
                                (const uint8_t **)f->extended_data, f->nb_samples);
        // Never infer silence from a synthesized timestamp or a downmix.
        double measured = s->measured_pts && f->ch_layout.nb_channels <= 2 ? s->pts : NAN;
        if (count == f->nb_samples && !d->process(d->io->opaque, (int16_t *)memory, frames,
                                                  input_stride / 2, d->rate, measured)) {
            result = MIX_FAILURE;
        } else if (count == f->nb_samples) {
            CMBlockBufferRef compact = NULL;
            if ((stride == input_stride && frames == count) ||
                !CMBlockBufferCreateWithBufferReference(NULL, data, 0, stride * frames, 0,
                                                        &compact)) {
                s->pcm_rate = d->rate;
                s->pcm_frames = frames;
                s->pcm_channels = stride / 2;
                // A packet tick or a millisecond delay can fall halfway between
                // samples at 44.1 kHz. Keep those clocks exact across blocks.
                const int ticks = d->format->streams[d->audio.index]->time_base.den;
                int scale = common_timescale(d->rate, ticks);
                if (delay != 0)
                    scale = common_timescale(scale, 1000);
                result = CMAudioSampleBufferCreateReadyWithPacketDescriptions(
                    NULL, compact ? compact : data, desc, frames, sample_time(s->pts, scale), NULL,
                    &s->buffer);
            }
            if (compact)
                CFRelease(compact);
        }
        CFRelease(desc);
    }
    CFRelease(data);
    return result;
}

// Join only completed, interleaved PCM. The first buffer supplies the exact
// presentation time and layout, including the 5.1 channel order.
CMSampleBufferRef xvp_join_pcm(const Sample *parts, size_t count, uint32_t frames) {
    if (!count || !frames || frames > 65536)
        return NULL;
    unsigned stride = 2 * parts[0].pcm_channels;
    if (stride != 4 && stride != 12)
        return NULL;
    size_t bytes = (size_t)stride * frames;
    CMBlockBufferRef data = NULL;
    if (CMBlockBufferCreateWithMemoryBlock(NULL, NULL, bytes, NULL, NULL, 0, bytes,
                                           kCMBlockBufferAssureMemoryNowFlag, &data))
        return NULL;
    CMSampleBufferRef joined = NULL;
    char *memory = NULL;
    if (CMBlockBufferGetDataPointer(data, 0, NULL, NULL, &memory))
        goto done;
    size_t used = 0;
    for (size_t i = 0; i < count; i++) {
        CMBlockBufferRef block = CMSampleBufferGetDataBuffer(parts[i].buffer);
        size_t size = (size_t)stride * parts[i].pcm_frames;
        if (!block || size > bytes - used || CMBlockBufferGetDataLength(block) != size ||
            CMBlockBufferCopyDataBytes(block, 0, size, memory + used))
            goto done;
        used += size;
    }
    CMSampleBufferRef first = parts[0].buffer;
    if (used == bytes && CMAudioSampleBufferCreateReadyWithPacketDescriptions(
                             NULL, data, CMSampleBufferGetFormatDescription(first), frames,
                             CMSampleBufferGetPresentationTimeStamp(first), NULL, &joined))
        joined = NULL;
done:
    CFRelease(data);
    return joined;
}

// Only sound() produces the private stereo blocks passed here. Keep the
// sample timing and format description intact when the filter drains.
int xvp_stereo_pcm(const Sample *sample, int16_t *pcm, size_t count, int replace) {
    if (!sample->buffer || sample->pcm_channels != 2 || !pcm || !count || count > 131072 ||
        count != sample->pcm_frames * 2u)
        return 0;
    CMBlockBufferRef block = CMSampleBufferGetDataBuffer(sample->buffer);
    size_t bytes = count * sizeof(*pcm);
    if (!block || CMBlockBufferGetDataLength(block) != bytes)
        return 0;
    return replace ? CMBlockBufferReplaceDataBytes(pcm, block, 0, bytes) == 0
                   : CMBlockBufferCopyDataBytes(block, 0, bytes, pcm) == 0;
}

// A packet may retain a whole laced block and separate side data. Charge
// shared buffers in full. An oversized packet stops further reads until it
// leaves the queue, so saturate each charge, never the running total.
static size_t packet_bytes(const AVPacket *packet) {
    size_t bytes = packet->size > 0 ? (size_t)packet->size : 0;
    if (packet->buf && packet->buf->size > bytes)
        bytes = packet->buf->size;
    if (bytes >= QUEUE_BYTES)
        return QUEUE_BYTES;
    if (packet->opaque_ref) {
        if (packet->opaque_ref->size >= QUEUE_BYTES - bytes)
            return QUEUE_BYTES;
        bytes += packet->opaque_ref->size;
    }
    for (int i = 0; i < packet->side_data_elems; i++) {
        size_t extra = packet->side_data[i].size;
        if (extra >= QUEUE_BYTES - bytes)
            return QUEUE_BYTES;
        bytes += extra;
    }
    return bytes;
}

// Only some formats can jump. The clock of the others is right even if it looks odd.
static void follow_clock(Decoder *d, AVPacket *packet) {
    if (!d->live || !(d->format->iformat->flags & AVFMT_TS_DISCONT))
        return;
    const AVRational base = d->format->streams[packet->stream_index]->time_base;
    const int64_t stamp = packet->dts != AV_NOPTS_VALUE ? packet->dts : packet->pts;
    const int track = packet->stream_index == d->video.index   ? 0
                      : packet->stream_index == d->audio.index ? 1
                                                               : 2;
    const double offset =
        d->splice(d->io->opaque, track, stamp == AV_NOPTS_VALUE ? NAN : stamp * av_q2d(base),
                  packet->duration * av_q2d(base));
    const int64_t ticks = llrint(offset / av_q2d(base));
    if (packet->dts != AV_NOPTS_VALUE)
        packet->dts += ticks;
    if (packet->pts != AV_NOPTS_VALUE)
        packet->pts += ticks;
}

static double queued_time(Decoder *d, const AVPacket *packet) {
    int64_t stamp = packet->dts;
    if (stamp == AV_NOPTS_VALUE && !d->queue.lead)
        stamp = packet->pts;
    if (stamp == AV_NOPTS_VALUE)
        return NAN;
    AVStream *stream = d->format->streams[packet->stream_index];
    return stamp * av_q2d(stream->time_base) - d->origin;
}

static int read_packet(Decoder *d, double delay, double advance) {
    PacketQueue *q = &d->queue;
    if (!q->lead && !advance && !q->count && !q->terminal) {
        const int result = av_read_frame(d->format, d->packet);
        if (result >= 0)
            follow_clock(d, d->packet);
        return result;
    }
    const unsigned limit = q->lead ? VIDEO_PACKETS : CAPTION_PACKETS;
    for (;;) {
        unsigned next = (q->first + q->count) % limit;
        if (q->count) {
            AVPacket *head = q->packets[q->first];
            double time = queued_time(d, head);
            double last = queued_time(d, q->packets[(next + limit - 1) % limit]);
            // Preserve decode order, including B-frames. Bound lookahead when
            // timestamps break, audio disappears or the programme ends.
            int ready = q->lead ? last - time >= 0.25 || last < time ||
                                      d->audio.next + delay >= time + q->lead
                                : !advance || last - time >= advance;
            if (q->terminal || q->count == limit || q->bytes >= QUEUE_BYTES || !isfinite(time) ||
                !isfinite(last) || ready) {
                q->bytes -= packet_bytes(head);
                av_packet_move_ref(d->packet, head);
                q->first = (q->first + 1) % limit;
                q->count--;
                return 0;
            }
        }
        if (q->terminal)
            return q->terminal;
        int code = av_read_frame(d->format, d->packet);
        // A demuxer reports a damaged packet and resumes at the next one.
        if (code == AVERROR_INVALIDDATA || code == AVERROR(EAGAIN))
            return code;
        if (code < 0) {
            q->terminal = code;
            continue;
        }
        follow_clock(d, d->packet);
        if (d->packet->stream_index != d->video.index &&
            (q->lead || d->packet->stream_index != d->audio.index))
            return 0;
        if (!q->packets[next] && !(q->packets[next] = av_packet_alloc()))
            return AVERROR(ENOMEM);
        // A read starts below the limit, so this sum stays below twice it.
        q->bytes += packet_bytes(d->packet);
        av_packet_move_ref(q->packets[next], d->packet);
        q->count++;
    }
}

// RPZA emits one picture per packet without reordering. Match the retained
// packet to a successful decode before counting any overwritten 4x4 blocks.
static int verify_picture(Decoder *d) {
    const AVPacket *packet = d->packet;
    const AVFrame *frame = d->frame;
    const AVCodecParameters *par = d->format->streams[d->video.index]->codecpar;
    if (packet->pts <= d->rpza.pts || packet->pts != frame->best_effort_timestamp ||
        packet->flags & (AV_PKT_FLAG_CORRUPT | AV_PKT_FLAG_DISCARD) || frame->decode_error_flags ||
        frame->flags & AV_FRAME_FLAG_CORRUPT || frame->width != par->width ||
        frame->height != par->height)
        return -1;
    d->rpza.pts = packet->pts;
    int covered =
        d->rpza.verify(d->io->opaque, packet->data, packet->size, frame->width, frame->height);
    if (covered > 0)
        d->rpza.verify = NULL;
    return covered;
}

// A packet duration may describe a decode interval or a rounded average.
// Keep at most one preroll reference until the next measured PTS resolves
// the interval. Cap the gap at one second and never extend a frame at EOF.
static int emit_held(Decoder *d, Sample *out, double end) {
    *out = d->candidate;
    out->duration = end - out->pts;
    int result = picture(d, out, d->held);
    av_frame_unref(d->held);
    return result == 0 ? 1 : d->map ? -1 : DAMAGE;
}

// Make decoder reference frames private before changing their active rows.
// Rust pairs the fields before seeking, scaling or composing subtitles.
static int field_picture(Decoder *d, AVFrame *f, Sample *sample) {
    int w = f->width, h = f->height;
    if (w < 1 || h < 2 || w > 8192 || h > 8192 || w * h > MAX_PIXELS || (h & 1))
        return -1;
    FieldPicture pic = {.format = f->format};
    pic.width[0] = w;
    pic.height[0] = h;
    switch (f->format) {
    case AV_PIX_FMT_RGB24:
    case AV_PIX_FMT_BGR24:
        pic.width[0] *= 3;
        break;
    case AV_PIX_FMT_YUV420P:
    case AV_PIX_FMT_YUV422P:
    case AV_PIX_FMT_YUV444P:
        if (f->format == AV_PIX_FMT_YUV420P && (h & 3))
            return -1;
        pic.width[1] = pic.width[2] = f->format == AV_PIX_FMT_YUV444P ? w : (w + 1) / 2;
        pic.height[1] = pic.height[2] = f->format == AV_PIX_FMT_YUV420P ? h / 2 : h;
        break;
    default:
        return -1;
    }
    if (av_frame_make_writable(f) < 0)
        return -1;
    for (int i = 0; i < 3; i++) {
        pic.data[i] = f->data[i];
        pic.stride[i] = f->linesize[i];
    }
    int result = d->filter(d->io->opaque, &pic, sample);
    if (result > 0) {
        sample->timestamp = sample->pts + d->origin;
        f->flags &= ~(AV_FRAME_FLAG_INTERLACED | AV_FRAME_FLAG_TOP_FIELD_FIRST);
    }
    return result;
}

// Receive every frame before submitting the next packet. At EOF both
// decoders need a separate flush to deliver delayed B-frames and PCM.
int xvp_decoder_next(Decoder *d, Sample *sample, double target, double delay, double advance,
                     int cooperative) {
    if (d->deferred_picture) {
        d->deferred_picture = 0;
        *sample = d->candidate;
        int result = picture(d, sample, d->frame);
        av_frame_unref(d->frame);
        return result == 0 ? 1 : d->map ? -1 : DAMAGE;
    }
    unsigned work = 0;
    for (;;) {
        // A speculative reverse pass can spend a full GOP in preroll.
        // Yield between packet operations so the worker can serve cache hits.
        if (cooperative && work++ == 4)
            return PREROLL;
        if (d->active) {
            Track *t = d->active;
            int ret = avcodec_receive_frame(t->context, d->frame);
            if (d->rpza.verify && t == &d->video) {
                if (ret < 0 || verify_picture(d) < 0)
                    return -1;
                av_packet_unref(d->packet);
                d->active = NULL;
            }
            if (ret == 0) {
                AVStream *st = d->format->streams[t->index];
                AVFrame *f = d->frame;
                sample->video = t == &d->video;
                if (sample->video)
                    d->renewed = 0;
                sample->matrix = f->colorspace;
                // DTS fallback is useful for playback, but it does not prove display cadence.
                const int timed = f->best_effort_timestamp != AV_NOPTS_VALUE;
                sample->measured_pts = timed && f->pts == f->best_effort_timestamp;
                sample->pts =
                    timed ? f->best_effort_timestamp * av_q2d(st->time_base) - d->origin : t->next;
                sample->timestamp = sample->pts + d->origin;
                sample->duration = f->duration * av_q2d(st->time_base);
                if (!sample->video && f->sample_rate > 0) {
                    // Matroska can round each audio block to milliseconds. Join consecutive
                    // blocks on the sample clock, before the output delay. A seek clears
                    // the resampler, so its first block keeps the new source time.
                    const double tick = av_q2d(st->time_base);
                    if (d->resample && d->rate == f->sample_rate && tick * d->rate > 1 &&
                        fabs(sample->pts - t->next) < fmin(tick, 0.001))
                        sample->pts = t->next;
                    sample->duration = f->nb_samples / (double)f->sample_rate;
                }
                if (!(sample->duration > 0 && sample->duration <= 10)) {
                    double fps = av_q2d(st->avg_frame_rate);
                    sample->duration = fps >= 1 && fps <= 240 ? 1 / fps : 1. / 30;
                }
                t->next = sample->pts + sample->duration;
                // Feed reordered frames, including seek preroll, before
                // dropping any pictures. The callback never retains a frame.
                if (d->caption && sample->video) {
                    const AVFrameSideData *cc = av_frame_get_side_data(f, AV_FRAME_DATA_A53_CC);
                    if (cc && cc->size)
                        d->caption(d->io->opaque, cc->data, cc->size);
                }
                if (d->filter && sample->video) {
                    int keep = field_picture(d, f, sample);
                    if (keep <= 0) {
                        av_frame_unref(f);
                        if (keep < 0)
                            return -1;
                        continue;
                    }
                }
                // Remember one timestamp even for discarded seek preroll.
                if (sample->video) {
                    sample->previous_video_pts = d->previous_video_pts;
                    d->previous_video_pts = sample->measured_pts ? sample->pts : NAN;
                }
                // A reordered MOV frame can be held longer or shorter than
                // its decode delta. Apply the validated interval just once.
                if (sample->video && d->picture_end > d->picture_start) {
                    double tolerance = 0.5 * av_q2d(st->time_base);
                    if (sample->pts < d->picture_start - tolerance) {
                        av_frame_unref(f);
                        continue;
                    }
                    if (fabs(sample->pts - d->picture_start) < tolerance &&
                        sample->pts < d->picture_end)
                        sample->duration = d->picture_end - sample->pts;
                    d->picture_end = 0;
                }
                if (d->seeking_picture && sample->video) {
                    const double delta = round(sample->pts * 1e6) - round(target * 1e6);
                    if (sample->measured_pts && delta < 0 && delta >= -1000000) {
                        av_frame_unref(d->held);
                        av_frame_move_ref(d->held, f);
                        d->candidate = *sample;
                        continue;
                    }
                    if (delta < -1000000)
                        av_frame_unref(d->held);
                    if (!sample->measured_pts || delta >= 0) {
                        d->seeking_picture = 0;
                        if (sample->measured_pts && delta > 0 && d->held->buf[0] &&
                            sample->pts - d->candidate.pts <= 1.) {
                            Sample next = *sample;
                            int result = emit_held(d, sample, next.pts);
                            d->candidate = next;
                            d->deferred_picture = 1;
                            return result;
                        }
                        av_frame_unref(d->held);
                    }
                }
                // Bound PCM at the period boundary before applying a host
                // audio delay. Keep the samples preceding the splice.
                int frames = f->nb_samples;
                if (!sample->video && f->sample_rate > 0 && isfinite(d->audio_end)) {
                    double left = round((d->audio_end - sample->pts) * f->sample_rate);
                    if (left <= 0) {
                        av_frame_unref(f);
                        continue;
                    }
                    if (left < frames) {
                        frames = (int)left;
                        sample->duration = frames / (double)f->sample_rate;
                    }
                }
                // Keep fallback timestamps in the source domain. Shift only the
                // PCM presentation time, once, before creating its sample buffer.
                if (!sample->video)
                    sample->pts += delay;
                // Match FrameTimes and Core Media on a microsecond grid. For
                // example the boundary at 119/24 is requested as 4.958333.
                const double end = sample->pts + sample->duration;
                if (sample->video ? round(end * 1e6) <= round(target * 1e6) : end <= target) {
                    av_frame_unref(f);
                    continue;
                }
                if (sample->video && d->rpza.verify)
                    return -1; // The requested picture still contains unknown pixels.
                int code = sample->video ? picture(d, sample, f) : sound(d, sample, frames, delay);
                av_frame_unref(f);
                // A requested channel layout or mix cannot be silently bypassed.
                if ((sample->video && d->map && code != 0) ||
                    (!sample->video && code == MIX_FAILURE))
                    return -1;
                // One unusable picture or block is consumed. The next call
                // continues with the one after it.
                return code == 0 ? 1 : DAMAGE;
            }
            d->active = NULL;
            if (ret != AVERROR(EAGAIN) && ret != AVERROR_EOF)
                return damage(d, t, ret);
        }
        if (d->drain) {
            if (d->drain > 2) {
                if (d->seeking_picture && d->held->buf[0]) {
                    d->seeking_picture = 0;
                    const double end = d->candidate.pts + d->candidate.duration;
                    if (round(end * 1e6) > round(target * 1e6))
                        return emit_held(d, sample, end);
                    av_frame_unref(d->held);
                }
                return 0;
            }
            Track *t = d->drain++ == 1 ? &d->video : &d->audio;
            if (t->context && avcodec_send_packet(t->context, NULL) >= 0)
                d->active = t;
            continue;
        }
        av_packet_unref(d->packet);
        int code = read_packet(d, delay, advance);
        if (d->rpza.verify) {
            // Rust caps the video history. Also bound all interleaved packets.
            if (code < 0 || !d->rpza.packets || d->packet->size < 0 ||
                d->packet->size > d->rpza.bytes)
                return -1;
            d->rpza.packets--;
            d->rpza.bytes -= d->packet->size;
        }
        if (code == AVERROR_EOF) {
            d->drain = 1;
            continue;
        }
        if (code == AVERROR_INVALIDDATA || code == AVERROR(EAGAIN))
            return DAMAGE;
        if (code < 0)
            return -1;
        int i = d->packet->stream_index;
        if (i == d->second_subtitle && subtitle_packet(d, sample))
            return 6;
        if (i == d->subtitle) {
            if (d->bitmap) {
                if (bitmap_packet(d, sample))
                    return 3;
            } else if (subtitle_packet(d, sample))
                return 2;
        }
        Track *t = i == d->video.index ? &d->video : i == d->audio.index ? &d->audio : NULL;
        if (d->rpza.verify && t == &d->video &&
            (!d->packet->data || !d->packet->size || d->packet->size > 16 * 1024 * 1024))
            return -1;
        int ret = t ? avcodec_send_packet(t->context, d->packet) : 0;
        if (!d->rpza.verify || t != &d->video)
            av_packet_unref(d->packet);
        else if (ret < 0)
            return -1;
        if (ret < 0)
            return damage(d, t, ret);
        d->active = t;
    }
}

// The default logger can print font paths and untrusted subtitle contents.
static void silent(int level, const char *format, va_list args, void *data) {
    (void)level;
    (void)format;
    (void)args;
    (void)data;
}
ASS_Library *xvp_ass_library(void) {
    ASS_Library *lib = ass_library_init();
    if (lib)
        ass_set_message_cb(lib, silent, NULL);
    return lib;
}

int xvp_bitmap_track(Decoder *d) { return d->bitmap != NULL; }
int xvp_ass_events(const ASS_Track *track) { return track->n_events; }
