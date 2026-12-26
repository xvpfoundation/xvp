// One process, one media engine, one local file. No platform window or audio.
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define REQUIRE(test)                                                                              \
    do {                                                                                           \
        if (!(test)) {                                                                             \
            fprintf(stderr, "Failed %s\n", #test);                                                 \
            exit(1);                                                                               \
        }                                                                                          \
    } while (0)
enum { width = 480, height = 270, samples = 5 + 12 * 6 };
typedef struct {
    int y[samples];
    double captured;
} StampGrid;

static double now(void) { return (double)clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }

// Average a 5x5 square at each of the five timecode cells and on a separate
// grid below them. The grid prevents a black startup surface passing stamp 0.
static StampGrid sample(const uint8_t *base, size_t stride, bool bgr, bool limited) {
    StampGrid p = {0};
    REQUIRE(base && stride >= (bgr ? 4 : 1) * width);
    for (int i = 0; i < samples; i++) {
        int x = i < 5 ? 12 + i * 24 : 20 + (i - 5) % 12 * 40;
        int y = i < 5 ? 13 : 54 + (i - 5) / 12 * 36;
        int sum = 0;
        for (int row = y - 2; row <= y + 2; row++) {
            for (int col = x - 2; col <= x + 2; col++) {
                const uint8_t *at = base + row * stride + col * (bgr ? 4 : 1);
                int v = bgr ? (19 * at[0] + 183 * at[1] + 54 * at[2] + 128) / 256 : *at;
                if (limited)
                    v = v < 16 ? 0 : v > 235 ? 255 : ((v - 16) * 255 + 109) / 219;
                sum += v;
            }
        }
        p.y[i] = (sum + 12) / 25;
    }
    p.captured = now();
    return p;
}

#if defined(XVP)
#include <CoreMedia/CoreMedia.h>
#include <CoreVideo/CoreVideo.h>
#include "XVPBridge.h"
static uint64_t worker;
static void setup(void) {}
static StampGrid read_picture(const char *url, int ms, double deadline) {
    if (ms == 0) {
        worker = xvp_apple_v1_start(url, 0, "{\"hardware\":false}");
        REQUIRE(worker);
    } else {
        REQUIRE(xvp_apple_v1_seek(worker, ms / 1000.) != 0);
    }
    for (;;) {
        REQUIRE(now() < deadline);
        XVPOutput event = xvp_apple_v1_poll(worker);
        if (event.link)
            xvp_apple_v1_free_link(event.link);
        if (event.kind == XVPOutputKindPending) {
            usleep(500);
            continue;
        }
        if (event.kind == XVPOutputKindMetadata)
            continue;
        REQUIRE(event.kind == XVPOutputKindVideo && event.code == 1 && event.sample);
        CVPixelBufferRef image = CMSampleBufferGetImageBuffer(event.sample);
        REQUIRE(image && CVPixelBufferGetWidth(image) == width &&
                CVPixelBufferGetHeight(image) == height);
        OSType type = CVPixelBufferGetPixelFormatType(image);
        REQUIRE(type == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange ||
                type == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
        REQUIRE(!CVPixelBufferLockBaseAddress(image, kCVPixelBufferLock_ReadOnly));
        StampGrid p = sample(CVPixelBufferGetBaseAddressOfPlane(image, 0),
                             CVPixelBufferGetBytesPerRowOfPlane(image, 0), false,
                             type == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
        CVPixelBufferUnlockBaseAddress(image, kCVPixelBufferLock_ReadOnly);
        CFRelease(event.sample);
        return p;
    }
}
static void finish(void) {
    xvp_apple_v1_stop(worker);
    double deadline = now() + 2000;
    while (!xvp_apple_v1_finished(worker)) {
        REQUIRE(now() < deadline);
        usleep(1000);
    }
}

#elif defined(VLC)
#include <pthread.h>
#include <vlc/vlc.h>
static libvlc_instance_t *vlc;
static libvlc_media_player_t *player;
static pthread_mutex_t writing = PTHREAD_MUTEX_INITIALIZER, reading = PTHREAD_MUTEX_INITIALIZER;
// VLC can write into padding beyond the last visible scanline.
static _Alignas(64) uint8_t pixels[(height + 31) / 32 * 32][width * 4];
static StampGrid picture;
static double lock_started;
static bool ready = true;
static unsigned extra;
typedef struct {
    double start, submitted, first_excluded, accepted;
    unsigned between, stale, overlapping;
} Callbacks;
static Callbacks callbacks;

static void diagnostics(Callbacks c) {
    printf(",\"callbacks\":{\"submittedMs\":%.3f,\"between\":%u,\"stale\":%u,\"overlapping\":%u",
           c.submitted - c.start, c.between, c.stale, c.overlapping);
    if (c.first_excluded)
        printf(",\"firstExcludedMs\":%.3f", c.first_excluded - c.start);
    if (c.accepted)
        printf(",\"acceptedLockMs\":%.3f", c.accepted - c.start);
    putchar('}');
}
static void *lock_picture(void *opaque, void **planes) {
    (void)opaque;
    double entered = now();
    pthread_mutex_lock(&writing);
    lock_started = entered;
    *planes = pixels;
    return pixels;
}
static void unlock_picture(void *opaque, void *token, void *const *planes) {
    (void)opaque;
    (void)token;
    StampGrid p = sample(planes[0], width * 4, true, false);
    pthread_mutex_lock(&reading);
    // An unlock can arrive after a seek for a surface acquired before it.
    // Also exclude locks during the call, whose request origin is ambiguous.
    // Always use the first eligible picture, regardless of its content.
    if (ready) {
        extra++;
    } else if (!callbacks.submitted || lock_started <= callbacks.submitted) {
        if (lock_started < callbacks.start)
            callbacks.stale++;
        else
            callbacks.overlapping++;
        if (!callbacks.first_excluded)
            callbacks.first_excluded = now();
    } else {
        callbacks.accepted = lock_started;
        picture = p;
        ready = true;
    }
    pthread_mutex_unlock(&reading);
    pthread_mutex_unlock(&writing);
}
static void setup(void) {
    const char *args[] = {
        "--ignore-config",
        "--no-plugins-cache",
        "--no-media-library",
        "--intf=dummy",
        "--no-interact",
        "--no-metadata-network-access",
        "--no-audio",
        "--aout=dummy",
        "--no-sub-autodetect-file",
        "--no-spu",
        "--no-video-title-show",
        "--no-osd",
        "--avcodec-hw=none",
        "--codec=dav1d,avcodec,none",
        "--no-input-fast-seek",
        "--vout=vmem",
        "--quiet",
    };
    vlc = libvlc_new(sizeof args / sizeof args[0], args);
    REQUIRE(vlc);
    player = libvlc_media_player_new(vlc);
    REQUIRE(player);
    libvlc_video_set_callbacks(player, lock_picture, unlock_picture, NULL, NULL);
    libvlc_video_set_format(player, "RV32", width, height, width * 4);
    printf("version %s\n", libvlc_get_version());
}
static StampGrid read_picture(const char *path, int ms, double deadline) {
    pthread_mutex_lock(&reading);
    callbacks = (Callbacks){.start = deadline - 4000, .between = extra};
    extra = 0;
    ready = false;
    pthread_mutex_unlock(&reading);
    if (ms == 0) {
        libvlc_media_t *m = libvlc_media_new_path(vlc, path);
        REQUIRE(m);
        libvlc_media_player_set_media(player, m);
        libvlc_media_release(m);
        REQUIRE(!libvlc_media_player_play(player));
    } else {
        REQUIRE(libvlc_media_player_is_seekable(player));
        libvlc_media_player_set_time(player, ms);
    }
    // Never hold the callback mutex across LibVLC calls.
    pthread_mutex_lock(&reading);
    callbacks.submitted = now();
    pthread_mutex_unlock(&reading);
    bool requested = false;
    for (;;) {
        libvlc_state_t state = libvlc_media_player_get_state(player);
        REQUIRE(state != libvlc_Error && state != libvlc_Ended);
        pthread_mutex_lock(&reading);
        bool have_picture = ready;
        StampGrid p = picture;
        Callbacks stats = callbacks;
        pthread_mutex_unlock(&reading);
        if (have_picture && state == libvlc_Paused)
            return p;
        if (have_picture && ms == 0 && state == libvlc_Playing && !requested) {
            libvlc_media_player_set_pause(player, 1);
            requested = true;
        }
        if (now() >= deadline) {
            printf("{\"targetMs\":%d,\"timedOut\":true", ms);
            diagnostics(stats);
            puts("}");
            fprintf(stderr, "Timed out at %d ms (state %d, picture %d)\n", ms, state, have_picture);
            exit(1);
        }
        usleep(500);
    }
}
static void finish(void) {
    libvlc_media_player_stop(player);
    libvlc_media_player_release(player);
    libvlc_release(vlc);
}

#elif defined(MPV)
// IINA ships the library without development headers. ABI declarations for
// the public client.h API at https://github.com/mpv-player/mpv/tree/v0.41.0/include/mpv
typedef struct mpv_handle mpv_handle;
typedef struct mpv_node mpv_node;
typedef struct {
    int num;
    mpv_node *values;
    char **keys;
} mpv_node_list;
typedef struct {
    void *data;
    size_t size;
} mpv_byte_array;
struct mpv_node {
    union {
        char *string;
        int64_t integer;
        mpv_node_list *list;
        mpv_byte_array *bytes;
    } u;
    int format;
};
typedef struct {
    int event_id, error;
    uint64_t reply_userdata;
    void *data;
} mpv_event;
extern mpv_handle *mpv_create(void);
extern int mpv_initialize(mpv_handle *);
extern int mpv_set_option_string(mpv_handle *, const char *, const char *);
extern int mpv_command(mpv_handle *, const char **);
extern int mpv_command_ret(mpv_handle *, const char **, mpv_node *);
extern mpv_event *mpv_wait_event(mpv_handle *, double);
extern char *mpv_get_property_string(mpv_handle *, const char *);
extern void mpv_free_node_contents(mpv_node *);
extern void mpv_free(void *);
extern void mpv_terminate_destroy(mpv_handle *);
static mpv_handle *mpv;
static void setup(void) {
    mpv = mpv_create();
    REQUIRE(mpv);
    const char *opts[][2] = {
        {"config", "no"},
        {"load-scripts", "no"},
        {"scripts", ""},
        {"ytdl", "no"},
        {"osc", "no"},
        {"terminal", "no"},
        {"input-default-bindings", "no"},
        {"sub-auto", "no"},
        {"audio-file-auto", "no"},
        {"resume-playback", "no"},
        {"vo", "null"},
        {"ao", "null"},
        {"audio", "no"},
        {"hwdec", "no"},
        {"pause", "yes"},
    };
    for (size_t i = 0; i < sizeof opts / sizeof opts[0]; i++)
        REQUIRE(mpv_set_option_string(mpv, opts[i][0], opts[i][1]) >= 0);
    REQUIRE(!mpv_initialize(mpv));
    char *version = mpv_get_property_string(mpv, "mpv-version");
    REQUIRE(version);
    printf("version %s\n", version);
    mpv_free(version);
}
static mpv_node field(mpv_node map, const char *key, int format) {
    REQUIRE(map.format == 8 && map.u.list);
    for (int i = 0; i < map.u.list->num; i++) {
        if (!strcmp(map.u.list->keys[i], key)) {
            mpv_node value = map.u.list->values[i];
            REQUIRE(value.format == format);
            return value;
        }
    }
    fprintf(stderr, "Missing %s\n", key);
    exit(1);
}
static StampGrid read_picture(const char *path, int ms, double deadline) {
    if (ms == 0) {
        REQUIRE(mpv_command(mpv, (const char *[]){"loadfile", path, NULL}) >= 0);
    } else {
        char position[32];
        snprintf(position, sizeof position, "%.3f", ms / 1000.);
        REQUIRE(mpv_command(mpv, (const char *[]){"seek", position, "absolute+exact", NULL}) >= 0);
    }
    for (;;) {
        REQUIRE(now() < deadline);
        int event = mpv_wait_event(mpv, 0.1)->event_id;
        REQUIRE(event != 1 && event != 7 && event != 24);
        if (event == 21)
            break; // MPV_EVENT_PLAYBACK_RESTART
    }
    char *paused = mpv_get_property_string(mpv, "pause");
    REQUIRE(paused && !strcmp(paused, "yes"));
    mpv_free(paused);
    mpv_node result;
    REQUIRE(mpv_command_ret(mpv, (const char *[]){"screenshot-raw", "video", "bgr0", NULL},
                            &result) >= 0);
    REQUIRE(field(result, "w", 4).u.integer == width && field(result, "h", 4).u.integer == height);
    REQUIRE(!strcmp(field(result, "format", 1).u.string, "bgr0"));
    int64_t stride = field(result, "stride", 4).u.integer;
    mpv_byte_array *image = field(result, "data", 9).u.bytes;
    REQUIRE(image && stride >= width * 4 && (uint64_t)stride <= image->size / height);
    StampGrid p = sample(image->data, stride, true, false);
    mpv_free_node_contents(&result);
    return p;
}
static void finish(void) { mpv_terminate_destroy(mpv); }
#endif

int main(int argc, char **argv) {
    REQUIRE(argc == 7);
    int settle_ms = atoi(argv[2]);
    REQUIRE(settle_ms >= 0 && settle_ms <= 500);
    setvbuf(stdout, NULL, _IOLBF, 0);
    setup();
    for (int i = 3; i < argc; i++) {
        int ms = atoi(argv[i]);
        if (ms && settle_ms)
            usleep(settle_ms * 1000);
        double start = now();
        StampGrid p = read_picture(argv[1], ms, start + 4000);
        double elapsed = p.captured - start;
        printf("{\"targetMs\":%d,\"elapsedMs\":%.3f,\"pixels\":[", ms, elapsed);
        for (int j = 0; j < samples; j++)
            printf("%s%d", j ? "," : "", p.y[j]);
        putchar(']');
#if defined(VLC)
        // The selected callback is immutable once published.
        diagnostics(callbacks);
#endif
        puts("}");
    }
    finish();
}
