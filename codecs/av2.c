// SPDX-License-Identifier: LGPL-2.1-or-later
// Presents the AV2 reference decoder to the worker as an FFmpeg decoder.
#include "avm/avm_decoder.h"
#include "avm/avmdx.h"
#include "libavcodec/avcodec.h"
#include "libavcodec/codec_internal.h"
#include "libavcodec/decode.h"
#include "libavutil/imgutils.h"
#include "libavutil/pixdesc.h"

// More than the format can hold back for reordering or show at once.
enum { MAX_PENDING = 64, MAX_READY = 16 };

typedef struct Av2 {
    avm_codec_ctx_t codec;
    // The next packet, read ahead when its time is needed.
    AVPacket *packet;
    int held, ended, drained, open;
    int64_t pending[MAX_PENDING];
    int count;
    // Pictures of the last packet that have not left yet.
    AVFrame *ready[MAX_READY];
    int first, last;
    int64_t shown, step;
} Av2;

static av_cold void stop(Av2 *s) {
    if (s->open)
        avm_codec_destroy(&s->codec);
    s->open = 0;
    av_packet_unref(s->packet);
    for (int i = 0; i < MAX_READY; ++i)
        av_frame_unref(s->ready[i]);
}

static av_cold int av2_close(AVCodecContext *ctx) {
    Av2 *s = ctx->priv_data;
    if (s->packet)
        stop(s);
    av_packet_free(&s->packet);
    for (int i = 0; i < MAX_READY; ++i)
        av_frame_free(&s->ready[i]);
    return 0;
}

static int start(Av2 *s) {
    const avm_codec_dec_cfg_t config = {.threads = 1};
    if (avm_codec_dec_init(&s->codec, avm_codec_av2_dx(), &config, 0) != AVM_CODEC_OK)
        return AVERROR_EXTERNAL;
    s->open = 1;
    s->held = s->ended = s->drained = 0;
    s->count = s->first = s->last = 0;
    s->shown = AV_NOPTS_VALUE;
    s->step = 0;
    return 0;
}

static av_cold int av2_init(AVCodecContext *ctx) {
    Av2 *s = ctx->priv_data;
    for (int i = 0; i < MAX_READY; ++i)
        if (!(s->ready[i] = av_frame_alloc()))
            return AVERROR(ENOMEM);
    s->packet = av_packet_alloc();
    return s->packet ? start(s) : AVERROR(ENOMEM);
}

// The library cannot drop its references, so a flush replaces it.
static av_cold void av2_flush(AVCodecContext *ctx) {
    Av2 *s = ctx->priv_data;
    stop(s);
    start(s);
}

// Pictures leave in presentation order, while packets arrive in decoding
// order. The earliest time still waiting therefore belongs to the next one.
static void expect(Av2 *s, int64_t pts) {
    if (pts == AV_NOPTS_VALUE)
        return;
    if (s->count == MAX_PENDING)
        memmove(s->pending, s->pending + 1, --s->count * sizeof(*s->pending));
    int at = s->count++;
    for (; at > 0 && s->pending[at - 1] > pts; --at)
        s->pending[at] = s->pending[at - 1];
    s->pending[at] = pts;
}

// A packet that shows nothing must not lend its time to a later picture.
static void forget(Av2 *s, int64_t pts) {
    for (int at = 0; at < s->count; ++at)
        if (s->pending[at] == pts) {
            memmove(s->pending + at, s->pending + at + 1, (--s->count - at) * sizeof(*s->pending));
            return;
        }
}

static int64_t earliest(Av2 *s) {
    if (!s->count)
        return AV_NOPTS_VALUE;
    const int64_t pts = s->pending[0];
    memmove(s->pending, s->pending + 1, --s->count * sizeof(*s->pending));
    return pts;
}

static enum AVPixelFormat layout(const avm_image_t *img) {
    static const enum AVPixelFormat formats[][3] = {
        {AV_PIX_FMT_GRAY8, AV_PIX_FMT_GRAY10LE, AV_PIX_FMT_GRAY12LE},
        {AV_PIX_FMT_YUV420P, AV_PIX_FMT_YUV420P10LE, AV_PIX_FMT_YUV420P12LE},
        {AV_PIX_FMT_YUV422P, AV_PIX_FMT_YUV422P10LE, AV_PIX_FMT_YUV422P12LE},
        {AV_PIX_FMT_YUV444P, AV_PIX_FMT_YUV444P10LE, AV_PIX_FMT_YUV444P12LE},
        {AV_PIX_FMT_GBRP, AV_PIX_FMT_GBRP10LE, AV_PIX_FMT_GBRP12LE},
    };
    if (img->bit_depth != 8 && img->bit_depth != 10 && img->bit_depth != 12)
        return AV_PIX_FMT_NONE;
    int row;
    switch (img->fmt & ~AVM_IMG_FMT_HIGHBITDEPTH) {
    case AVM_IMG_FMT_I420:
        row = 1;
        break;
    case AVM_IMG_FMT_I422:
        row = 2;
        break;
    case AVM_IMG_FMT_I444:
        row = img->mc == AVM_CICP_MC_IDENTITY ? 4 : 3;
        break;
    default:
        return AV_PIX_FMT_NONE;
    }
    return formats[img->monochrome ? 0 : row][(img->bit_depth - 8) / 2];
}

static int copy(AVCodecContext *ctx, const avm_image_t *img, AVFrame *frame) {
    const enum AVPixelFormat format = layout(img);
    if (format == AV_PIX_FMT_NONE)
        return AVERROR_PATCHWELCOME;
    if (ctx->width != img->d_w || ctx->height != img->d_h) {
        const int ret = ff_set_dimensions(ctx, img->d_w, img->d_h);
        if (ret < 0)
            return ret;
    }
    ctx->pix_fmt = format;
    // A container's own description stands wherever the stream has none.
    if (img->cp != AVM_CICP_CP_UNSPECIFIED)
        ctx->color_primaries = (enum AVColorPrimaries)img->cp;
    if (img->tc != AVM_CICP_TC_UNSPECIFIED)
        ctx->color_trc = (enum AVColorTransferCharacteristic)img->tc;
    if (img->mc != AVM_CICP_MC_UNSPECIFIED)
        ctx->colorspace = (enum AVColorSpace)img->mc;
    ctx->color_range = img->range == AVM_CR_FULL_RANGE ? AVCOL_RANGE_JPEG : AVCOL_RANGE_MPEG;
    const int ret = ff_get_buffer(ctx, frame, 0);
    if (ret < 0)
        return ret;
    // The library always stores 16-bit samples.
    const AVPixFmtDescriptor *shape = av_pix_fmt_desc_get(format);
    for (int plane = 0; plane < shape->nb_components; ++plane) {
        const int w = plane ? AV_CEIL_RSHIFT(frame->width, shape->log2_chroma_w) : frame->width;
        const int h = plane ? AV_CEIL_RSHIFT(frame->height, shape->log2_chroma_h) : frame->height;
        for (int y = 0; y < h; ++y) {
            const uint8_t *from = img->planes[plane] + (ptrdiff_t)y * img->stride[plane];
            uint8_t *to = frame->data[plane] + (ptrdiff_t)y * frame->linesize[plane];
            if (img->bit_depth > 8) {
                memcpy(to, from, 2 * (size_t)w);
                continue;
            }
            const uint16_t *wide = (const uint16_t *)from;
            for (int x = 0; x < w; ++x)
                to[x] = (uint8_t)wide[x];
        }
    }
    frame->pkt_dts = AV_NOPTS_VALUE;
    return 0;
}

// Hold the next packet, unless the input ended. Its time can be needed first.
static int read_ahead(AVCodecContext *ctx) {
    Av2 *s = ctx->priv_data;
    while (!s->held && !s->ended) {
        const int ret = ff_decode_get_packet(ctx, s->packet);
        if (ret == AVERROR_EOF)
            s->ended = 1;
        else if (ret < 0)
            return ret;
        else if (s->packet->size)
            s->held = 1;
        else
            av_packet_unref(s->packet);
    }
    return 0;
}

static int decode(AVCodecContext *ctx) {
    Av2 *s = ctx->priv_data;
    avm_codec_err_t error;
    s->first = s->last = 0;
    if (s->held) {
        // Refuse a picture the player would not show before it allocates any.
        const AVPacket *pkt = s->packet;
        avm_codec_stream_info_t info = {0};
        error = avm_codec_peek_stream_info(avm_codec_av2_dx(), pkt->data, pkt->size, &info);
        if (error == AVM_CODEC_OK && info.w &&
            av_image_check_size2(info.w, info.h, ctx->max_pixels, AV_PIX_FMT_NONE, 0, ctx) < 0) {
            error = AVM_CODEC_CORRUPT_FRAME;
        } else {
            expect(s, pkt->pts);
            error = avm_codec_decode(&s->codec, pkt->data, pkt->size, NULL);
            if (error != AVM_CODEC_OK)
                forget(s, pkt->pts);
        }
        av_packet_unref(s->packet);
        s->held = 0;
    } else {
        s->drained = 1;
        error = avm_codec_decode(&s->codec, NULL, 0, NULL);
    }
    if (error == AVM_CODEC_MEM_ERROR)
        return AVERROR(ENOMEM);
    if (error != AVM_CODEC_OK)
        return s->drained ? AVERROR_EOF : AVERROR_INVALIDDATA;
    avm_codec_iter_t next = NULL;
    const avm_image_t *img;
    while (s->last < MAX_READY && (img = avm_codec_get_frame(&s->codec, &next))) {
        AVFrame *frame = s->ready[s->last];
        av_frame_unref(frame);
        const int ret = copy(ctx, img, frame);
        if (ret < 0)
            return ret;
        frame->pts = earliest(s);
        s->last++;
    }
    return 0;
}

static int av2_receive(AVCodecContext *ctx, AVFrame *out) {
    Av2 *s = ctx->priv_data;
    if (!s->open)
        return AVERROR_EXTERNAL;
    while (s->first == s->last) {
        if (s->drained)
            return AVERROR_EOF;
        int ret = read_ahead(ctx);
        if (ret >= 0)
            ret = decode(ctx);
        if (ret < 0)
            return ret;
    }
    AVFrame *frame = s->ready[s->first];
    // One packet can show several pictures but has a single time. Spread them
    // evenly until the next packet, or like the last ones at the end.
    if (frame->pts == AV_NOPTS_VALUE && s->shown != AV_NOPTS_VALUE) {
        const int ret = read_ahead(ctx);
        if (ret < 0)
            return ret;
        if (s->held && s->packet->pts != AV_NOPTS_VALUE && s->packet->pts > s->shown)
            s->step = FFMAX(1, (s->packet->pts - s->shown) / (s->last - s->first + 1));
        if (s->step > 0)
            frame->pts = s->shown + s->step;
    } else if (frame->pts != AV_NOPTS_VALUE && s->shown != AV_NOPTS_VALUE) {
        s->step = FFMAX(0, frame->pts - s->shown);
    }
    s->shown = frame->pts;
    s->first++;
    av_frame_move_ref(out, frame);
    return 0;
}

// FFmpeg has no identifier for AV2. It only uses this one to look up what
// kind of codec this is, and AV1 is the same kind.
const FFCodec xvp_av2_decoder = {
    .p.name = "av2",
    .p.type = AVMEDIA_TYPE_VIDEO,
    .p.id = AV_CODEC_ID_AV1,
    .p.capabilities = AV_CODEC_CAP_DELAY | AV_CODEC_CAP_DR1,
    .priv_data_size = sizeof(Av2),
    .init = av2_init,
    .close = av2_close,
    .flush = av2_flush,
    FF_CODEC_RECEIVE_FRAME_CB(av2_receive),
    .caps_internal = FF_CODEC_CAP_INIT_CLEANUP,
};
