// See the header. This file only translates: what to do with a damaged packet or an
// inexact place in a file is decided by whoever calls it.
#include "xvp_ffmpeg.h"

#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/avstring.h>
#include <libavutil/dovi_meta.h>
#include <libavutil/ffversion.h>
#include <libavutil/imgutils.h>
#include <libavutil/mem.h>
#include <libavutil/pixdesc.h>
#include <libswscale/swscale.h>
#include <string.h>

// Files come from strangers. None of them gets more than this, whatever it says.
enum {
    MAX_PIXELS = 4096 * 2304,
    // A second of sound at the highest rate, several times over.
    MAX_SAMPLES = 1 << 22,
    MAX_CHANNELS = 64,
    MAX_PACKET = 64 << 20,
    MAX_CONFIG = 16 << 20,
    // The largest piece of memory at once. A picture with 16 bits and four planes fits.
    MAX_MEMORY = 256 << 20,
    MAX_TRACKS = 64,
    // How much is read to find out what a file is, and what is in it.
    MAX_PROBE = 4 << 20,
    BUFFER = 32 << 10,
    // How many seconds of RPZA have most likely painted every part of the picture.
    RUN_UP = 10,
};

static const AVRational UNIT = {1, XVP_UNITS_PER_SECOND};

// Stands behind the bytes of a packet and its palette, if it has one.
static const uint8_t PALETTE[8] = {'p', 'a', 'l', 'e', 't', 't', 'e', 0};

struct XvpReader {
    XvpBytes bytes;
    AVFormatContext *format;
    AVIOContext *io;
    AVPacket *packet;
    // The colors of the tracks whose pictures only have numbers for them. FFmpeg gives them out
    // once, but whoever goes somewhere else needs them again.
    uint8_t *palettes[MAX_TRACKS];
    // One bit for each track that gave a packet since the last jump.
    uint64_t begun;
};

struct XvpDecoder {
    AVCodecContext *codec;
    AVPacket *packet;
    AVFrame *frame;
    SwsContext *scale;
    // Which channel of the frame comes at each place.
    uint8_t order[MAX_CHANNELS];
};

static int64_t units(int64_t time, AVRational tick) {
    if (tick.num <= 0 || tick.den <= 0)
        return XVP_NO_TIME;
    return av_rescale_q_rnd(time, tick, UNIT, AV_ROUND_NEAR_INF | AV_ROUND_PASS_MINMAX);
}

static int is_valid(int width, int height) {
    return width > 0 && height > 0 && (int64_t)width * height <= MAX_PIXELS;
}

static void limit(AVCodecContext *codec) {
    codec->max_pixels = FFMIN(codec->max_pixels, MAX_PIXELS);
    codec->max_samples = FFMIN(codec->max_samples, MAX_SAMPLES);
}

#ifdef XVP_FFMPEG_WRAP
// While FFmpeg looks into a file, it opens decoders of its own. They take options only for
// the tracks that are known at the start, but some formats find more on the way. So the
// linker sends every call through here.
int __real_avcodec_open2(AVCodecContext *, const AVCodec *, AVDictionary **);
int __wrap_avcodec_open2(AVCodecContext *codec, const AVCodec *kind, AVDictionary **options) {
    limit(codec);
    return __real_avcodec_open2(codec, kind, options);
}
#endif

// Its own function comes with the options that it was built with, and with folders of that
// computer in them.
static const char *version_name(void) { return FFMPEG_VERSION; }

static const AVCodec *find(const char *name) {
    const AVCodecDescriptor *about = name ? avcodec_descriptor_get_by_name(name) : NULL;
    return about ? avcodec_find_decoder(about->id) : NULL;
}

static int32_t decodes(const char *name) {
    const AVCodec *codec = find(name);
    if (!codec)
        return 0;
    return codec->type == AVMEDIA_TYPE_VIDEO ? 1 : codec->type == AVMEDIA_TYPE_AUDIO ? 2 : 0;
}

static int32_t reads(const char *name) { return name && av_find_input_format(name) != NULL; }

// The reader.

static int pull(void *owner, uint8_t *to, int size) {
    const XvpReader *r = owner;
    int32_t count = r->bytes.read(r->bytes.owner, to, size);
    if (!count)
        return AVERROR_EOF;
    return count < 0 || count > size ? AVERROR(EIO) : count;
}

static int64_t move(void *owner, int64_t position, int whence) {
    const XvpReader *r = owner;
    if (whence & AVSEEK_SIZE)
        return r->bytes.size < 0 ? AVERROR(ENOSYS) : r->bytes.size;
    if ((whence & ~AVSEEK_FORCE) != SEEK_SET || position < 0)
        return AVERROR(EINVAL);
    return r->bytes.seek(r->bytes.owner, position) < 0 ? AVERROR(EIO) : position;
}

// A file can name other files, and nobody has asked for those.
static int refuse(AVFormatContext *format, AVIOContext **io, const char *url, int flags,
                  AVDictionary **options) {
    (void)format, (void)url, (void)flags, (void)options;
    *io = NULL;
    return AVERROR(EACCES);
}

// Some formats take the end of the bytes for the end of the file, whatever the reason was.
static int has_failed(const XvpReader *r) {
    return r->io && r->io->error < 0 && r->io->error != AVERROR_EOF;
}

static void reader_close(XvpReader *r) {
    if (!r)
        return;
    avformat_close_input(&r->format);
    if (r->io)
        av_freep(&r->io->buffer);
    avio_context_free(&r->io);
    av_packet_free(&r->packet);
    for (int i = 0; i < MAX_TRACKS; i++)
        av_free(r->palettes[i]);
    av_free(r);
}

static int32_t reader_open(const XvpBytes *bytes, XvpReader **out, XvpFile *file) {
    int32_t result = XVP_NO_MEMORY;
    XvpReader *r = av_mallocz(sizeof(*r));
    if (!r)
        return result;
    r->bytes = *bytes;
    r->format = avformat_alloc_context();
    r->packet = av_packet_alloc();
    uint8_t *buffer = av_malloc(BUFFER);
    if (buffer)
        r->io = avio_alloc_context(buffer, BUFFER, 0, r, pull, NULL, move);
    if (!r->format || !r->packet || !r->io) {
        if (!r->io)
            av_free(buffer);
        goto fail;
    }
    // If nobody knows the size, the bytes come one after the other. Whoever looks at the end first
    // then waits for all of them.
    r->io->seekable = bytes->size < 0 ? 0 : AVIO_SEEKABLE_NORMAL;
    r->format->pb = r->io;
    r->format->flags |= AVFMT_FLAG_CUSTOM_IO;
    r->format->io_open = refuse;
    r->format->max_streams = MAX_TRACKS;
    r->format->probesize = MAX_PROBE;
    r->format->max_analyze_duration = 2 * AV_TIME_BASE;
    int error = avformat_open_input(&r->format, NULL, NULL, NULL);
    if (error >= 0) {
        // What it does not find out here, a decoder does later.
        error = avformat_find_stream_info(r->format, NULL);
        if (error != AVERROR(ENOMEM) && r->format->nb_streams)
            error = 0;
    }
    if (error < 0 || !r->format->nb_streams || has_failed(r)) {
        result = error == AVERROR(ENOMEM) ? XVP_NO_MEMORY
                 : has_failed(r)          ? XVP_NO_BYTES
                                          : XVP_UNSUPPORTED;
        goto fail;
    }
    // What came already is there for whoever goes back.
    r->io->seekable = AVIO_SEEKABLE_NORMAL;
    file->format = r->format->iformat->name;
    file->start = units(r->format->start_time, AV_TIME_BASE_Q);
    file->length = units(r->format->duration, AV_TIME_BASE_Q);
    file->tracks = (int32_t)r->format->nb_streams;
    file->chapters = (int32_t)r->format->nb_chapters;
    *out = r;
    return XVP_OK;
fail:
    reader_close(r);
    return result;
}

static const char *text(AVDictionary *tags, const char *key) {
    const AVDictionaryEntry *entry = av_dict_get(tags, key, NULL, 0);
    return entry ? entry->value : NULL;
}

static uint64_t speakers(const AVChannelLayout *layout) {
    return layout->order == AV_CHANNEL_ORDER_NATIVE ? layout->u.mask : 0;
}

static void colors(int32_t to[4], enum AVColorPrimaries primaries,
                   enum AVColorTransferCharacteristic transfer, enum AVColorSpace matrix,
                   int is_full) {
    to[0] = primaries;
    to[1] = transfer;
    to[2] = matrix;
    to[3] = is_full;
}

static const void *extra(const AVCodecParameters *p, enum AVPacketSideDataType type, size_t size) {
    const AVPacketSideData *data =
        av_packet_side_data_get(p->coded_side_data, p->nb_coded_side_data, type);
    return data && data->size >= size ? data->data : NULL;
}

static int32_t reader_track(XvpReader *r, int32_t index, XvpTrack *out) {
    if (index < 0 || (unsigned)index >= r->format->nb_streams)
        return XVP_UNSUPPORTED;
    AVStream *s = r->format->streams[index];
    const AVCodecParameters *p = s->codecpar;
    memset(out, 0, sizeof(*out));
    out->kind = p->codec_type == AVMEDIA_TYPE_VIDEO      ? XVP_VIDEO
                : p->codec_type == AVMEDIA_TYPE_AUDIO    ? XVP_AUDIO
                : p->codec_type == AVMEDIA_TYPE_SUBTITLE ? XVP_TEXT
                                                         : XVP_OTHER;
    out->format = (XvpFormat){
        .codec = p->codec_id == AV_CODEC_ID_NONE ? NULL : avcodec_get_name(p->codec_id),
        .config = p->extradata,
        .config_size = p->extradata ? p->extradata_size : 0,
        .bit_rate = p->bit_rate,
        .speakers = speakers(&p->ch_layout),
        .tag = p->codec_tag,
        .profile = p->profile,
        .level = p->level,
        .width = p->width,
        .height = p->height,
        .sample_rate = p->sample_rate,
        .channels = p->ch_layout.nb_channels,
        .block = p->block_align,
        .frame = p->frame_size,
        .coded_bits = p->bits_per_coded_sample,
        .raw_bits = p->bits_per_raw_sample,
    };
    out->language = text(s->metadata, "language");
    out->title = text(s->metadata, "title");
    out->start = units(s->start_time, s->time_base);
    out->length = units(s->duration, s->time_base);
    const int32_t *matrix = extra(p, AV_PKT_DATA_DISPLAYMATRIX, 9 * sizeof(int32_t));
    for (int i = 0; matrix && i < 4; i++)
        out->matrix[i] = matrix[i + i / 2]; // each line has a third number
    const int flags = s->disposition;
    out->flags =
        (flags & AV_DISPOSITION_DEFAULT ? XVP_DEFAULT : 0) |
        (flags & AV_DISPOSITION_FORCED ? XVP_FORCED : 0) |
        (flags & (AV_DISPOSITION_VISUAL_IMPAIRED | AV_DISPOSITION_DESCRIPTIONS) ? XVP_DESCRIPTION
                                                                                : 0) |
        (flags & AV_DISPOSITION_ATTACHED_PIC ? XVP_COVER : 0);
    const AVRational aspect = av_guess_sample_aspect_ratio(r->format, s, NULL);
    out->aspect[0] = aspect.num;
    out->aspect[1] = aspect.den;
    const AVRational rate = s->avg_frame_rate.num ? s->avg_frame_rate : s->r_frame_rate;
    out->rate[0] = rate.num;
    out->rate[1] = rate.den;
    out->tick[0] = s->time_base.num;
    out->tick[1] = s->time_base.den;
    colors(out->format.colors, p->color_primaries, p->color_trc, p->color_space,
           p->color_range == AVCOL_RANGE_JPEG);
    const AVDOVIDecoderConfigurationRecord *dolby =
        extra(p, AV_PKT_DATA_DOVI_CONF, sizeof(AVDOVIDecoderConfigurationRecord));
    if (dolby) {
        out->dolby[0] = dolby->dv_version_major;
        out->dolby[1] = dolby->dv_version_minor;
        out->dolby[2] = dolby->dv_profile;
        out->dolby[3] = dolby->dv_level;
        out->dolby[4] =
            dolby->rpu_present_flag << 2 | dolby->el_present_flag << 1 | dolby->bl_present_flag;
        out->dolby[5] = dolby->dv_bl_signal_compatibility_id;
    }
    return XVP_OK;
}

static int32_t reader_chapter(XvpReader *r, int32_t index, XvpChapter *out) {
    if (index < 0 || (unsigned)index >= r->format->nb_chapters)
        return XVP_UNSUPPORTED;
    const AVChapter *chapter = r->format->chapters[index];
    out->start = units(chapter->start, chapter->time_base);
    out->end = units(chapter->end, chapter->time_base);
    out->title = text(chapter->metadata, "title");
    return XVP_OK;
}

static int32_t reader_tag(XvpReader *r, int32_t track, XvpTag *tag) {
    if (track >= 0 && (unsigned)track >= r->format->nb_streams)
        return XVP_UNSUPPORTED;
    const AVDictionary *tags =
        track < 0 ? r->format->metadata : r->format->streams[track]->metadata;
    const AVDictionaryEntry *entry = av_dict_iterate(tags, tag->place);
    if (!entry)
        return XVP_END;
    tag->place = entry;
    tag->key = entry->key;
    tag->value = entry->value;
    return XVP_OK;
}

static int32_t reader_cover(XvpReader *r, int32_t track, const uint8_t **bytes, int32_t *size) {
    if (track < 0 || (unsigned)track >= r->format->nb_streams)
        return XVP_UNSUPPORTED;
    const AVPacket *cover = &r->format->streams[track]->attached_pic;
    if (!cover->data || cover->size <= 0 || cover->size > MAX_PACKET)
        return XVP_END;
    *bytes = cover->data;
    *size = cover->size;
    return XVP_OK;
}

static void reader_select(XvpReader *r, const uint8_t *wanted, int32_t count) {
    for (unsigned i = 0; i < r->format->nb_streams; i++) {
        const int is_wanted = i < (unsigned)count && wanted[i];
        r->format->streams[i]->discard = is_wanted ? AVDISCARD_DEFAULT : AVDISCARD_ALL;
    }
}

static uint32_t bits(const uint8_t *data, int at, int count) {
    uint32_t value = 0;
    for (; count > 0; count--, at++)
        value = value << 1 | (data[at >> 3] >> (7 - (at & 7)) & 1);
    return value;
}

// Whether a picture of RPZA leaves nothing as it was before.
static int is_whole(const uint8_t *data, int size) {
    for (int at = 4; at < size;) {
        const int code = data[at];
        const int count = (code & 31) + 1;
        if (code < 0x80)
            // A color. What follows it says whether the block has 4 or 16 of them.
            at += at + 2 < size && data[at + 2] >= 0x80 ? 8 : 32;
        else if (code >> 5 == 5)
            at += 3;
        else if (code >> 5 == 6)
            at += 5 + 4 * count;
        else
            return 0;
    }
    return 1;
}

// FFmpeg marks every picture of these codecs as one that needs no other, because its parsers do
// not look, and because files of RPZA say so. The pictures themselves know better.
static int stands_alone(enum AVCodecID codec, const uint8_t *data, int size) {
    if (size < 8)
        return 1;
    switch (codec) {
    case AV_CODEC_ID_H261:
        // Such a picture ends the freeze of the one before.
        return bits(data, 0, 20) != 0x10 || bits(data, 27, 1);
    case AV_CODEC_ID_H263:
        if (bits(data, 0, 22) != 0x20)
            return 1;
        if (bits(data, 35, 3) != 7)
            return !bits(data, 38, 1);
        // The second version has a longer header, with a part that can be left out.
        return !bits(data, bits(data, 38, 3) == 1 ? 59 : 41, 3);
    case AV_CODEC_ID_RPZA:
        return is_whole(data, size);
    default:
        return 1;
    }
}

// Puts the palette of a track behind the packet, so that it is there wherever decoding begins.
static int add_palette(XvpReader *r, AVPacket *p) {
    size_t size = 0;
    const uint8_t *news = av_packet_get_side_data(p, AV_PKT_DATA_PALETTE, &size);
    uint8_t **palette = &r->palettes[p->stream_index];
    if (news && size == AVPALETTE_SIZE) {
        if (!*palette)
            *palette = av_malloc(AVPALETTE_SIZE);
        if (!*palette)
            return AVERROR(ENOMEM);
        memcpy(*palette, news, AVPALETTE_SIZE);
    }
    if (!*palette)
        return 0;
    size = p->size;
    const int error = av_grow_packet(p, AVPALETTE_SIZE + sizeof(PALETTE));
    if (error < 0)
        return error;
    memcpy(p->data + size, *palette, AVPALETTE_SIZE);
    memcpy(p->data + size + AVPALETTE_SIZE, PALETTE, sizeof(PALETTE));
    return 0;
}

static int32_t reader_next(XvpReader *r, XvpPacket *out) {
    AVPacket *p = r->packet;
    av_packet_unref(p);
    const int error = av_read_frame(r->format, p);
    if (error == AVERROR(ENOMEM))
        return XVP_NO_MEMORY;
    if (error < 0 && has_failed(r))
        return XVP_NO_BYTES;
    if (error == AVERROR_EOF)
        return XVP_END;
    // A format reports a damaged packet and finds the next one by itself.
    if (error < 0 || !p->data || p->size <= 0 || p->size > MAX_PACKET || p->stream_index < 0 ||
        (unsigned)p->stream_index >= r->format->nb_streams || p->stream_index >= MAX_TRACKS)
        return XVP_DAMAGED;
    const AVStream *stream = r->format->streams[p->stream_index];
    const AVRational tick = stream->time_base;
    // The first one after a jump is where the index of the file says that decoding can begin.
    const uint64_t bit = UINT64_C(1) << p->stream_index;
    const int is_key =
        p->flags & AV_PKT_FLAG_KEY &&
        (!(r->begun & bit) || stands_alone(stream->codecpar->codec_id, p->data, p->size));
    r->begun |= bit;
    if (add_palette(r, p) < 0)
        return XVP_NO_MEMORY;
    *out = (XvpPacket){
        .bytes = p->data,
        .size = p->size,
        .track = p->stream_index,
        .present = units(p->pts, tick),
        .decode = units(p->dts, tick),
        .length = p->duration > 0 ? units(p->duration, tick) : 0,
        .is_key = is_key,
    };
    return XVP_OK;
}

static int32_t reader_seek(XvpReader *r, int32_t track, int64_t time) {
    if (track < 0 || (unsigned)track >= r->format->nb_streams)
        return XVP_UNSUPPORTED;
    av_packet_unref(r->packet);
    // A failure sticks here, although the bytes may come now.
    r->io->error = 0;
    r->io->eof_reached = 0;
    r->begun = 0;
    if (r->format->streams[track]->codecpar->codec_id == AV_CODEC_ID_RPZA)
        time = FFMAX(time - (int64_t)RUN_UP * XVP_UNITS_PER_SECOND, 0);
    const AVRational tick = r->format->streams[track]->time_base;
    const int64_t at = av_rescale_q_rnd(time, UNIT, tick, AV_ROUND_DOWN | AV_ROUND_PASS_MINMAX);
    int error = av_seek_frame(r->format, track, at, AVSEEK_FLAG_BACKWARD);
    // Files without an index refuse that. Any place nearby is better than none.
    if (error < 0 && !has_failed(r))
        error = avformat_seek_file(r->format, track, INT64_MIN, at, INT64_MAX, 0);
    if (error >= 0)
        return XVP_OK;
    return has_failed(r) ? XVP_NO_BYTES : XVP_UNSUPPORTED;
}

// The decoders.

static int32_t verdict(int error) {
    switch (error) {
    case AVERROR(EAGAIN):
        return XVP_AGAIN;
    case AVERROR_EOF:
        return XVP_END;
    case AVERROR(ENOMEM):
        return XVP_NO_MEMORY;
    case AVERROR(ENOSYS):
    case AVERROR_PATCHWELCOME:
    case AVERROR_DECODER_NOT_FOUND:
        return XVP_UNSUPPORTED;
    default:
        return error < 0 ? XVP_DAMAGED : XVP_OK;
    }
}

static void decoder_end(XvpDecoder *d) {
    if (!d)
        return;
    avcodec_free_context(&d->codec);
    av_packet_free(&d->packet);
    av_frame_free(&d->frame);
    sws_freeContext(d->scale);
    av_free(d);
}

static int describe(AVCodecParameters *p, const AVCodec *codec, const XvpFormat *format) {
    p->codec_type = codec->type;
    p->codec_id = codec->id;
    p->codec_tag = format->tag;
    p->bit_rate = format->bit_rate;
    p->bits_per_coded_sample = format->coded_bits;
    p->bits_per_raw_sample = format->raw_bits;
    p->profile = format->profile;
    p->level = format->level;
    if (format->config && format->config_size > 0) {
        p->extradata = av_mallocz(format->config_size + AV_INPUT_BUFFER_PADDING_SIZE);
        if (!p->extradata)
            return AVERROR(ENOMEM);
        memcpy(p->extradata, format->config, format->config_size);
        p->extradata_size = format->config_size;
    }
    if (codec->type == AVMEDIA_TYPE_VIDEO) {
        p->width = format->width;
        p->height = format->height;
        // Many codecs leave it to the file to say this.
        p->color_primaries = format->colors[0];
        p->color_trc = format->colors[1];
        p->color_space = format->colors[2];
        p->color_range = format->colors[3] ? AVCOL_RANGE_JPEG : AVCOL_RANGE_UNSPECIFIED;
        return 0;
    }
    p->sample_rate = format->sample_rate;
    p->block_align = format->block;
    p->frame_size = format->frame;
    if (format->speakers && av_popcount64(format->speakers) == format->channels)
        return av_channel_layout_from_mask(&p->ch_layout, format->speakers);
    p->ch_layout.order = AV_CHANNEL_ORDER_UNSPEC;
    p->ch_layout.nb_channels = format->channels;
    return 0;
}

static int32_t decoder_begin(const XvpFormat *format, int32_t threads, XvpDecoder **out) {
    const AVCodec *codec = find(format->codec);
    if (!codec || !decodes(format->codec) || format->config_size > MAX_CONFIG)
        return XVP_UNSUPPORTED;
    const int is_video = codec->type == AVMEDIA_TYPE_VIDEO;
    // Zeros say that only the packets know the size.
    if (is_video && (format->width || format->height) && !is_valid(format->width, format->height))
        return XVP_UNSUPPORTED;
    if (!is_video && (format->channels < 0 || format->channels > MAX_CHANNELS))
        return XVP_UNSUPPORTED;
    int error = AVERROR(ENOMEM);
    AVCodecParameters *p = avcodec_parameters_alloc();
    XvpDecoder *d = av_mallocz(sizeof(*d));
    if (!p || !d)
        goto fail;
    d->codec = avcodec_alloc_context3(codec);
    d->packet = av_packet_alloc();
    d->frame = av_frame_alloc();
    if (!d->codec || !d->packet || !d->frame)
        goto fail;
    error = describe(p, codec, format);
    if (error >= 0)
        error = avcodec_parameters_to_context(d->codec, p);
    if (error < 0)
        goto fail;
    d->codec->pkt_timebase = AV_TIME_BASE_Q;
    d->codec->thread_count = is_video ? av_clip(threads, 1, 8) : 1;
    // The file says how much of the start and the end is no part of the sound, and whoever
    // calls this cuts it away.
    d->codec->flags2 |= AV_CODEC_FLAG2_SKIP_MANUAL;
    // Pictures begin where the stream says, also if copying them is slower then.
    d->codec->flags |= AV_CODEC_FLAG_UNALIGNED;
    d->codec->skip_alpha = 1;
    limit(d->codec);
    error = avcodec_open2(d->codec, codec, NULL);
    if (error < 0)
        goto fail;
    avcodec_parameters_free(&p);
    *out = d;
    return XVP_OK;
fail:
    avcodec_parameters_free(&p);
    decoder_end(d);
    // A decoder that does not open has no next packet.
    return error == AVERROR(ENOMEM) ? XVP_NO_MEMORY : XVP_UNSUPPORTED;
}

static int32_t decoder_send(XvpDecoder *d, const uint8_t *bytes, int32_t size, int64_t time,
                            int32_t is_key) {
    if (!bytes) {
        const int error = avcodec_send_packet(d->codec, NULL);
        return error == AVERROR_EOF ? XVP_OK : verdict(error);
    }
    const uint8_t *palette = NULL;
    const int more = AVPALETTE_SIZE + sizeof(PALETTE);
    if (size > more && !memcmp(bytes + size - sizeof(PALETTE), PALETTE, sizeof(PALETTE))) {
        size -= more;
        palette = bytes + size;
    }
    if (size <= 0 || size > MAX_PACKET)
        return XVP_DAMAGED;
    // A decoder may read some bytes beyond the end, so it gets a copy that has them.
    int error = av_new_packet(d->packet, size);
    if (error < 0)
        return verdict(error);
    memcpy(d->packet->data, bytes, size);
    if (palette) {
        uint8_t *to = av_packet_new_side_data(d->packet, AV_PKT_DATA_PALETTE, AVPALETTE_SIZE);
        if (to)
            memcpy(to, palette, AVPALETTE_SIZE);
    }
    d->packet->pts = time;
    d->packet->flags = is_key ? AV_PKT_FLAG_KEY : 0;
    error = avcodec_send_packet(d->codec, d->packet);
    av_packet_unref(d->packet);
    return verdict(error);
}

static int32_t take(XvpDecoder *d) {
    // This lets go of the last frame.
    return verdict(avcodec_receive_frame(d->codec, d->frame));
}

// Which channels there are, in the order of their places. 0 if somebody made up places, and
// then they stay in their order.
static uint64_t sort(const AVChannelLayout *layout, uint8_t order[MAX_CHANNELS]) {
    for (int i = 0; i < layout->nb_channels; i++)
        order[i] = (uint8_t)i;
    if (layout->order != AV_CHANNEL_ORDER_CUSTOM)
        return speakers(layout);
    uint64_t mask = 0;
    for (int i = 0; i < layout->nb_channels; i++) {
        const int place = av_channel_layout_channel_from_index(layout, i);
        if (place < 0 || place > 63 || mask >> place & 1)
            return 0;
        mask |= UINT64_C(1) << place;
    }
    int count = 0;
    for (int place = 0; place < 64; place++)
        if (mask >> place & 1)
            order[count++] = (uint8_t)av_channel_layout_index_from_channel(layout, place);
    return mask;
}

static int is_short(enum AVSampleFormat format) {
    format = av_get_packed_sample_fmt(format);
    return format == AV_SAMPLE_FMT_U8 || format == AV_SAMPLE_FMT_S16;
}

static int32_t decoder_sound(XvpDecoder *d, XvpSound *out) {
    const int32_t result = take(d);
    if (result != XVP_OK)
        return result;
    const AVFrame *f = d->frame;
    if (d->codec->codec_type != AVMEDIA_TYPE_AUDIO || f->sample_rate <= 0 || f->nb_samples < 0 ||
        f->nb_samples > MAX_SAMPLES || f->ch_layout.nb_channels <= 0 ||
        f->ch_layout.nb_channels > MAX_CHANNELS) {
        av_frame_unref(d->frame);
        return XVP_DAMAGED;
    }
    *out = (XvpSound){
        .time = f->pts,
        .speakers = sort(&f->ch_layout, d->order),
        .rate = f->sample_rate,
        .channels = f->ch_layout.nb_channels,
        .length = f->nb_samples,
        .is_float = !is_short(f->format),
    };
    return XVP_OK;
}

// Goes through one channel after the other, because most decoders have them apart.
#define WEAVE(From, To, formula)                                                                   \
    for (int c = 0; c < channels; c++) {                                                           \
        const From *from = is_planar ? (const From *)f->extended_data[d->order[c]]                 \
                                     : (const From *)f->extended_data[0] + d->order[c];            \
        for (int i = 0; i < f->nb_samples; i++) {                                                  \
            const From in = from[(size_t)i * step];                                                \
            const To out = (To)(formula);                                                          \
            memcpy(to + ((size_t)i * channels + c) * sizeof(To), &out, sizeof(To));                \
        }                                                                                          \
    }                                                                                              \
    break

static int32_t decoder_samples(XvpDecoder *d, uint8_t *to, int64_t size) {
    const AVFrame *f = d->frame;
    const int channels = f->ch_layout.nb_channels;
    const int is_planar = av_sample_fmt_is_planar(f->format);
    const int step = is_planar ? 1 : channels;
    if (!f->extended_data || channels <= 0 || channels > MAX_CHANNELS ||
        size != (int64_t)f->nb_samples * channels * (is_short(f->format) ? 2 : 4))
        return XVP_DAMAGED;
    switch (av_get_packed_sample_fmt(f->format)) {
    case AV_SAMPLE_FMT_U8:
        WEAVE(uint8_t, int16_t, (in - 128) * 256);
    case AV_SAMPLE_FMT_S16:
        WEAVE(int16_t, int16_t, in);
    case AV_SAMPLE_FMT_S32:
        WEAVE(int32_t, float, in * (1.f / 2147483648.f));
    case AV_SAMPLE_FMT_FLT:
        WEAVE(float, float, in);
    case AV_SAMPLE_FMT_DBL:
        WEAVE(double, float, in);
    case AV_SAMPLE_FMT_S64:
        WEAVE(int64_t, float, in * (1.f / 9223372036854775808.f));
    default:
        return XVP_UNSUPPORTED;
    }
    av_frame_unref(d->frame);
    return XVP_OK;
}

// The formats with a J mean the full range, and are the same as the others apart from that.
static enum AVPixelFormat plain(enum AVPixelFormat format) {
    switch (format) {
    case AV_PIX_FMT_YUVJ420P:
        return AV_PIX_FMT_YUV420P;
    case AV_PIX_FMT_YUVJ422P:
        return AV_PIX_FMT_YUV422P;
    case AV_PIX_FMT_YUVJ444P:
        return AV_PIX_FMT_YUV444P;
    case AV_PIX_FMT_YUVJ440P:
        return AV_PIX_FMT_YUV440P;
    case AV_PIX_FMT_YUVJ411P:
        return AV_PIX_FMT_YUV411P;
    default:
        return format;
    }
}

// What the colors mean once the picture has the one format that everybody gets.
static void meaning(const AVFrame *f, int32_t to[4]) {
    const AVPixFmtDescriptor *about = av_pix_fmt_desc_get(f->format);
    int is_full = f->color_range == AVCOL_RANGE_JPEG || plain(f->format) != f->format;
    enum AVColorSpace matrix = f->colorspace;
    if (about && about->flags & (AV_PIX_FMT_FLAG_RGB | AV_PIX_FMT_FLAG_PAL)) {
        is_full = 0;
        matrix = f->height < 720 ? AVCOL_SPC_SMPTE170M : AVCOL_SPC_BT709;
    } else if (about && about->nb_components < 3) {
        // swscale takes gray as it is and never asks for the range.
        is_full = 1;
    }
    colors(to, f->color_primaries, f->color_trc, matrix, is_full);
}

static int32_t decoder_picture(XvpDecoder *d, XvpPicture *out) {
    const int32_t result = take(d);
    if (result != XVP_OK)
        return result;
    const AVFrame *f = d->frame;
    const AVPixFmtDescriptor *about = av_pix_fmt_desc_get(f->format);
    const int is_usable = d->codec->codec_type == AVMEDIA_TYPE_VIDEO && about &&
                          !(about->flags & AV_PIX_FMT_FLAG_HWACCEL) &&
                          (f->format == AV_PIX_FMT_YUV420P || sws_isSupportedInput(f->format));
    if (!is_usable || !is_valid(f->width, f->height)) {
        av_frame_unref(d->frame);
        return is_usable ? XVP_DAMAGED : XVP_UNSUPPORTED;
    }
    *out = (XvpPicture){
        .time = f->pts == AV_NOPTS_VALUE ? f->best_effort_timestamp : f->pts,
        .width = f->width,
        .height = f->height,
        .aspect = {f->sample_aspect_ratio.num, f->sample_aspect_ratio.den},
    };
    meaning(f, out->colors);
    return XVP_OK;
}

static const int *table(int32_t matrix) {
    switch (matrix) {
    case AVCOL_SPC_BT709:
        return sws_getCoefficients(SWS_CS_ITU709);
    case AVCOL_SPC_BT2020_NCL:
    case AVCOL_SPC_BT2020_CL:
        return sws_getCoefficients(SWS_CS_BT2020);
    case AVCOL_SPC_FCC:
        return sws_getCoefficients(SWS_CS_FCC);
    case AVCOL_SPC_SMPTE240M:
        return sws_getCoefficients(SWS_CS_SMPTE240M);
    default:
        return sws_getCoefficients(SWS_CS_DEFAULT);
    }
}

static int32_t decoder_planes(XvpDecoder *d, uint8_t *const to[3], const int32_t strides[3]) {
    const AVFrame *f = d->frame;
    const int width = f->width, height = f->height;
    if (!f->data[0] || !is_valid(width, height))
        return XVP_DAMAGED;
    for (int i = 0; i < 3; i++)
        if (!to[i] || strides[i] < (i ? (width + 1) / 2 : width))
            return XVP_UNSUPPORTED;
    int32_t result = XVP_OK;
    if (plain(f->format) == AV_PIX_FMT_YUV420P) {
        for (int i = 0; i < 3; i++)
            av_image_copy_plane(to[i], strides[i], f->data[i], f->linesize[i],
                                i ? (width + 1) / 2 : width, i ? (height + 1) / 2 : height);
    } else {
        d->scale = sws_getCachedContext(d->scale, width, height, plain(f->format), width, height,
                                        AV_PIX_FMT_YUV420P, SWS_BILINEAR, NULL, NULL, NULL);
        int32_t colors[4];
        meaning(f, colors);
        // Only the size of the colors changes, and not what they mean.
        const int *same = table(colors[2]);
        if (!d->scale)
            result = XVP_NO_MEMORY;
        else if (sws_setColorspaceDetails(d->scale, same, colors[3], same, colors[3], 0, 1 << 16,
                                          1 << 16) < 0 ||
                 sws_scale(d->scale, (const uint8_t *const *)f->data, f->linesize, 0, height, to,
                           strides) != height)
            result = XVP_DAMAGED;
    }
    av_frame_unref(d->frame);
    return result;
}

static void decoder_forget(XvpDecoder *d) {
    av_frame_unref(d->frame);
    avcodec_flush_buffers(d->codec);
}

const XvpFfmpeg *xvp_ffmpeg(uint32_t version) {
    static const XvpFfmpeg TABLE = {
        .version = version_name,
        .decodes = decodes,
        .reads = reads,
        .open = reader_open,
        .track = reader_track,
        .chapter = reader_chapter,
        .tag = reader_tag,
        .cover = reader_cover,
        .select = reader_select,
        .next = reader_next,
        .seek = reader_seek,
        .close = reader_close,
        .begin = decoder_begin,
        .send = decoder_send,
        .sound = decoder_sound,
        .samples = decoder_samples,
        .picture = decoder_picture,
        .planes = decoder_planes,
        .forget = decoder_forget,
        .end = decoder_end,
    };
    if (version != XVP_FFMPEG_VERSION)
        return NULL;
    // The logger would print names and text out of the file.
    av_log_set_level(AV_LOG_QUIET);
    av_max_alloc(MAX_MEMORY);
    return &TABLE;
}
