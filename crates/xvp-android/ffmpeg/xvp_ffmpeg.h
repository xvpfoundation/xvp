// FFmpeg as a table of functions, for a library that loads this one while it runs.
//
// One function is exported. It gives out the table if both sides mean the same one, so a
// library that does not fit is never used. Nothing here knows Java or Android.
//
// Whoever calls these functions uses a reader or a decoder on one thread at a time. Every
// pointer that comes out of one is good until the next call with it, except where a comment
// says something else.
#ifndef XVP_FFMPEG_H
#define XVP_FFMPEG_H

#include <stdint.h>

// Changes with every change of this file.
#define XVP_FFMPEG_VERSION 1

// All times are whole numbers of this unit, which every clock of a file divides evenly.
#define XVP_UNITS_PER_SECOND 705600000
// A time that nobody knows.
#define XVP_NO_TIME INT64_MIN

// What a function returns.
enum {
    XVP_OK = 0,
    // Nothing follows.
    XVP_END = 1,
    // A decoder needs another packet first.
    XVP_AGAIN = 2,
    // Some data is damaged. The next call goes on behind it.
    XVP_DAMAGED = -1,
    // This is nothing that FFmpeg knows, or that this library lets through.
    XVP_UNSUPPORTED = -2,
    // The bytes did not come.
    XVP_NO_BYTES = -3,
    XVP_NO_MEMORY = -4,
};

enum { XVP_VIDEO, XVP_AUDIO, XVP_TEXT, XVP_OTHER };

// What an author says about a track.
enum {
    XVP_DEFAULT = 1,
    XVP_FORCED = 2,
    // Sound that describes the pictures.
    XVP_DESCRIPTION = 4,
    // One picture that stands for the whole file.
    XVP_COVER = 8,
};

// Where the bytes of a file come from. The functions are called on the thread that uses the
// reader, during a call of it.
typedef struct {
    void *owner;
    // Puts up to `size` bytes there and returns how many. 0 at the end, negative on failure.
    int32_t (*read)(void *owner, uint8_t *bytes, int32_t size);
    // The next bytes come from there. Negative on failure.
    int32_t (*seek)(void *owner, int64_t position);
    // The size of the file, or -1 if nobody knows it.
    int64_t size;
} XvpBytes;

// What a decoder has to know about a track. Zeros stand for what nobody knows.
typedef struct {
    // The name of the codec. It stays there as long as this library does. Null if FFmpeg
    // does not know the codec.
    const char *codec;
    // What the file has for the decoder. It stays there as long as the reader does.
    const uint8_t *config;
    int64_t bit_rate;
    // One bit for each channel, by its place, in the order of a WAV file.
    uint64_t speakers;
    int32_t config_size;
    // The name of the codec in the file, with the first letter in the lowest byte.
    uint32_t tag;
    // -99 if nobody knows them.
    int32_t profile, level;
    int32_t width, height;
    int32_t sample_rate, channels;
    // How many bytes belong together, and how many samples of each channel are in a packet.
    int32_t block, frame;
    // The bits of a sample in the file, and of one that comes out.
    int32_t coded_bits, raw_bits;
    // Primaries, transfer and matrix by the numbers of H.273, and 1 for the full range.
    int32_t colors[4];
} XvpFormat;

typedef struct {
    XvpFormat format;
    // These stay there as long as the reader does. Null if the file does not say it.
    const char *language, *title;
    int64_t start, length;
    int32_t kind, flags;
    // How the picture gets upright: the numbers a, b, c and d of a display matrix, as in a movie
    // header. All are 0 if the file does not say it.
    int32_t matrix[4];
    // The shape of a pixel.
    int32_t aspect[2];
    // Pictures in so many seconds.
    int32_t rate[2];
    // How long one tick of the clock is, as a fraction of a second.
    int32_t tick[2];
    // The major and the minor version, profile, level, which layers there are, and what else
    // can show it. All zeros if this is no Dolby Vision.
    int32_t dolby[6];
} XvpTrack;

typedef struct {
    // The name of the format. It stays there as long as this library does.
    const char *format;
    int64_t start, length;
    int32_t tracks, chapters;
} XvpFile;

typedef struct {
    int64_t start, end;
    const char *title;
} XvpChapter;

typedef struct {
    // Whoever asks for the next one gives this back. Null for the first one.
    const void *place;
    const char *key, *value;
} XvpTag;

typedef struct {
    const uint8_t *bytes;
    int64_t present, decode, length;
    int32_t size, track, is_key;
} XvpPacket;

// How decoded sound looks.
typedef struct {
    // The time that came with the packet, or XVP_NO_TIME for more sound of the same packet.
    int64_t time;
    uint64_t speakers;
    int32_t rate, channels;
    // Samples of each channel.
    int32_t length;
    // Whether they are numbers of 32 bits with a point, or whole ones of 16 bits.
    int32_t is_float;
} XvpSound;

// How a decoded picture looks.
typedef struct {
    int64_t time;
    // The part of it that is shown.
    int32_t width, height;
    int32_t aspect[2];
    int32_t colors[4];
} XvpPicture;

typedef struct XvpReader XvpReader;
typedef struct XvpDecoder XvpDecoder;

typedef struct {
    // The version of FFmpeg.
    const char *(*version)(void);
    // Whether there is a decoder for a codec: 1 for pictures, 2 for sound, or 0.
    int32_t (*decodes)(const char *codec);
    // Whether there is a reader for a format, by the name that FFmpeg has for it.
    int32_t (*reads)(const char *format);

    // Finds out what is in a file. `bytes` is copied, and its owner has to outlive the reader.
    int32_t (*open)(const XvpBytes *bytes, XvpReader **reader, XvpFile *file);
    int32_t (*track)(XvpReader *reader, int32_t index, XvpTrack *track);
    int32_t (*chapter)(XvpReader *reader, int32_t index, XvpChapter *chapter);
    // The next tag of the file, or of one of its tracks. XVP_END after the last one.
    int32_t (*tag)(XvpReader *reader, int32_t track, XvpTag *tag);
    // A packet that belongs to a cover.
    int32_t (*cover)(XvpReader *reader, int32_t track, const uint8_t **bytes, int32_t *size);
    // Which tracks are worth reading, one byte for each.
    void (*select)(XvpReader *reader, const uint8_t *wanted, int32_t count);
    int32_t (*next)(XvpReader *reader, XvpPacket *packet);
    // Goes to a time of a track or to a place before it, as well as the file allows it.
    int32_t (*seek)(XvpReader *reader, int32_t track, int64_t time);
    void (*close)(XvpReader *reader);

    // Pictures are decoded on up to `threads` threads.
    int32_t (*begin)(const XvpFormat *format, int32_t threads, XvpDecoder **decoder);
    // Null instead of bytes says that no packet follows. After that, only `forget` helps.
    // XVP_AGAIN if somebody has to take what is there before.
    int32_t (*send)(XvpDecoder *decoder, const uint8_t *bytes, int32_t size, int64_t time,
                    int32_t is_key);
    // The next sound, and then its samples, one of each channel after the other.
    int32_t (*sound)(XvpDecoder *decoder, XvpSound *sound);
    int32_t (*samples)(XvpDecoder *decoder, uint8_t *to, int64_t size);
    // The next picture, and then its three planes with samples of 8 bits. Two pixels share
    // their color in each direction.
    int32_t (*picture)(XvpDecoder *decoder, XvpPicture *picture);
    int32_t (*planes)(XvpDecoder *decoder, uint8_t *const to[3], const int32_t strides[3]);
    // Begins again with the next packet.
    void (*forget)(XvpDecoder *decoder);
    void (*end)(XvpDecoder *decoder);
} XvpFfmpeg;

// The other side has the same structures in another language. These numbers are there as well,
// so nobody can change one side alone.
_Static_assert(sizeof(void *) == 8, "there are only targets with 64 bits");
_Static_assert(sizeof(XvpBytes) == 32, "XvpBytes");
_Static_assert(sizeof(XvpFormat) == 96, "XvpFormat");
_Static_assert(sizeof(XvpTrack) == 200, "XvpTrack");
_Static_assert(sizeof(XvpFile) == 32, "XvpFile");
_Static_assert(sizeof(XvpChapter) == 24, "XvpChapter");
_Static_assert(sizeof(XvpTag) == 24, "XvpTag");
_Static_assert(sizeof(XvpPacket) == 48, "XvpPacket");
_Static_assert(sizeof(XvpSound) == 32, "XvpSound");
_Static_assert(sizeof(XvpPicture) == 40, "XvpPicture");
_Static_assert(sizeof(XvpFfmpeg) == 20 * 8, "XvpFfmpeg");

// The table with exactly this version, or null.
__attribute__((visibility("default"))) const XvpFfmpeg *xvp_ffmpeg(uint32_t version);

#endif
