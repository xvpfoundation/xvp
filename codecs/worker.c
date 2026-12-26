// SPDX-License-Identifier: LGPL-2.1-or-later
// One instance per file track and seek, or per stream task on a connection.
// Termination releases linear memory even during an interrupted read or decode.
#include "config_components.h"
#include <emscripten.h>
#include <libavcodec/avcodec.h>
#include <libavcodec/bsf.h>
#include <libavcodec/codec_internal.h>
#include <libavformat/avformat.h>
#include <libavformat/demux.h>
#include <libavformat/internal.h>
#include <libavutil/avstring.h>
#include <libavutil/display.h>
#include <libavutil/dovi_meta.h>
#include <libavutil/imgutils.h>
#include <libavutil/intreadwrite.h>
#include <libavutil/mathematics.h>
#include <libavutil/opt.h>
#include <libavutil/pixdesc.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>
#include <limits.h>
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

enum { IO_SIZE = 256 * 1024, MAX_CHANNELS = 8, MAX_SAMPLES = 65536, MAX_BLOCK = 1 << 22 };
// The module for AV2 has that one decoder, which FFmpeg itself doesn't list.
#ifndef AV2
#define AV2 0
#endif
// The packet reader is configured without decoders. Compile every decode,
// conversion and resampling path out of it, so the linker drops those
// libraries and the browser downloads a much smaller module for native playback.
#define SOFTWARE (CONFIG_H264_DECODER || CONFIG_AAC_DECODER || AV2)
// The module for rare files. Many of its formats have no index, no duration
// or no signature, so it also measures, restarts and identifies them.
#define EXTRA CONFIG_INDEO5_DECODER
// What pull returns besides an error: the input ended, one output was
// emitted, or one damaged packet or frame was skipped. The host asks the
// player's policy how much damage to accept.
enum { PULL_END = 0, PULL_OUTPUT = 1, PULL_DAMAGE = 2 };
static AVFormatContext *input;
#if SOFTWARE
static AVCodecContext *decoder;
#else
#define decoder ((AVCodecContext *)NULL)
#endif
static AVStream *stream;
static AVPacket *packet;
static AVFrame *frame, *converted;
// During a file seek, keep the latest earlier picture in decoder storage.
// The first picture at or after the target is delivered on the next pull.
static AVFrame *predecessor;
static int seeking_video, video_deferred, sound_deferred;
static double seek_us, predecessor_us, deferred_us;
static SwsContext *scaler;
static int64_t cursor, length;
static int draining, continuous, seek_recovery, preroll_ready;
static int gxf_mpeg2;
static int64_t previous_field = AV_NOPTS_VALUE, latest_field = AV_NOPTS_VALUE;
static double audio_target, next_audio_us, deferred_sound_us;
static int audio_anchored;
// Whether pictures count their own time, and whether a seek moved the demuxer.
static int picture_clock;
static double next_picture_us;
#if SOFTWARE
static int moved;
// Whether any packet said when it belongs, how many pictures did not, and the
// time of the packet in the decoder.
static int timed;
static int untimed;
static int64_t fed_pts = AV_NOPTS_VALUE;
#endif
static int elementary;
static int64_t picture_ticks;
static double picture_target;
static AVCodecContext *live_video, *live_audio;
static AVStream *video_stream, *audio_stream;
static uint8_t *pixels;
static unsigned capacity;
static uint8_t *replay;
static int replay_size, replay_read, replay_capacity, replay_limit, recording;
static int live_ready;

// JavaScript imports. Emscripten expands the bodies as JavaScript, so keep
// clang-format from interpreting the callbacks as C declarations.
// clang-format off
EM_ASYNC_JS(int, host_read, (double position, uint8_t *out, int count), {
    try {
        const bytes = await Module['read'](position, count);
        if (bytes.length > count) return -1;
        HEAPU8.set(bytes, out);
        return bytes.length;
    } catch {
        return -1;
    }
});

EM_JS(void, timeline, (double duration, double origin, double fps, const char *format, int estimate), {
    Module['timeline'](duration, origin, fps, UTF8ToString(format), estimate);
});

#if EXTRA
EM_JS_DEPS(source_name, "$stringToUTF8");
EM_JS(void, source_name, (char *out, int size), {
    stringToUTF8(Module['name'] || "", out, size);
});

EM_JS(void, measured, (double start, double end), {
    Module['measured'](start, end);
});
#endif

EM_JS(void, raw_timing, (int packets, double ticks, int num, int den), {
    Module['rawTiming'](packets, ticks, num, den);
});

EM_JS(void, metadata, (int video, const char *name, int w, int h, int profile,
                       int level, int rate, int channels, int supported, const uint8_t *extra, int size,
                       double rotation, int sar_num, int sar_den, double tick_us, int srgb, int dolby), {
    Module['describe'](video, UTF8ToString(name), w, h, profile, level, rate, channels, supported,
                       size > 0 ? HEAPU8.slice(extra, extra + size) : undefined, rotation, sar_num, sar_den, tick_us, srgb, dolby);
});

EM_JS(void, chapter, (double start, double end, const char *title), {
    Module['chapter'](start, end, UTF8ToString(title, 512));
});

EM_JS(void, file_tag, (const char *key, const char *value), {
    Module['fileTag'](UTF8ToString(key), UTF8ToString(value, 512));
});

EM_JS(void, cover, (const uint8_t *data, int size), {
    Module['cover'](HEAPU8.slice(data, data + size));
});

EM_JS(void, track_info, (int index, const char *name, const char *language, const char *title, int flags, int kind), {
    Module['track'](index, UTF8ToString(name), UTF8ToString(language, 64), UTF8ToString(title, 512), flags, kind);
});

EM_JS(void, script_data, (int font, const uint8_t *data, int size), {
    Module['scriptData'](font, HEAPU8.slice(data, data + size));
});

EM_JS(void, cue, (double start, double duration, const uint8_t *data, int size), {
    Module['cue'](start, duration, HEAPU8.slice(data, data + size));
});

#if CONFIG_PGSSUB_DECODER
EM_JS(void, bitmap, (double start, double duration, const uint8_t *data, int size), {
    Module['bitmap'](start, duration, HEAPU8.slice(data, data + size));
});
#endif

EM_JS(void, emit_packet, (const uint8_t *data, int size, double timestamp, int key), {
    Module['packet'](HEAPU8.slice(data, data + size), timestamp, key);
});

// The player decides when a joined broadcast may start. The time is NaN for
// a packet without a decode timestamp.
EM_JS(int, admit, (int video, int key, double seconds), {
    return Module['admit'](video, key, seconds);
});

EM_JS(void, emit_audio, (uint8_t **planes, int channels, int samples, int rate, double timestamp, double places), {
    const data = new Float32Array(samples * channels);
    for (let i = 0; i < channels; i++) {
        const offset = HEAPU32[(planes >>> 2) + i] >>> 2;
        data.set(HEAPF32.subarray(offset, offset + samples), i * samples);
    }
    Module['audio'](data, channels, rate, timestamp, places);
});

// WebCodecs may accept 8-bit planar frames but reject I420P10. Probe once
// on the first 10-bit picture, in the same worker that will create the frames.
EM_JS(int, supports_i420p10, (), {
    // The opt-in SDR mapper consumes the original planes before VideoFrame.
    if (Module['toneMapping'])
        return 1;
    try {
        const sample = new VideoFrame(new Uint8Array(12), {
            format: 'I420P10', codedWidth: 2, codedHeight: 2, timestamp: 0
        });
        sample.close();
        return 1;
    } catch {
        return 0;
    }
});

EM_JS(int, supports_i422p10, (), {
    try {
        const sample = new VideoFrame(new Uint8Array(16), {
            format: 'I422P10', codedWidth: 2, codedHeight: 2, timestamp: 0
        });
        const supported = sample.format === 'I422P10';
        sample.close();
        return supported ? 1 : 0;
    } catch {
        return 0;
    }
});

EM_JS(void, preroll_progress, (double timestamp), {
    Module['preroll'](timestamp);
});

EM_JS(int, wants_pixels, (), {
    return Module['rawPixels'] ? 1 : 0;
});

EM_JS(void, emit_pixels, (uint8_t *data, int size, int width, int height, const char *layout,
                          double timestamp, int matrix, int range, int primaries, int transfer), {
    if (!layout || !size)
        throw new Error('Unsupported or oversized decoder pixel layout.');
    Module['pixels'](HEAPU8.slice(data, data + size), width, height, UTF8ToString(layout),
                     timestamp, matrix, range, primaries, transfer);
});

EM_JS(void, emit_video, (uint8_t *data, int size, int width, int height, const char *layout, double timestamp,
                         int matrix, int range, int primaries, int transfer), {
    Module['video'](HEAPU8.subarray(data, data + size), width, height, UTF8ToString(layout), timestamp,
                    matrix, range, primaries, transfer);
});

EM_JS(int, rpza_coverage, (uint8_t *data, int size, int width, int height), {
    return Module['rpza'](HEAPU8.subarray(data, data + size), width, height);
});
// clang-format on

// Release the retained prefix once scanning is over and the demuxer has
// consumed all of it.
static void release_replay(void) {
    if (recording || replay_read < replay_size)
        return;
    free(replay);
    replay = NULL;
    replay_size = replay_read = replay_capacity = 0;
}

// A broadcast cannot seek back. While it is scanned, keep what the demuxer
// consumed so a longer scan can start over from the same first byte.
static int read_live(uint8_t *out, int count) {
    if (replay_read < replay_size) {
        const int n = FFMIN(count, replay_size - replay_read);
        memcpy(out, replay + replay_read, n);
        replay_read += n;
        release_replay();
        return n;
    }
    const int n = host_read(0, out, FFMIN(count, IO_SIZE));
    if (n < 0)
        return AVERROR(EIO);
    if (!n)
        return AVERROR_EOF;
    if (recording) {
        if (replay_size + n > replay_capacity) {
            const int grown = FFMIN(replay_limit, FFMAX(2 * replay_capacity, 4 * IO_SIZE));
            uint8_t *bytes = replay_size + n <= grown ? realloc(replay, grown) : NULL;
            if (!bytes) {
                // The prefix no longer fits. Finish with the current scan.
                recording = 0;
                return n;
            }
            replay = bytes;
            replay_capacity = grown;
        }
        memcpy(replay + replay_size, out, n);
        replay_size += n;
        replay_read = replay_size;
    }
    return n;
}

static int read_bytes(void *opaque, uint8_t *out, int count) {
    if (continuous)
        return read_live(out, count);
    if (cursor >= length)
        return AVERROR_EOF;
    const int size = FFMIN(FFMIN(count, IO_SIZE), length - cursor);
    const int n = host_read(cursor, out, size);
    if (n != size)
        return AVERROR(EIO);
    cursor += n;
    return n;
}

static int64_t seek_bytes(void *opaque, int64_t offset, int whence) {
    int64_t base;
    switch (whence & ~AVSEEK_FORCE) {
    case AVSEEK_SIZE:
        return length;
    case SEEK_SET:
        base = 0;
        break;
    case SEEK_CUR:
        base = cursor;
        break;
    case SEEK_END:
        base = length;
        break;
    default:
        return AVERROR(EINVAL);
    }
    // A seek may pass the end, as it can in any file. The next read reports
    // the end there, which a demuxer handles better than a failed seek.
    if (offset < -base || offset > INT64_MAX - base)
        return AVERROR(EINVAL);
    return cursor = base + offset;
}

static AVStream *first(enum AVMediaType type) {
    for (unsigned i = 0; i < input->nb_streams; i++)
        if (input->streams[i]->codecpar->codec_type == type &&
            !(input->streams[i]->disposition & AV_DISPOSITION_ATTACHED_PIC))
            return input->streams[i];
    return NULL;
}

// Keep the range and transfer explicit. Converting an untagged source
// here would bake a guess into RGB and discard useful YUV information.
static int srgb_420(int format, int matrix, int range, int primaries, int transfer) {
    return format == AV_PIX_FMT_YUV420P && matrix == AVCOL_SPC_BT709 && range == AVCOL_RANGE_MPEG &&
           primaries == AVCOL_PRI_BT709 && transfer == AVCOL_TRC_IEC61966_2_1;
}

// FFmpeg passes AV2 through without a name. MP4 and IVF keep its tag. Matroska
// drops its own, so recognize the sequence header that opens the first packet:
// an optional temporal delimiter, a size, then an OBU of type 1.
static int is_av2(const AVStream *s) {
    const AVCodecParameters *p = s->codecpar;
    if (p->codec_type != AVMEDIA_TYPE_VIDEO || p->codec_id != AV_CODEC_ID_NONE)
        return 0;
    if (p->codec_tag)
        return p->codec_tag == MKTAG('a', 'v', '0', '2') ||
               p->codec_tag == MKTAG('A', 'V', '0', '2');
    const PacketListEntry *entry = ffformatcontext(input)->packet_buffer.head;
    while (entry && entry->pkt.stream_index != s->index)
        entry = entry->next;
    if (!entry)
        return 0;
    const uint8_t *data = entry->pkt.data, *end = data + entry->pkt.size;
    if (end - data > 2 && data[0] == 1 && data[1] == 2 << 2)
        data += 2;
    int bytes = 0;
    while (bytes < 4 && data < end && *data & 0x80)
        ++data, ++bytes;
    return end - data > 8 && (data[1] & 0xfc) == 1 << 2;
}

static const char *codec_name(const AVStream *s) {
    return is_av2(s) ? "av2" : avcodec_get_name(s->codecpar->codec_id);
}

// Whether the pictures use Dolby's own color space, which no browser decoder
// converts. Other profiles hold a standard HDR or SDR picture.
static int dolby_colors(const AVCodecParameters *p) {
    const AVPacketSideData *side =
        av_packet_side_data_get(p->coded_side_data, p->nb_coded_side_data, AV_PKT_DATA_DOVI_CONF);
    if (!side || side->size < sizeof(AVDOVIDecoderConfigurationRecord))
        return 0;
    const AVDOVIDecoderConfigurationRecord *dolby = (const void *)side->data;
    return dolby->dv_profile == 5 ||
           (dolby->dv_profile == 10 && !dolby->dv_bl_signal_compatibility_id);
}

static void describe(AVStream *s) {
    if (!s)
        return;
    const AVCodecParameters *p = s->codecpar;
    double rotation = 0;
    AVRational sar = {1, 1};
    const enum AVMediaType type = p->codec_type;
    if (type == AVMEDIA_TYPE_VIDEO) {
        sar = av_guess_sample_aspect_ratio(input, s, NULL);
        const AVPacketSideData *matrix = av_packet_side_data_get(
            p->coded_side_data, p->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
        if (matrix && matrix->size >= 9 * sizeof(int32_t))
            rotation = av_display_rotation_get((const int32_t *)matrix->data);
    }
    metadata(type == AVMEDIA_TYPE_VIDEO, codec_name(s), p->width, p->height, p->profile, p->level,
             p->sample_rate, p->ch_layout.nb_channels,
             avcodec_find_decoder(p->codec_id) != NULL || (AV2 && is_av2(s)), p->extradata,
             p->extradata_size <= 1024 * 1024 ? p->extradata_size : 0, rotation, sar.num, sar.den,
             av_q2d(s->time_base) * 1e6,
             // The demux-only reader may know the profile before the pixel format.
             // Confirm the decoded format with the full module before switching.
             type == AVMEDIA_TYPE_VIDEO && p->codec_id == AV_CODEC_ID_H264 &&
                 srgb_420(p->format == AV_PIX_FMT_NONE ? AV_PIX_FMT_YUV420P : p->format,
                          p->color_space, p->color_range, p->color_primaries, p->color_trc),
             dolby_colors(p));
}

static void close_input(void) {
    AVIOContext *io = input ? input->pb : NULL;
    avformat_close_input(&input);
    if (io) {
        av_freep(&io->buffer);
        avio_context_free(&io);
    }
}

#if EXTRA || AV2 || !SOFTWARE
// Look for a format added here before FFmpeg guesses, since its own list is
// fixed. It has no reader for MIDI and cannot seek in AV2.
#if !EXTRA
extern const FFInputFormat xvp_ivf_demuxer;
#define OWN_FORMAT xvp_ivf_demuxer
#else
extern const FFInputFormat xvp_midi_demuxer;
#define OWN_FORMAT xvp_midi_demuxer
#endif
static const AVInputFormat *own_format(AVIOContext *io, const char *name) {
    uint8_t head[32 + AVPROBE_PADDING_SIZE] = {0};
    const int size = avio_read(io, head, 32);
    if (size <= 0 || avio_seek(io, 0, SEEK_SET) < 0)
        return NULL;
    const AVProbeData data = {.filename = name ? name : "", .buf = head, .buf_size = size};
    return OWN_FORMAT.read_probe(&data) > 0 ? &OWN_FORMAT.p : NULL;
}
#endif

// Open the demuxer and scan up to the given byte and duration budgets.
static int analyze(const AVInputFormat *format, int64_t bytes, int64_t duration) {
    input = avformat_alloc_context();
    uint8_t *buffer = av_malloc(IO_SIZE);
    AVIOContext *io = buffer ? avio_alloc_context(buffer, IO_SIZE, 0, NULL, read_bytes, NULL,
                                                  continuous ? NULL : seek_bytes)
                             : NULL;
    if (!input || !io) {
        if (io)
            avio_context_free(&io);
        av_free(buffer);
        avformat_free_context(input);
        input = NULL;
        return AVERROR(ENOMEM);
    }
    input->pb = io;
    input->flags |= AVFMT_FLAG_CUSTOM_IO;
    input->probesize = bytes;
    input->max_analyze_duration = duration;
    input->max_streams = 128;
    // Several raw formats can only be recognized by their file extension. The
    // host passes a fixed stem with that extension, never the original name.
    const char *name = NULL;
#if EXTRA
    char hint[32];
    source_name(hint, sizeof(hint));
    if (hint[0])
        name = hint;
#endif
#if EXTRA || AV2 || !SOFTWARE
    if (!format)
        format = own_format(io, name);
#endif
    // A failed open releases the context but leaves caller-supplied I/O.
    int ret = avformat_open_input(&input, name, format, NULL);
    if (ret < 0) {
        av_freep(&io->buffer);
        avio_context_free(&io);
        return ret;
    }
    // WAV may aggregate several ATRAC3+ or GSM-MS blocks but assign each
    // packet just one block's duration. Align it before the first read.
    if (!continuous && !strcmp(input->iformat->name, "wav") && input->nb_streams == 1) {
        const AVCodecParameters *p = input->streams[0]->codecpar;
        if ((p->codec_id == AV_CODEC_ID_ATRAC3P || p->codec_id == AV_CODEC_ID_GSM_MS) &&
            p->block_align > 0) {
            ret = av_opt_set_int(input->priv_data, "max_size", p->block_align, 0);
            if (ret < 0)
                return ret;
        }
    }
    return avformat_find_stream_info(input, NULL);
}

// Whether the scan found a video stream together with its picture format.
static int pictured(void) {
    const AVStream *video = first(AVMEDIA_TYPE_VIDEO);
    return video && video->codecpar->width > 0 && video->codecpar->height > 0 &&
           video->codecpar->format != AV_PIX_FMT_NONE;
}

static int publish_tracks(int angle);

EMSCRIPTEN_KEEPALIVE int open_input(double size, int angle) {
    av_log_set_level(AV_LOG_QUIET);
    av_max_alloc(64 * 1024 * 1024);
    if (input || !(size > 0 && size <= 9007199254740991.0))
        return AVERROR(EINVAL);
    cursor = 0;
    continuous = 0;
    length = (int64_t)size;
    int ret = analyze(NULL, 2 * 1024 * 1024, 2 * AV_TIME_BASE);
    return ret < 0 ? ret : publish_tracks(angle);
}

// Only the disposable probe traverses a small elementary stream to EOF.
// The Rust policy selects eligible inputs and bounds the scan. Count parser
// durations in exact stream ticks, not rounded floating-point seconds.
EMSCRIPTEN_KEEPALIVE int measure_packets(int limit) {
    if (!input || input->nb_streams != 1 || continuous || limit <= 0)
        return AVERROR(EINVAL);
    // The raw demuxer can invent 25 fps when sequence timing is absent.
    // Demand a rate from the parser or decoder before trusting durations.
    const AVCodecParameters *p = input->streams[0]->codecpar;
    if (p->codec_type == AVMEDIA_TYPE_VIDEO && (p->framerate.num <= 0 || p->framerate.den <= 0))
        return AVERROR_INVALIDDATA;
    AVPacket *pkt = av_packet_alloc();
    if (!pkt)
        return AVERROR(ENOMEM);
    int count = 0, ret;
    int64_t ticks = 0, last_end = -1;
    while ((ret = av_read_frame(input, pkt)) >= 0) {
        if (count >= limit || pkt->stream_index != 0 || pkt->size <= 0 ||
            pkt->flags & AV_PKT_FLAG_CORRUPT || pkt->duration <= 0 ||
            pkt->duration > INT64_C(9007199254740991) - ticks) {
            ret = AVERROR_INVALIDDATA;
            break;
        }
        // A truncated final LOAS packet can be reported as a whole frame.
        if (p->codec_id == AV_CODEC_ID_AAC_LATM &&
            (pkt->size < 3 || (AV_RB24(pkt->data) >> 13) != 0x2b7 ||
             (AV_RB24(pkt->data) & 0x1fff) + 3 != (unsigned)pkt->size)) {
            ret = AVERROR_INVALIDDATA;
            break;
        }
        last_end = pkt->pos >= 0 && pkt->pos <= length ? pkt->pos + pkt->size : -1;
        ticks += pkt->duration;
        count++;
        av_packet_unref(pkt);
    }
    av_packet_free(&pkt);
    if (ret != AVERROR_EOF || cursor != length ||
        (p->codec_id == AV_CODEC_ID_TRUEHD && last_end >= 0 && last_end != length) ||
        (input->pb->error && input->pb->error != AVERROR_EOF))
        return AVERROR_INVALIDDATA;
    const AVRational base = input->streams[0]->time_base;
    raw_timing(count, (double)ticks, base.num, base.den);
    return 0;
}

#if EXTRA
static int create_decoder(AVStream *source, AVCodecContext **out);
static int restart(void);

// Shorten and a few others put no time on their packets. Only decoding the
// sound tells how long it lasts.
static int measure_sound(int limit) {
    stream = input->streams[0];
    AVCodecContext *ctx = NULL;
    AVPacket *pkt = av_packet_alloc();
    AVFrame *sound = av_frame_alloc();
    int ret = pkt && sound ? restart() : AVERROR(ENOMEM);
    if (ret >= 0)
        ret = create_decoder(stream, &ctx);
    double seconds = 0;
    for (int count = 0; ret >= 0 && count <= limit; count++) {
        const int read = av_read_frame(input, pkt);
        if (read == AVERROR(ENOMEM) || read == AVERROR(EIO))
            ret = read;
        avcodec_send_packet(ctx, read < 0 ? NULL : pkt);
        av_packet_unref(pkt);
        while (avcodec_receive_frame(ctx, sound) >= 0)
            if (sound->sample_rate > 0)
                seconds += (double)sound->nb_samples / sound->sample_rate;
        if (read < 0)
            break;
    }
    avcodec_free_context(&ctx);
    av_frame_free(&sound);
    av_packet_free(&pkt);
    stream = NULL;
    if (ret >= 0 && seconds > 0)
        measured(0, seconds);
    return ret == AVERROR(ENOMEM) || ret == AVERROR(EIO) ? ret : 0;
}

// Files from games and editors often declare no duration. The disposable
// probe reads them to the end once and reports the span of their packets.
EMSCRIPTEN_KEEPALIVE int measure_file(int limit) {
    if (!input || continuous || limit <= 0)
        return AVERROR(EINVAL);
    AVPacket *pkt = av_packet_alloc();
    double *ends = av_calloc(input->nb_streams, sizeof(*ends));
    if (!pkt || !ends) {
        av_packet_free(&pkt);
        av_free(ends);
        return AVERROR(ENOMEM);
    }
    const unsigned streams = input->nb_streams;
    double start = INFINITY, end = 0;
    int count = 0, ret = 0;
    while (count < limit && (ret = av_read_frame(input, pkt)) >= 0) {
        const unsigned index = pkt->stream_index;
        const AVStream *s = index < streams ? input->streams[index] : NULL;
        const enum AVMediaType type = s ? s->codecpar->codec_type : AVMEDIA_TYPE_UNKNOWN;
        if (type == AVMEDIA_TYPE_VIDEO || type == AVMEDIA_TYPE_AUDIO) {
            const double scale = av_q2d(s->time_base);
            double span = pkt->duration > 0 ? pkt->duration * scale : 0;
            if (span <= 0 && type == AVMEDIA_TYPE_VIDEO)
                span = s->avg_frame_rate.num > 0 ? av_q2d(av_inv_q(s->avg_frame_rate)) : 0.04;
            double at = ends[index];
            if (pkt->pts != AV_NOPTS_VALUE)
                at = pkt->pts * scale;
            else if (pkt->dts != AV_NOPTS_VALUE)
                at = pkt->dts * scale;
            ends[index] = at + span;
            start = FFMIN(start, at);
            end = FFMAX(end, ends[index]);
        }
        count++;
        av_packet_unref(pkt);
    }
    av_packet_free(&pkt);
    av_free(ends);
    if (ret == AVERROR(ENOMEM) || ret == AVERROR(EIO))
        return ret;
    if (isfinite(start) && end > start)
        measured(start, end);
    else if (count && input->nb_streams == 1 &&
             input->streams[0]->codecpar->codec_type == AVMEDIA_TYPE_AUDIO)
        return measure_sound(limit);
    return 0;
}
#endif

#if SOFTWARE
// Return to the first packet of an input that cannot seek. The decoder runs
// forward from there and publishes nothing before the target.
static int restart(void) {
    const int index = stream->index;
    const enum AVCodecID codec = stream->codecpar->codec_id;
    close_input();
    cursor = 0;
    int ret = analyze(NULL, 2 * 1024 * 1024, 2 * AV_TIME_BASE);
    if (ret < 0)
        return ret;
    if ((unsigned)index >= input->nb_streams || input->streams[index]->codecpar->codec_id != codec)
        return AVERROR_INVALIDDATA;
    stream = input->streams[index];
    moved = draining = 0;
    return 0;
}
#endif

// A broadcast has no length and cannot seek. The player supplies the scan
// budgets and the size of the prefix kept for a longer scan. Returns whether
// the scan found the picture format.
EMSCRIPTEN_KEEPALIVE int open_broadcast(double bytes, double micros, double retain) {
    av_log_set_level(AV_LOG_QUIET);
    av_max_alloc(64 * 1024 * 1024);
    if (input || !(bytes > 0 && bytes <= INT_MAX) || !(micros > 0 && micros <= 6e7) ||
        !(retain >= 0 && retain <= INT_MAX))
        return AVERROR(EINVAL);
    const AVInputFormat *format = av_find_input_format("mpegts");
    if (!format)
        return AVERROR_DEMUXER_NOT_FOUND;
    continuous = 1;
    replay_limit = (int)retain;
    recording = replay_limit > 0;
    int ret = analyze(format, (int64_t)bytes, (int64_t)micros);
    return ret < 0 ? ret : pictured();
}

// A viewer who joins between random access points sees no parameter sets in
// a short scan. Replay the retained prefix through a longer one so playback
// starts at the next key picture with the platform decoder. Without a
// complete prefix the current scan stands.
EMSCRIPTEN_KEEPALIVE int rescan(double bytes, double micros) {
    if (!input || !continuous || !(bytes > 0 && bytes <= INT_MAX) || !(micros > 0 && micros <= 6e7))
        return AVERROR(EINVAL);
    if (!recording)
        return pictured();
    close_input();
    replay_read = 0;
    int ret = analyze(av_find_input_format("mpegts"), (int64_t)bytes, (int64_t)micros);
    return ret < 0 ? ret : pictured();
}

// Zero selects the primary video. Other values are one-based so an
// omitted WebAssembly argument also selects the primary stream.
static int publish_tracks(int angle) {
    if (!input)
        return AVERROR(EINVAL);
    recording = 0;
    release_replay();
    AVStream *video = first(AVMEDIA_TYPE_VIDEO);
    if (angle) {
        if (angle < 1 || (unsigned)angle > input->nb_streams)
            return AVERROR_STREAM_NOT_FOUND;
        video = input->streams[angle - 1];
        if (video->codecpar->codec_type != AVMEDIA_TYPE_VIDEO ||
            video->disposition & AV_DISPOSITION_ATTACHED_PIC)
            return AVERROR_STREAM_NOT_FOUND;
    }
    const AVRational fps = video ? av_guess_frame_rate(input, video, NULL) : (AVRational){0, 1};
    timeline(input->duration == AV_NOPTS_VALUE ? 0 : input->duration / (double)AV_TIME_BASE,
             input->start_time == AV_NOPTS_VALUE ? 0 : input->start_time / (double)AV_TIME_BASE,
             fps.den ? av_q2d(fps) : 0, input->iformat->name,
             input->duration_estimation_method == AVFMT_DURATION_FROM_BITRATE);
    describe(video);
    describe(first(AVMEDIA_TYPE_AUDIO));
    return 0;
}

EMSCRIPTEN_KEEPALIVE int publish(void) { return publish_tracks(0); }

static const char *tag(const AVDictionary *tags, const char *key) {
    const AVDictionaryEntry *entry = av_dict_get(tags, key, NULL, 0);
    return entry ? entry->value : "";
}

// MP4 commonly stores user-facing names on the handler. Ignore the generic
// muxer defaults so they do not obscure a more useful language label.
static const char *track_title(const AVDictionary *tags) {
    const char *title = tag(tags, "title");
    if (*title)
        return title;
    const char *handler = tag(tags, "handler_name");
    if (!strcmp(handler, "SoundHandler") || !strcmp(handler, "SubtitleHandler") ||
        !strcmp(handler, "VideoHandler"))
        return "";
    return handler;
}

// Copy a fixed set of descriptive fields only. Other tags can contain
// application identifiers, locations or opaque binary data.
static void file_metadata(void) {
    static const char *const keys[] = {"title", "artist", "album", "album_artist", "composer",
                                       "genre", "date",   "track", "disc",         "copyright"};
    for (unsigned i = 0; i < sizeof(keys) / sizeof(keys[0]); ++i) {
        const char *value = tag(input->metadata, keys[i]);
        if (*value)
            file_tag(keys[i], value);
    }
    for (unsigned i = 0; i < input->nb_streams; ++i) {
        const AVStream *s = input->streams[i];
        const AVPacket *pic = &s->attached_pic;
        const enum AVCodecID codec = s->codecpar->codec_id;
        if ((s->disposition & AV_DISPOSITION_ATTACHED_PIC) &&
            (codec == AV_CODEC_ID_MJPEG || codec == AV_CODEC_ID_PNG) && pic->data &&
            pic->size > 0 && pic->size <= 2 * 1024 * 1024) {
            cover(pic->data, pic->size);
            return;
        }
    }
}

// Catalog only during a probe. Decoder workers need no copies of titles or alternate headers.
EMSCRIPTEN_KEEPALIVE int catalog(int audio, int include_metadata) {
    if (include_metadata)
        file_metadata();
    for (unsigned i = 0; i < input->nb_chapters && i < 4096; ++i) {
        const AVChapter *c = input->chapters[i];
        const double scale = av_q2d(c->time_base);
        if (c->start != AV_NOPTS_VALUE && c->end > c->start)
            chapter(c->start * scale, c->end * scale, tag(c->metadata, "title"));
    }
    for (unsigned i = 0; i < input->nb_streams; ++i) {
        const AVStream *s = input->streams[i];
        const AVCodecParameters *p = s->codecpar;
        const int video = p->codec_type == AVMEDIA_TYPE_VIDEO;
        if (video ? (s->disposition & AV_DISPOSITION_ATTACHED_PIC)
                  : p->codec_type != AVMEDIA_TYPE_AUDIO && p->codec_type != AVMEDIA_TYPE_SUBTITLE)
            continue;
        track_info(s->index, codec_name(s), tag(s->metadata, "language"), track_title(s->metadata),
                   s->disposition, video ? 2 : p->codec_type == AVMEDIA_TYPE_AUDIO);
    }
    if (audio >= 0) {
        if ((unsigned)audio >= input->nb_streams ||
            input->streams[audio]->codecpar->codec_type != AVMEDIA_TYPE_AUDIO)
            return AVERROR_STREAM_NOT_FOUND;
        describe(input->streams[audio]);
    }
    return 0;
}

#if AV2
extern const FFCodec xvp_av2_decoder;
#endif

static int create_decoder(AVStream *source, AVCodecContext **out) {
#if !SOFTWARE
    return AVERROR_DECODER_NOT_FOUND;
#else
    const AVCodec *codec = avcodec_find_decoder(source->codecpar->codec_id);
#if AV2
    if (is_av2(source))
        codec = &xvp_av2_decoder.p;
#endif
    if (!codec)
        return AVERROR_DECODER_NOT_FOUND;
    AVCodecContext *ctx = avcodec_alloc_context3(codec);
    if (!ctx)
        return AVERROR(ENOMEM);
    int ret = avcodec_parameters_to_context(ctx, source->codecpar);
    if (ret < 0)
        return ret;
    ctx->codec_id = codec->id;
    ctx->max_pixels = 4096 * 2304;
    // Some game formats open with several seconds of sound in one packet.
    // FFmpeg counts this limit across all channels.
    ctx->max_samples = MAX_BLOCK;
    ctx->thread_count = 1;
    ctx->pkt_timebase = source->time_base;
    ret = avcodec_open2(ctx, codec, NULL);
    if (ret < 0)
        return ret;
    *out = ctx;
    return 0;
#endif
}

#if SOFTWARE
// Consecutive fragments of one adaptive stream hold one continuous recording.
// Codecs such as AAC blend each block with the one before it, so a decoder that
// starts over at every fragment fades in at every join. Keep a decoder without
// delayed output for the next fragment, and forget its past only if that
// fragment continues somewhere else.
static int fragment_audio, resumed;
static double fragment_us, carried_us;

EMSCRIPTEN_KEEPALIVE int start_fragment_audio(double offset_us) {
    fragment_audio = 1;
    fragment_us = offset_us;
    return 0;
}

static AVCodecContext *carried;
static AVCodecParameters *carried_format;

static int carries(void) {
    return fragment_audio && !(decoder->codec->capabilities & AV_CODEC_CAP_DELAY);
}

static int same_format(const AVCodecParameters *a, const AVCodecParameters *b) {
    return a->codec_id == b->codec_id && a->profile == b->profile &&
           a->sample_rate == b->sample_rate &&
           !av_channel_layout_compare(&a->ch_layout, &b->ch_layout) &&
           a->extradata_size == b->extradata_size &&
           (!a->extradata_size || !memcmp(a->extradata, b->extradata, a->extradata_size));
}

static int fragment_decoder(AVStream *source) {
    if (carried && same_format(carried_format, source->codecpar)) {
        decoder = carried;
        carried = NULL;
        decoder->pkt_timebase = source->time_base;
        resumed = 1;
        return 0;
    }
    avcodec_free_context(&carried);
    return create_decoder(source, &decoder);
}

static int carry(void) {
    if (!carried_format && !(carried_format = avcodec_parameters_alloc()))
        return AVERROR(ENOMEM);
    const int ret = avcodec_parameters_copy(carried_format, stream->codecpar);
    if (ret < 0)
        return ret;
    carried = decoder;
    decoder = NULL;
    carried_us = fragment_us + next_audio_us;
    return 0;
}

static void continue_fragment(int64_t pts) {
    resumed = 0;
    if (pts == AV_NOPTS_VALUE ||
        fabs(fragment_us + pts * av_q2d(stream->time_base) * 1e6 - carried_us) > 1000)
        avcodec_flush_buffers(decoder);
}
#endif

// A broadcast has one non-seekable input. Dispatch its interleaved packets to
// both decoders without duplicating requests or buffering a second input.
EMSCRIPTEN_KEEPALIVE int select_live(int native_video) {
    video_stream = first(AVMEDIA_TYPE_VIDEO);
    audio_stream = first(AVMEDIA_TYPE_AUDIO);
    if (!video_stream)
        return AVERROR_STREAM_NOT_FOUND;
    packet = av_packet_alloc();
    frame = av_frame_alloc();
    if (!packet || !frame)
        return AVERROR(ENOMEM);
    // With a platform video decoder, pull returns compressed video packets
    // and decoded audio from the same input. A null decoder selects packets.
    if (!native_video) {
        int ret = create_decoder(video_stream, &live_video);
        if (ret < 0)
            return ret;
    }
    return audio_stream ? create_decoder(audio_stream, &live_audio) : 0;
}

// MOV muxers can flag every RPZA packet as a keyframe. Start a speculative
// decode three seconds back and publish nothing until every 4x4 block has
// a verified reference. Rust limits the coverage scan. Also cap interleaved
// work here, including packets from other tracks.
static int rpza_preroll(double target) {
    const AVRational base = stream->time_base;
    if (base.num <= 0 || base.den <= 0)
        return 0;
    const int64_t from =
        av_rescale_q((int64_t)((target - 3.) * AV_TIME_BASE), AV_TIME_BASE_Q, base);
    if (av_seek_frame(input, stream->index, from, AVSEEK_FLAG_BACKWARD) < 0)
        return 0;
    int64_t last = AV_NOPTS_VALUE;
    int bytes = 32 * 1024 * 1024;
    for (int i = 0; i < 1024; i++) {
        if (av_read_frame(input, packet) < 0 || packet->size <= 0 || packet->size > bytes)
            return 0;
        bytes -= packet->size;
        if (packet->stream_index != stream->index) {
            av_packet_unref(packet);
            continue;
        }
        if (packet->pts <= last || packet->pts * av_q2d(base) > target ||
            packet->size > 16 * 1024 * 1024 ||
            packet->flags & (AV_PKT_FLAG_CORRUPT | AV_PKT_FLAG_DISCARD))
            return 0;
        last = packet->pts;
        if (avcodec_send_packet(decoder, packet) < 0 || avcodec_receive_frame(decoder, frame) < 0 ||
            frame->decode_error_flags || frame->flags & AV_FRAME_FLAG_CORRUPT ||
            frame->best_effort_timestamp != last)
            return 0;
        const int covered = rpza_coverage(packet->data, packet->size, frame->width, frame->height);
        av_packet_unref(packet);
        if (covered < 0)
            return 0;
        if (covered)
            return 1;
        av_frame_unref(frame);
    }
    return 0;
}

static int seek_rpza(double target) {
    const int index = stream->index;
    if (rpza_preroll(target)) {
        preroll_ready = 1;
        return 0;
    }
    // A block might never change, even over thousands of frames. Reopen
    // both the demuxer and decoder so speculative pixels cannot leak out.
#if SOFTWARE
    av_packet_unref(packet);
    av_frame_unref(frame);
    avcodec_free_context(&decoder);
    close_input();
    cursor = 0;
    int ret = analyze(NULL, 2 * 1024 * 1024, 2 * AV_TIME_BASE);
    if (ret < 0)
        return ret;
    if ((unsigned)index >= input->nb_streams ||
        input->streams[index]->codecpar->codec_id != AV_CODEC_ID_RPZA)
        return AVERROR_INVALIDDATA;
    stream = input->streams[index];
    return create_decoder(stream, &decoder);
#else
    return index < 0 ? AVERROR(EINVAL) : AVERROR_DECODER_NOT_FOUND;
#endif
}

// Times here are absolute media seconds. The host subtracts the source
// origin when it places decoded pictures and sounds on the player clock.
static int seek_track(int video, double target) {
    // Transport streams have no generic keyframe index. Start far enough
    // back to recover parameter sets and find a random access point.
    const double origin =
        input->start_time == AV_NOPTS_VALUE ? 0 : input->start_time / (double)AV_TIME_BASE;
    if (decoder && video && !continuous && target > origin + 0.001 && isfinite(target)) {
        seeking_video = 1;
        seek_us = target * 1e6;
    }
    // QuickTime Graphics can reuse unchanged blocks even across MOV sync
    // samples. Restoring just the first packet's palette leaves those pixels
    // undefined. Rebuild the decoder state in order, keeping only the latest
    // predecessor during preroll. The audio track still seeks independently.
    if (decoder && video && stream->codecpar->codec_id == AV_CODEC_ID_SMC)
        return 0;
    if (video && stream->codecpar->codec_id == AV_CODEC_ID_RPZA) {
        if (decoder && target > origin + 3. && fabs(target) < 9e12 &&
            avformat_index_get_entries_count(stream) > 0)
            return seek_rpza(target);
        return 0;
    }
    const int program = !strcmp(input->iformat->name, "mpeg");
    // GXF field indexes and WTV timestamp indexes can point into a GOP.
    const int recording =
        !strcmp(input->iformat->name, "gxf") || !strcmp(input->iformat->name, "wtv");
    const int unindexed = program || recording || !strcmp(input->iformat->name, "mpegts");
    double preroll = 0;
    if (unindexed) {
        preroll = video ? 5.0 : 0.25;
        if (!video && program)
            preroll = 1.0;
    }
    if (!video) {
        audio_target = target;
        // IMA4 stores only the top nine predictor bits. FFmpeg keeps the
        // lower bits across compatible packets. Reconstruct that history
        // for short inputs instead of introducing a step at the seek.
        if (decoder && stream->codecpar->codec_id == AV_CODEC_ID_ADPCM_IMA_QT &&
            target - origin <= 30. && length > 0 && length <= 16 * 1024 * 1024)
            return 0;
        // GSM uses the previous block's synthesis history.
        if (decoder && stream->codecpar->codec_id == AV_CODEC_ID_GSM_MS)
            preroll = 0.25;
        // Old RealAudio has interleaved blocks and no RM packet timestamps
        // to binary-search. Keep its original decoder state through preroll.
        if (decoder && stream->codecpar->codec_id == AV_CODEC_ID_RA_288 &&
            !strcmp(input->iformat->name, "rm") && input->start_time == AV_NOPTS_VALUE &&
            target <= 900. && length <= 16 * 1024 * 1024)
            return 0;
    }
    if (target - preroll > origin + 0.001 && target < 9e12) {
        const int64_t time = (int64_t)((target - preroll) * AV_TIME_BASE);
        // Passing -1 rounds to the nearest default-stream tick. That can
        // cross the next sync sample even on a backward seek. Seek on the
        // selected video clock and round down. MOV may index a reordered
        // key picture by DTS, so allow its signalled reorder window too.
        if (video && !unindexed) {
            const AVRational base = stream->time_base;
            if (base.num <= 0 || base.den <= 0)
                return AVERROR_INVALIDDATA;
            int64_t tick = av_rescale_q_rnd(time, AV_TIME_BASE_Q, base, AV_ROUND_DOWN);
            if (tick == INT64_MIN)
                return AVERROR_INVALIDDATA;
            const int delay = stream->codecpar->video_delay;
            if (delay > 0 && delay <= 16 && av_match_name("mov", input->iformat->name)) {
                const AVRational rate = av_guess_frame_rate(input, stream, NULL);
                if (rate.num > 0 && rate.den > 0) {
                    const int64_t lead = av_rescale_q_rnd(delay, av_inv_q(rate), base, AV_ROUND_UP);
                    if (lead > 0 && tick > INT64_MIN + lead)
                        tick -= lead;
                }
            }
            return av_seek_frame(input, stream->index, tick, AVSEEK_FLAG_BACKWARD);
        }
        // A PES can start mid-frame. MPEG audio sync may require scanning
        // multiple packets (32 MP2 frames at 48 kHz span 768 ms). Limit
        // decoder errors to the prefix before the first timestamped frame.
        if (unindexed && !video)
            seek_recovery = program ? 32 : 4;
        return av_seek_frame(input, -1, time, AVSEEK_FLAG_BACKWARD);
    }
    return 0;
}

EMSCRIPTEN_KEEPALIVE int select_track(int video, int software, double target, int index, int raw) {
    const enum AVMediaType type = video ? AVMEDIA_TYPE_VIDEO : AVMEDIA_TYPE_AUDIO;
    if (index >= 0 && (unsigned)index >= input->nb_streams)
        return AVERROR_STREAM_NOT_FOUND;
    stream = index < 0 ? first(type) : input->streams[index];
    if (!stream || stream->codecpar->codec_type != type ||
        stream->disposition & AV_DISPOSITION_ATTACHED_PIC)
        return AVERROR_STREAM_NOT_FOUND;
    gxf_mpeg2 = video && stream->codecpar->codec_id == AV_CODEC_ID_MPEG2VIDEO &&
                !strcmp(input->iformat->name, "gxf");
    packet = av_packet_alloc();
    frame = av_frame_alloc();
    if (!packet || !frame)
        return AVERROR(ENOMEM);
    if (software) {
#if SOFTWARE
        int ret = fragment_audio ? fragment_decoder(stream) : create_decoder(stream, &decoder);
        if (ret < 0)
            return ret;
#else
        return AVERROR_DECODER_NOT_FOUND;
#endif
    }
    // Raw byte positions cannot reliably identify a sample, keyframe or
    // presentation time. Rebuild state from the start in the worker and
    // suppress preroll before conversion or transfer to the presentation queue.
    if (raw) {
        if (!decoder || continuous || !isfinite(target) || input->nb_streams != 1)
            return AVERROR(EINVAL);
        elementary = 1;
        picture_ticks = 0;
        picture_target = audio_target = target;
        audio_anchored = !video;
        next_audio_us = 0;
        return 0;
    }
    int ret = seek_track(video, target);
#if SOFTWARE
    moved = target > 0.001;
#endif
#if EXTRA
    if (ret < 0 && ret != AVERROR(ENOMEM) && ret != AVERROR(EIO))
        ret = restart();
#endif
    return ret;
}

// A seek keeps an indexed packet reader open: the sample tables are already
// parsed, so only the cursor moves and no header is read again. A decoding
// reader holds codec state from the old position and is replaced instead.
EMSCRIPTEN_KEEPALIVE int reseek(double target) {
    if (!input || !stream || !packet || decoder || continuous || elementary || !isfinite(target))
        return AVERROR(ENOSYS);
    if (!av_match_name("mov", input->iformat->name) &&
        !av_match_name("matroska", input->iformat->name))
        return AVERROR(ENOSYS);
    const enum AVCodecID codec = stream->codecpar->codec_id;
    if (codec == AV_CODEC_ID_RPZA || codec == AV_CODEC_ID_SMC)
        return AVERROR(ENOSYS);
    const int video = stream->codecpar->codec_type == AVMEDIA_TYPE_VIDEO;
    const int64_t start = input->start_time == AV_NOPTS_VALUE ? 0 : input->start_time;
    av_packet_unref(packet);
    draining = seek_recovery = 0;
    if (target > start / (double)AV_TIME_BASE + 0.001 && target < 9e12)
        return seek_track(video, target);
    // A new input starts at its first packet. Return every track there.
    if (!video)
        audio_target = target;
    return av_seek_frame(input, -1, start, AVSEEK_FLAG_BACKWARD);
}

#if CONFIG_PGSSUB_DECODER
// One display set per message. Coordinates use the subtitle canvas, not
// the dimensions of the player's DOM element. The 12-byte header holds
// width, height and count. Each x/y/w/h is followed by tightly packed RGBA.
static int emit_bitmap(const AVSubtitle *sub, double pts, double length_s) {
    const int width = decoder->width, height = decoder->height;
    if (sub->num_rects > 32 || (sub->num_rects && (width < 1 || height < 1 || width > 4096 ||
                                                   height > 4096 || width * height > 4096 * 2304)))
        return AVERROR_INVALIDDATA;
    unsigned size = 12;
    for (unsigned i = 0; i < sub->num_rects; ++i) {
        const AVSubtitleRect *r = sub->rects[i];
        if (!r || r->type != SUBTITLE_BITMAP || !r->data[0] || !r->data[1] || r->nb_colors < 1 ||
            r->nb_colors > 256 || r->w <= 0 || r->h <= 0 || r->x < 0 || r->y < 0 ||
            r->x > width - r->w || r->y > height - r->h || r->linesize[0] != r->w)
            return AVERROR_INVALIDDATA;
        size += 16 + 4 * r->w * r->h;
        if (size > 8 * 1024 * 1024)
            return AVERROR_INVALIDDATA;
    }
    uint8_t *set = av_malloc(size);
    if (!set)
        return AVERROR(ENOMEM);
    AV_WL32(set, width);
    AV_WL32(set + 4, height);
    AV_WL32(set + 8, sub->num_rects);
    uint8_t *out = set + 12;
    for (unsigned i = 0; i < sub->num_rects; ++i) {
        const AVSubtitleRect *r = sub->rects[i];
        AV_WL32(out, r->x);
        AV_WL32(out + 4, r->y);
        AV_WL32(out + 8, r->w);
        AV_WL32(out + 12, r->h);
        out += 16;
        for (int j = 0; j < r->w * r->h; ++j) {
            unsigned index = r->data[0][j];
            if (index >= r->nb_colors) {
                av_free(set);
                return AVERROR_INVALIDDATA;
            }
            uint32_t argb = AV_RL32(r->data[1] + 4 * index);
            AV_WB32(out, (argb << 8) | (argb >> 24));
            out += 4;
        }
    }
    if (sub->pts != AV_NOPTS_VALUE)
        pts = sub->pts / (double)AV_TIME_BASE;
    double start = sub->start_display_time / 1000.;
    double end = sub->end_display_time == UINT32_MAX ? 0 : sub->end_display_time / 1000.;
    if (length_s > 0 && (end <= 0 || length_s < end))
        end = length_s;
    bitmap(pts + start, end > start ? end - start : 0, set, size);
    av_free(set);
    return 1;
}

static int decode_bitmap(double pts, double length_s) {
    if (packet->size > 4 * 1024 * 1024)
        return AVERROR_INVALIDDATA;
    AVSubtitle sub = {0};
    int got = 0;
    int ret = avcodec_decode_subtitle2(decoder, &sub, &got, packet);
    if (ret >= 0)
        ret = got ? emit_bitmap(&sub, pts, length_s) : 0;
    avsubtitle_free(&sub);
    return ret;
}
#endif

// Sparse subtitle streams must also yield during long gaps. A zero-byte message
// is a watermark, allowing the host to stop reading ahead while paused.
static double watermark;

// Only transfer font attachments after the host explicitly requests them
// on a selected ASS/SSA track. Never pass filenames or external references.
static void subtitle_script(const AVCodecParameters *par, int fonts) {
    if (!par->extradata || par->extradata_size <= 0 || par->extradata_size > 256 * 1024)
        return;
    script_data(0, par->extradata, par->extradata_size);
    if (!fonts)
        return;
    int count = 0, left = 4 * 1024 * 1024;
    for (unsigned i = 0; i < input->nb_streams && count < 4; ++i) {
        const AVCodecParameters *p = input->streams[i]->codecpar;
        if (p->codec_type != AVMEDIA_TYPE_ATTACHMENT ||
            (p->codec_id != AV_CODEC_ID_TTF && p->codec_id != AV_CODEC_ID_OTF) || !p->extradata ||
            p->extradata_size < 12 || p->extradata_size > 2 * 1024 * 1024 ||
            p->extradata_size > left)
            continue;
        script_data(1, p->extradata, p->extradata_size);
        left -= p->extradata_size;
        count++;
    }
}

EMSCRIPTEN_KEEPALIVE int select_text(int index, double start, int fonts) {
    if ((unsigned)index >= input->nb_streams)
        return AVERROR_STREAM_NOT_FOUND;
    stream = input->streams[index];
    if (stream->codecpar->codec_type != AVMEDIA_TYPE_SUBTITLE)
        return AVERROR_STREAM_NOT_FOUND;
    packet = av_packet_alloc();
    if (!packet)
        return AVERROR(ENOMEM);
#if CONFIG_PGSSUB_DECODER
    enum AVCodecID id = stream->codecpar->codec_id;
    if (id == AV_CODEC_ID_HDMV_PGS_SUBTITLE || id == AV_CODEC_ID_DVD_SUBTITLE ||
        id == AV_CODEC_ID_DVB_SUBTITLE) {
        int ret = create_decoder(stream, &decoder);
        if (ret < 0)
            return ret;
    }
#endif
    if (stream->codecpar->codec_id == AV_CODEC_ID_ASS ||
        stream->codecpar->codec_id == AV_CODEC_ID_SSA)
        subtitle_script(stream->codecpar, fonts);
    watermark = start;
    if (start > 0 && start < 9e12)
        return av_seek_frame(input, -1, (int64_t)(start * AV_TIME_BASE), AVSEEK_FLAG_BACKWARD);
    return 0;
}

EMSCRIPTEN_KEEPALIVE int pull_text(void) {
    for (;;) {
        int ret = av_read_frame(input, packet);
        if (ret < 0)
            return ret == AVERROR_EOF ? 0 : ret;
        AVStream *s = input->streams[packet->stream_index];
        const double scale = av_q2d(s->time_base);
        const double pts = packet->pts * scale;
        int emitted = 0;
        if (packet->pts != AV_NOPTS_VALUE) {
#if CONFIG_PGSSUB_DECODER
            if (s == stream && decoder) {
                ret = decode_bitmap(pts, packet->duration * scale);
                av_packet_unref(packet);
                if (ret)
                    return ret;
                continue;
            }
#endif
            if (s == stream && packet->duration > 0 && packet->size > 0 && packet->size <= 16384) {
                cue(pts, packet->duration * scale, packet->data, packet->size);
                emitted = 1;
            } else if (s->codecpar->codec_type == AVMEDIA_TYPE_VIDEO && pts >= watermark + 2) {
                watermark = pts;
                cue(pts, 0, NULL, 0);
                emitted = 1;
            }
        }
        av_packet_unref(packet);
        if (emitted)
            return 1;
    }
}

// Even a 40-sample TrueHD frame would otherwise rebuild the converter.
// Preserve the channel order and never resample or mix adjacent frames.
static SwrContext *converter;
static AVChannelLayout pcm_layout;
static int pcm_rate, pcm_format;
static uint8_t *pcm;
static unsigned pcm_capacity;

static void reset_converter(void) {
    swr_free(&converter);
    av_channel_layout_uninit(&pcm_layout);
    av_freep(&pcm);
    pcm_capacity = 0;
}

// Web Audio accepts 8 to 192 kHz. DSD decodes far above that and early game
// audio below it. Shift those by whole octaves, which keeps the filter short.
static int output_rate(int rate) {
#if EXTRA
    while (rate > 192000)
        rate /= 2;
    while (rate >= 1000 && rate < 8000)
        rate *= 2;
#endif
    return rate;
}

static int audio_frame(double timestamp) {
    const int channels = frame->ch_layout.nb_channels;
    const int samples = frame->nb_samples;
    const int rate = frame->sample_rate;
    const int target = output_rate(rate);
    if (channels <= 0 || channels > MAX_CHANNELS || samples <= 0 || samples > MAX_SAMPLES ||
        target < 8000 || target > 192000)
        return AVERROR_INVALIDDATA;
    // Where the channels play, as one bit each, if the stream says so.
    const double places =
        frame->ch_layout.order == AV_CHANNEL_ORDER_NATIVE ? (double)frame->ch_layout.u.mask : 0;
    if (frame->format == AV_SAMPLE_FMT_FLTP && target == rate) {
        emit_audio(frame->extended_data, channels, samples, rate, timestamp, places);
        return 1;
    }
    if (!converter || pcm_rate != rate || pcm_format != frame->format ||
        av_channel_layout_compare(&pcm_layout, &frame->ch_layout)) {
        reset_converter();
        int ret = av_channel_layout_copy(&pcm_layout, &frame->ch_layout);
        if (ret >= 0)
            ret = swr_alloc_set_opts2(&converter, &pcm_layout, AV_SAMPLE_FMT_FLTP, target,
                                      &pcm_layout, frame->format, rate, 0, NULL);
        if (ret >= 0)
            ret = swr_init(converter);
        if (ret < 0) {
            reset_converter();
            return ret;
        }
        pcm_rate = rate;
        pcm_format = frame->format;
    }
    int room = samples;
    if (target != rate) {
        // Samples still inside the filter belong before this block.
        timestamp -= swr_get_delay(converter, 1000000);
        room = swr_get_out_samples(converter, samples);
    }
    const int size = av_samples_get_buffer_size(NULL, channels, room, AV_SAMPLE_FMT_FLTP, 0);
    if (size <= 0)
        return AVERROR_INVALIDDATA;
    av_fast_malloc(&pcm, &pcm_capacity, size);
    if (!pcm)
        return AVERROR(ENOMEM);
    uint8_t *planes[MAX_CHANNELS] = {0};
    int ret = av_samples_fill_arrays(planes, NULL, pcm, channels, room, AV_SAMPLE_FMT_FLTP, 0);
    if (ret >= 0)
        ret = swr_convert(converter, planes, room, (const uint8_t **)frame->extended_data, samples);
    if (ret > 0)
        emit_audio(planes, channels, ret, target, timestamp, places);
    else if (!ret && target != rate)
        return PULL_DAMAGE;
    else
        reset_converter();
    return ret > 0 ? 1 : AVERROR_INVALIDDATA;
}

// The host accepts blocks of up to MAX_SAMPLES. Publish a longer one in parts,
// starting with the part that contains the seek target.
static int audio_block(double timestamp) {
    const int channels = frame->ch_layout.nb_channels;
    const int size = av_get_bytes_per_sample(frame->format);
    if (channels <= 0 || channels > MAX_CHANNELS || size <= 0)
        return AVERROR_INVALIDDATA;
    const int planar = av_sample_fmt_is_planar(frame->format);
    const double span = MAX_SAMPLES * 1e6 / frame->sample_rate;
    for (;;) {
        const int total = frame->nb_samples;
        const int early = audio_target > 0 && timestamp + span <= audio_target * 1e6;
        if (total <= MAX_SAMPLES)
            return audio_frame(timestamp);
        frame->nb_samples = MAX_SAMPLES;
        const int ret = early ? 0 : audio_frame(timestamp);
        for (int i = 0; i < (planar ? channels : 1); i++)
            frame->extended_data[i] += (ptrdiff_t)MAX_SAMPLES * size * (planar ? 1 : channels);
        frame->nb_samples = total - MAX_SAMPLES;
        timestamp += span;
        if (early)
            continue;
        sound_deferred = 1;
        deferred_sound_us = timestamp;
        return ret;
    }
}

// Some browsers require even coded dimensions for 4:2:0. The chroma
// planes already round up, so only luma needs padding. Replicate the edge
// samples to keep scaling filters from picking up uninitialized pixels.
static int pack_i420(const AVFrame *src, uint8_t *dst, int reduce) {
    const int input_bytes = src->format == AV_PIX_FMT_YUV420P10LE ? 2 : 1;
    const int output_bytes = reduce ? 1 : input_bytes;
    for (int plane = 0; plane < 3; plane++) {
        const int cols = plane ? (src->width + 1) / 2 : src->width;
        const int rows = plane ? (src->height + 1) / 2 : src->height;
        const int pad = !plane && (cols & 1);
        const int stride = (cols + pad) * output_bytes;
        if (!src->data[plane] || llabs(src->linesize[plane]) < input_bytes * cols)
            return AVERROR_INVALIDDATA;
        for (int y = 0; y < rows; y++) {
            const uint8_t *row = src->data[plane] + (ptrdiff_t)y * src->linesize[plane];
            if (reduce) {
                for (int x = 0; x < cols; x++)
                    dst[x] = av_clip_uint8((AV_RL16(row + 2 * x) + 2) >> 2);
            } else {
                memcpy(dst, row, cols * output_bytes);
            }
            if (pad)
                memcpy(dst + cols * output_bytes, dst + (cols - 1) * output_bytes, output_bytes);
            dst += stride;
        }
        if (!plane && (rows & 1)) {
            memcpy(dst, dst - stride, stride);
            dst += stride;
        }
    }
    return 0;
}

// Only expose documented software layouts. Alignment 1 omits decoder
// padding and copies the visible rows even for negative input strides.
static int decoder_pixels(const AVFrame *src, double timestamp) {
    const char *layout = NULL;
    switch (src->format) {
    case AV_PIX_FMT_RGB24:
    case AV_PIX_FMT_BGR24:
    case AV_PIX_FMT_RGBA:
    case AV_PIX_FMT_RGB555LE:
    case AV_PIX_FMT_GBRP10LE:
    case AV_PIX_FMT_YUV420P:
    case AV_PIX_FMT_YUV420P10LE:
    case AV_PIX_FMT_YUV422P10LE:
        layout = av_get_pix_fmt_name(src->format);
    }
    const int size = layout ? av_image_get_buffer_size(src->format, src->width, src->height, 1) : 0;
    if (size <= 0 || size > 32 * 1024 * 1024) {
        emit_pixels(NULL, 0, 0, 0, NULL, 0, 0, 0, 0, 0);
        return AVERROR(EINVAL);
    }
    av_fast_malloc(&pixels, &capacity, size);
    if (!pixels)
        return AVERROR(ENOMEM);
    int ret = av_image_copy_to_buffer(pixels, size, (const uint8_t *const *)src->data,
                                      src->linesize, src->format, src->width, src->height, 1);
    if (ret != size)
        return AVERROR_INVALIDDATA;
    emit_pixels(pixels, size, src->width, src->height, layout, timestamp, src->colorspace,
                src->color_range, src->color_primaries, src->color_trc);
    return 1;
}

// Change the pixel layout and nothing else. The converter maps colors when
// the two frames name different primaries or transfers, and rejects several
// valid combinations, so hide both from it. The page maps colors itself. An
// interlaced picture keeps its fields apart, which the converter does only
// if both frames carry the flag.
static int change_layout(AVFrame *out, const AVFrame *in) {
    static AVFrame *view;
    if (!view && !(view = av_frame_alloc()))
        return AVERROR(ENOMEM);
    int ret = av_frame_ref(view, in);
    if (ret < 0)
        return ret;
    while (view->nb_side_data > 0)
        av_frame_remove_side_data(view, view->side_data[0]->type);
    view->color_primaries = AVCOL_PRI_UNSPECIFIED;
    view->color_trc = AVCOL_TRC_UNSPECIFIED;
    if (!sws_test_colorspace(view->colorspace, 0))
        view->colorspace = AVCOL_SPC_UNSPECIFIED;
    out->flags |= in->flags & (AV_FRAME_FLAG_INTERLACED | AV_FRAME_FLAG_TOP_FIELD_FIRST);
    ret = sws_scale_frame(scaler, out, view);
    av_frame_unref(view);
    return ret;
}

#if DOLBY
const AVFrame *dolby_vision(const AVFrame *in);
#endif

static int video_frame(const AVFrame *decoded, double timestamp) {
#if DOLBY
    if (!(decoded = dolby_vision(decoded)))
        return AVERROR(ENOMEM);
#endif
    const int w = decoded->width, h = decoded->height;
    if (w <= 0 || h <= 0 || (int64_t)w * h > 4096 * 2304)
        return AVERROR_INVALIDDATA;
    if (wants_pixels())
        return decoder_pixels(decoded, timestamp);
    // Keep the common I420 path copy-only. Professional and archival codecs
    // also produce 4:2:2, 4:4:4, RGB, palette and higher bit-depth pictures.
    // Keep packed RGB in its original color model. Subsampling it to I420
    // loses edge detail and some browsers ignore the conversion matrix.
    // Preserve the existing 32 MiB transfer limit for large pictures.
    const int srgb = decoder && decoder->codec_id == AV_CODEC_ID_H264 &&
                     srgb_420(decoded->format, decoded->colorspace, decoded->color_range,
                              decoded->color_primaries, decoded->color_trc);
    const int fits = (int64_t)w * h <= 8 * 1024 * 1024;
    const int v210 = decoder && decoder->codec_id == AV_CODEC_ID_V210 &&
                     decoded->format == AV_PIX_FMT_YUV422P10LE && !(w & 1) && fits;
    static int ten_bit_422 = -1;
    if (v210 && ten_bit_422 < 0)
        ten_bit_422 = supports_i422p10();
    const int planar422 = v210 && ten_bit_422;
    const int archival_rgb =
        decoder &&
        ((decoder->codec_id == AV_CODEC_ID_RPZA && decoded->format == AV_PIX_FMT_RGB555LE) ||
         (decoder->codec_id == AV_CODEC_ID_R210 && decoded->format == AV_PIX_FMT_GBRP10LE));
#if EXTRA
    // Screen recordings, animations and stills lose thin colored lines when
    // their chroma is halved.
    const AVPixFmtDescriptor *layout_info = av_pix_fmt_desc_get(decoded->format);
    const int graphics =
        layout_info && layout_info->flags & (AV_PIX_FMT_FLAG_RGB | AV_PIX_FMT_FLAG_PAL);
#else
    const int graphics = 0;
#endif
    const int rgb =
        fits && (graphics || srgb || archival_rgb || (v210 && !planar422) ||
                 decoded->format == AV_PIX_FMT_RGB24 || decoded->format == AV_PIX_FMT_BGR24);
    const AVFrame *picture = decoded;
    static int ten_bit = -1;
    if (decoded->format == AV_PIX_FMT_YUV420P10LE && ten_bit < 0)
        ten_bit = supports_i420p10();
    const int reduce = decoded->format == AV_PIX_FMT_YUV420P10LE && !ten_bit;
    if (rgb || (!planar422 && decoded->format != AV_PIX_FMT_YUV420P &&
                decoded->format != AV_PIX_FMT_YUV420P10LE)) {
        if (!scaler)
            scaler = sws_alloc_context();
        if (!converted)
            converted = av_frame_alloc();
        if (!scaler || !converted)
            return AVERROR(ENOMEM);
        av_frame_unref(converted);
        converted->width = w;
        converted->height = h;
        // Keep the precision of a deeper source where the browser takes it.
        // Eight bits would leave visible bands in HDR.
        const AVPixFmtDescriptor *depth = av_pix_fmt_desc_get(decoded->format);
        const int deep = !rgb && depth && depth->comp[0].depth > 8 && fits;
        if (deep && ten_bit < 0)
            ten_bit = supports_i420p10();
        converted->format = rgb               ? AV_PIX_FMT_RGBA
                            : deep && ten_bit ? AV_PIX_FMT_YUV420P10LE
                                              : AV_PIX_FMT_YUV420P;
        converted->color_range = rgb ? AVCOL_RANGE_JPEG : AVCOL_RANGE_MPEG;
        // Label the output planes. RGB input must use a YUV matrix after
        // conversion, and the original full-range flag no longer applies.
        if (rgb)
            converted->colorspace = AVCOL_SPC_RGB;
        else if (decoded->colorspace == AVCOL_SPC_RGB)
            converted->colorspace = AVCOL_SPC_SMPTE170M;
        else if (sws_test_colorspace(decoded->colorspace, 1))
            converted->colorspace = decoded->colorspace;
        int ret = change_layout(converted, decoded);
        if (ret < 0)
            return ret;
        picture = converted;
    }
    const int format = reduce ? AV_PIX_FMT_YUV420P : picture->format;
    const int size = av_image_get_buffer_size(format, rgb ? w : FFALIGN(w, 2),
                                              rgb || planar422 ? h : FFALIGN(h, 2), 1);
    if (size <= 0 || size > 32 * 1024 * 1024)
        return AVERROR_INVALIDDATA;
    av_fast_malloc(&pixels, &capacity, size);
    if (!pixels)
        return AVERROR(ENOMEM);
    int ret = !rgb && !planar422 && (reduce || ((w | h) & 1))
                  ? pack_i420(picture, pixels, reduce)
                  : av_image_copy_to_buffer(pixels, size, (const uint8_t *const *)picture->data,
                                            picture->linesize, picture->format, w, h, 1);
    if (ret < 0)
        return ret;
    const char *layout = planar422                      ? "I422P10"
                         : rgb                          ? "RGBA"
                         : format == AV_PIX_FMT_YUV420P ? "I420"
                                                        : "I420P10";
    emit_video(pixels, size, w, h, layout, timestamp, picture->colorspace, picture->color_range,
               decoded->color_primaries, decoded->color_trc);
    return 1;
}

static int partial_seek_frame(int error) {
    if (error != AVERROR_INVALIDDATA || !seek_recovery)
        return 0;
    seek_recovery--;
    return 1;
}

// Recordings and broadcasts carry damaged packets. Report each one so the
// player can skip it. Allocation and transport failures are never damage.
static int damage(int error) {
    if (error == AVERROR(ENOMEM) || error == AVERROR(EIO) || error == AVERROR_EXIT)
        return error;
    return PULL_DAMAGE;
}

static int publish_predecessor(void) {
    int ret = video_frame(predecessor, predecessor_us);
    av_frame_free(&predecessor);
    return ret >= 0 ? ret : damage(ret);
}

// Hold a broadcast until the player admits it, at the first video random
// access point. The answer is final, so later packets skip the question.
static int live_started(const AVStream *source) {
    if (!live_ready) {
        const int64_t time = packet->dts == AV_NOPTS_VALUE ? packet->pts : packet->dts;
        live_ready = admit(source == video_stream, packet->flags & AV_PKT_FLAG_KEY,
                           time == AV_NOPTS_VALUE ? NAN : time * av_q2d(source->time_base));
    }
    return live_ready;
}

// The time one picture stays, in microseconds, for a file that does not say
// when each one appears.
static double picture_span(void) {
    if (frame->duration > 0)
        return frame->duration * av_q2d(stream->time_base) * 1e6;
    const AVRational rate =
        stream->avg_frame_rate.num > 0 ? stream->avg_frame_rate : stream->r_frame_rate;
    return rate.num > 0 && rate.den > 0 ? 1e6 * rate.den / rate.num : 40000;
}

// Pull exactly one output or report one damaged item. A full host queue
// stops both demux and decode.
EMSCRIPTEN_KEEPALIVE int pull(void) {
    if (video_deferred) {
        video_deferred = 0;
        int ret = video_frame(frame, deferred_us);
        return ret >= 0 ? ret : damage(ret);
    }
    if (sound_deferred) {
        sound_deferred = 0;
        int ret = audio_block(deferred_sound_us);
        return ret >= 0 ? ret : damage(ret);
    }
    for (;;) {
        if (decoder) {
            int ret = preroll_ready ? 0 : avcodec_receive_frame(decoder, frame);
            preroll_ready = 0;
            if (partial_seek_frame(ret))
                continue;
            if (ret == AVERROR_EOF)
                return predecessor ? publish_predecessor() : PULL_END;
            if (ret == 0) {
                const int video = stream->codecpar->codec_type == AVMEDIA_TYPE_VIDEO;
                int64_t pts = frame->best_effort_timestamp;
                if (elementary && video) {
                    // The decoder emits presentation order even when packets
                    // have only DTS or no timestamps at all.
                    if (frame->duration <= 0 || frame->duration > INT64_MAX - picture_ticks)
                        return AVERROR_INVALIDDATA;
                    pts = picture_ticks;
                    picture_ticks += frame->duration;
                    // Retain a frame ending on the requested boundary so
                    // thumbnail(duration) has a final picture to present.
                    if (picture_ticks * av_q2d(stream->time_base) + 1e-6 < picture_target)
                        continue;
                }
                // GXF numbers fields in presentation order but supplies only
                // DTS. MPEG-2 can hold one picture for reordering. Consume
                // the older field first and keep the last one for draining.
                if (gxf_mpeg2 && frame->pts == AV_NOPTS_VALUE) {
                    if (previous_field != AV_NOPTS_VALUE) {
                        pts = previous_field;
                        previous_field = AV_NOPTS_VALUE;
                    } else if (latest_field != AV_NOPTS_VALUE) {
                        pts = latest_field;
                        latest_field = AV_NOPTS_VALUE;
                    }
                }
#if SOFTWARE
                // WMA Pro reads the head of a packet before its first block,
                // which then lacks the time of the packet.
                if (pts == AV_NOPTS_VALUE && !continuous && !video && !audio_anchored)
                    pts = fed_pts;
                // A picture with a time follows soon if packets have one.
                if (pts == AV_NOPTS_VALUE && !continuous &&
                    !(video ? picture_clock : audio_anchored) &&
                    !(timed && video && ++untimed <= 64)) {
                    // Some old formats carry no time at all. Count from the
                    // first packet, which means going back to it after a seek.
                    if (moved) {
                        ret = restart();
                        if (ret < 0)
                            return ret;
                        avcodec_flush_buffers(decoder);
                        continue;
                    }
                    if (video)
                        picture_clock = 1;
                    else
                        audio_anchored = 1;
                }
#endif
                if (pts == AV_NOPTS_VALUE && !(video ? picture_clock : audio_anchored))
                    continue;
                seek_recovery = 0;
                double timestamp = pts == AV_NOPTS_VALUE ? video ? next_picture_us : next_audio_us
                                                         : pts * av_q2d(stream->time_base) * 1e6;
                if (video) {
#if SOFTWARE
                    // One packet of a recording can hold several pictures and
                    // time only the first. The others follow it.
                    if (!continuous && !gxf_mpeg2)
                        picture_clock = 1;
#endif
                    next_picture_us = timestamp + picture_span();
                    if (seeking_video) {
                        // VideoFrame rounds microseconds. Preserve boundary
                        // decisions for the Rust presentation queue, including
                        // variable frame rates and a seek to the final frame.
                        if (floor(timestamp + 0.5) < seek_us) {
                            if (!predecessor)
                                predecessor = av_frame_alloc();
                            if (!predecessor)
                                return AVERROR(ENOMEM);
                            av_frame_unref(predecessor);
                            av_frame_move_ref(predecessor, frame);
                            predecessor_us = timestamp;
                            preroll_progress(timestamp);
                            continue;
                        }
                        seeking_video = 0;
                        if (predecessor) {
                            video_deferred = 1;
                            deferred_us = timestamp;
                            return publish_predecessor();
                        }
                    }
                    ret = video_frame(frame, timestamp);
                } else if (frame->sample_rate <= 0 || frame->nb_samples <= 0) {
                    ret = AVERROR_INVALIDDATA;
                } else {
                    // A packet may yield many PCM blocks with a timestamp only on
                    // the first (e.g. Monkey's Audio). Count samples even during
                    // preroll and resynchronize whenever the decoder supplies PTS.
                    // Matroska can express a 40-sample, 48 kHz lossless
                    // block only to the nearest millisecond. Two rounded
                    // endpoints can differ by one tick. Keep the sample
                    // clock inside that bound and preserve larger cuts.
                    const enum AVCodecID id = stream->codecpar->codec_id;
                    if (audio_anchored && (id == AV_CODEC_ID_MLP || id == AV_CODEC_ID_TRUEHD) &&
                        stream->time_base.num == 1 && stream->time_base.den == 1000 &&
                        fabs(timestamp - next_audio_us) <= 1000.0001)
                        timestamp = next_audio_us;
                    next_audio_us = timestamp + frame->nb_samples * 1e6 / frame->sample_rate;
                    audio_anchored = 1;
                    // The host trims the first block overlapping the seek target.
                    if (audio_target > 0 && next_audio_us <= audio_target * 1e6)
                        continue;
                    ret = audio_block(timestamp);
                }
                // An unusable picture or block is consumed. The next call
                // continues with the one after it.
                return ret >= 0 ? ret : damage(ret);
            }
            // Damage at the very end of a file is the end of the file.
            if (ret != AVERROR(EAGAIN)) {
                if (draining && predecessor)
                    return publish_predecessor();
                return draining ? PULL_END : damage(ret);
            }
        }
        int ret = av_read_frame(input, packet);
        // GXF probes for one more packet header beyond the trailer. Only
        // flush on exhaustion of the known file, never on a failed read.
        if (ret == AVERROR_INVALIDDATA && !continuous && !strcmp(input->iformat->name, "gxf") &&
            input->pb->eof_reached && !input->pb->error && avio_tell(input->pb) == length)
            ret = AVERROR_EOF;
        if (ret == AVERROR_EOF) {
            if (continuous || !decoder)
                return 0;
            draining = 1;
#if SOFTWARE
            // Every block is out already. Draining would end this decoder.
            if (carries())
                return PULL_END;
#endif
            ret = avcodec_send_packet(decoder, NULL);
            if (ret < 0)
                return ret;
            continue;
        }
        // Files cut short, and formats that end without saying so, report
        // assorted errors once every byte is consumed.
        if (ret < 0 && ret != AVERROR_EOF && !continuous && ret != AVERROR(ENOMEM) &&
            ret != AVERROR(EIO) && ret != AVERROR_EXIT && !input->pb->error &&
            avio_feof(input->pb) && avio_tell(input->pb) >= length) {
            if (!decoder)
                return PULL_END;
            draining = 1;
            ret = avcodec_send_packet(decoder, NULL);
            if (ret < 0 && ret != AVERROR_EOF)
                return ret;
            continue;
        }
        // A demuxer reports a damaged packet and resumes at the next one.
        if (ret == AVERROR_INVALIDDATA || ret == AVERROR(EAGAIN))
            return PULL_DAMAGE;
        if (ret < 0)
            return ret;
        if (continuous) {
            AVStream *source = input->streams[packet->stream_index];
            if ((source != video_stream && source != audio_stream) || !live_started(source)) {
                av_packet_unref(packet);
                continue;
            }
            stream = source;
#if SOFTWARE
            decoder = source == video_stream ? live_video : live_audio;
#endif
        }
        if (packet->stream_index == stream->index) {
            // Some muxers leave the presentation time off pictures that are
            // shown in decoding order. Dropping them would lose references.
            const int64_t pts = packet->pts == AV_NOPTS_VALUE ? packet->dts : packet->pts;
            if (!decoder && pts != AV_NOPTS_VALUE) {
                emit_packet(packet->data, packet->size, pts * av_q2d(stream->time_base) * 1e6,
                            packet->flags & AV_PKT_FLAG_KEY);
                av_packet_unref(packet);
                return PULL_OUTPUT;
            }
            if (decoder) {
#if SOFTWARE
                fed_pts = pts;
                if (pts != AV_NOPTS_VALUE)
                    timed = 1;
                if (resumed)
                    continue_fragment(pts);
#endif
                ret = avcodec_send_packet(decoder, packet);
                if (gxf_mpeg2 && ret >= 0) {
                    previous_field = latest_field;
                    latest_field = packet->dts;
                }
            }
        }
        av_packet_unref(packet);
        if (partial_seek_frame(ret))
            continue;
        if (ret < 0)
            return damage(ret);
    }
}

// Only the adaptive audio worker reads several inputs. Release every other
// per-fragment allocation, including the custom AVIO buffer, before the host
// can publish completion. Failed or cancelled jobs discard the entire worker.
EMSCRIPTEN_KEEPALIVE int finish_fragment_audio(void) {
    if (!input || continuous || !draining || !decoder || !stream ||
        stream->codecpar->codec_type != AVMEDIA_TYPE_AUDIO)
        return AVERROR(EINVAL);
    reset_converter();
    av_frame_free(&frame);
    av_packet_free(&packet);
#if SOFTWARE
    if (carries()) {
        const int ret = carry();
        if (ret < 0)
            return ret;
    } else {
        avcodec_free_context(&decoder);
    }
    resumed = 0;
#endif
    stream = NULL;
    close_input();
    cursor = length = 0;
    draining = seek_recovery = audio_anchored = elementary = sound_deferred = 0;
    audio_target = next_audio_us = 0;
    return 0;
}

#if CONFIG_MP4_MUXER
// Repackage one bounded transport segment for Media Source. Keep the stream
// timestamps intact across segments. Rust chooses the presentation offset
// at each discontinuity. Only a successful fragment allows worker reuse.
// clang-format off
EM_JS(void, emit_fragment, (const uint8_t *data, int size), {
    Module['fragment'](HEAPU8.slice(data, data + size));
});
// clang-format on

EMSCRIPTEN_KEEPALIVE int fragment(void) {
    AVFormatContext *out = NULL;
    int ret = avformat_alloc_output_context2(&out, NULL, "mp4", NULL);
    if (ret < 0)
        return ret;
    AVStream *video = first(AVMEDIA_TYPE_VIDEO);
    AVStream *audio = first(AVMEDIA_TYPE_AUDIO);
    AVBSFContext *aac = NULL;
    if (audio && audio->codecpar->codec_id == AV_CODEC_ID_AAC) {
        const AVBitStreamFilter *filter = av_bsf_get_by_name("aac_adtstoasc");
        if (!filter)
            return AVERROR_BSF_NOT_FOUND;
        if ((ret = av_bsf_alloc(filter, &aac)) < 0 ||
            (ret = avcodec_parameters_copy(aac->par_in, audio->codecpar)) < 0)
            return ret;
        aac->time_base_in = audio->time_base;
        if ((ret = av_bsf_init(aac)) < 0)
            return ret;
    }
    AVStream *tracks[] = {video, audio};
    if (!video && !audio)
        return AVERROR_STREAM_NOT_FOUND;
    for (unsigned i = 0; i < 2; i++) {
        AVStream *src = tracks[i];
        if (!src)
            continue;
        AVStream *dst = avformat_new_stream(out, NULL);
        if (!dst)
            return AVERROR(ENOMEM);
        if ((ret = avcodec_parameters_copy(dst->codecpar, src->codecpar)) < 0)
            return ret;
        dst->codecpar->codec_tag = 0;
        dst->time_base = src->time_base;
        dst->avg_frame_rate = src->avg_frame_rate;
    }
    if ((ret = avio_open_dyn_buf(&out->pb)) < 0)
        return ret;
    out->flags &= ~AVFMT_FLAG_AUTO_BSF;
    out->avoid_negative_ts = AVFMT_AVOID_NEG_TS_DISABLED;
    AVDictionary *options = NULL;
    av_dict_set(&options, "movflags",
                "delay_moov+default_base_moof+frag_custom+frag_discont+skip_trailer", 0);
    av_dict_set(&options, "use_editlist", "0", 0);
    ret = avformat_write_header(out, &options);
    av_dict_free(&options);
    if (ret < 0)
        return ret;
    AVPacket *pkt = av_packet_alloc();
    if (!pkt)
        return AVERROR(ENOMEM);
    while ((ret = av_read_frame(input, pkt)) >= 0) {
        AVStream *src = input->streams[pkt->stream_index];
        if (src != video && src != audio) {
            av_packet_unref(pkt);
            continue;
        }
        // ADTS to AudioSpecificConfig is a one-in, one-out conversion.
        if (src == audio && aac) {
            if ((ret = av_bsf_send_packet(aac, pkt)) < 0 ||
                (ret = av_bsf_receive_packet(aac, pkt)) < 0)
                return ret;
        }
        pkt->stream_index = (src == audio && video) ? 1 : 0;
        pkt->pos = -1;
        av_packet_rescale_ts(pkt, src->time_base, out->streams[pkt->stream_index]->time_base);
        if ((ret = av_interleaved_write_frame(out, pkt)) < 0)
            return ret;
    }
    if (ret != AVERROR_EOF)
        return ret;
    if ((ret = av_write_trailer(out)) < 0)
        return ret;
    uint8_t *data = NULL;
    const int size = avio_close_dyn_buf(out->pb, &data);
    if (size <= 0)
        return AVERROR_INVALIDDATA;
    // Never carry demuxer state across segments. The custom input buffer
    // belongs to the caller, including replacements made during probing.
    AVIOContext *io = input->pb;
    av_packet_free(&pkt);
    av_bsf_free(&aac);
    out->pb = NULL;
    avformat_free_context(out);
    avformat_close_input(&input);
    av_freep(&io->buffer);
    avio_context_free(&io);
    emit_fragment(data, size);
    av_free(data);
    return 0;
}
#endif
