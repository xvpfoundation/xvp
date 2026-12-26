// SPDX-License-Identifier: LGPL-2.1-or-later
// Reads AV2 in IVF, which the AV2 tools write. FFmpeg's own IVF reader finds
// key pictures with the codec's parser. It has none for AV2, so it could not
// seek. It also counts packets as pictures, and an AV2 packet can show several.
#include "libavformat/avio_internal.h"
#include "libavformat/demux.h"
#include "libavformat/internal.h"
#include "libavutil/intreadwrite.h"

enum { HEADER = 32, PACKET = 12, MAX_PACKET = 64 * 1024 * 1024, MAX_SCAN = 1 << 16 };

static int ivf_probe(const AVProbeData *p) {
    return p->buf_size >= HEADER && AV_RL32(p->buf) == MKTAG('D', 'K', 'I', 'F') &&
                   AV_RL32(p->buf + 8) == MKTAG('A', 'V', '0', '2')
               ? AVPROBE_SCORE_MAX
               : 0;
}

// Step over the packets to the last time, and assume the last packet lasts as
// long as the one before it. Give up on a file with more packets than a feature
// film. The header's count then has to do.
static int64_t measure(AVIOContext *pb) {
    const int64_t size = avio_size(pb), start = avio_tell(pb);
    int64_t at = start, last = -1, before = -1;
    int count = 0;
    while (size > 0 && at + PACKET <= size && count++ < MAX_SCAN) {
        if (avio_seek(pb, at, SEEK_SET) < 0)
            break;
        const uint32_t length = avio_rl32(pb);
        const int64_t pts = avio_rl64(pb);
        if (length > MAX_PACKET || pts < 0 || at + PACKET + length > size)
            break;
        if (pts > last) {
            before = last;
            last = pts;
        }
        at += PACKET + length;
    }
    if (avio_seek(pb, start, SEEK_SET) < 0 || last < 0 || count > MAX_SCAN)
        return 0;
    return last + (before < 0 ? 1 : last - before);
}

static int ivf_header(AVFormatContext *s) {
    uint8_t head[HEADER];
    const int ret = ffio_read_size(s->pb, head, sizeof(head));
    if (ret < 0)
        return ret;
    AVStream *st = avformat_new_stream(s, NULL);
    if (!st)
        return AVERROR(ENOMEM);
    const uint32_t den = AV_RL32(head + 16), num = AV_RL32(head + 20);
    if (!den || !num || den > INT_MAX || num > INT_MAX)
        return AVERROR_INVALIDDATA;
    st->codecpar->codec_type = AVMEDIA_TYPE_VIDEO;
    st->codecpar->codec_tag = AV_RL32(head + 8);
    st->codecpar->width = AV_RL16(head + 12);
    st->codecpar->height = AV_RL16(head + 14);
    // The encoder counts time in pictures, whatever the packets hold.
    st->avg_frame_rate = st->r_frame_rate = av_make_q(den, num);
    avpriv_set_pts_info(st, 64, num, den);
    st->start_time = 0;
    st->duration = measure(s->pb);
    if (st->duration <= 0)
        st->duration = AV_RL32(head + 24);
    return 0;
}

// A picture that decoding can start from comes with its sequence header. Each
// OBU starts with its size, which counts the header byte that holds its type.
static int starts(const uint8_t *data, int size) {
    int sequence = 0;
    while (size > 0) {
        uint32_t length = 0;
        int bytes = 0;
        do {
            if (bytes == size || bytes == 4)
                return 0;
            length |= (uint32_t)(data[bytes] & 0x7f) << 7 * bytes;
        } while (data[bytes++] & 0x80);
        if (!length || length > size - bytes)
            return 0;
        const int type = data[bytes] >> 2 & 0x1f;
        if (type == 1)
            sequence = 1;
        else if (type == 4 || type == 5)
            return sequence;
        data += bytes + length;
        size -= bytes + length;
    }
    return 0;
}

static int ivf_packet(AVFormatContext *s, AVPacket *pkt) {
    const int64_t at = avio_tell(s->pb);
    const uint32_t size = avio_rl32(s->pb);
    const int64_t pts = avio_rl64(s->pb);
    if (avio_feof(s->pb))
        return AVERROR_EOF;
    if (size > MAX_PACKET)
        return AVERROR_INVALIDDATA;
    const int ret = av_get_packet(s->pb, pkt, size);
    if (ret < 0)
        return ret;
    if (starts(pkt->data, pkt->size))
        pkt->flags |= AV_PKT_FLAG_KEY;
    pkt->stream_index = 0;
    pkt->pts = pts;
    pkt->pos = at;
    return ret;
}

const FFInputFormat xvp_ivf_demuxer = {
    .p.name = "ivf",
    .p.flags = AVFMT_GENERIC_INDEX,
    .read_probe = ivf_probe,
    .read_header = ivf_header,
    .read_packet = ivf_packet,
};
