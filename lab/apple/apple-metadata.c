#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <unistd.h>
#define CHECK(test)                                                                                \
    do {                                                                                           \
        if (!(test)) {                                                                             \
            fprintf(stderr, "%s failed\n", #test);                                                 \
            return 1;                                                                              \
        }                                                                                          \
    } while (0)
#ifdef XVP
#include <CoreMedia/CoreMedia.h>
#include <math.h>
#include "XVPBridge.h"
static int probe(const char *url, double target) {
    uint64_t worker = xvp_apple_v1_start(url, target, "{\"hardware\":false}");
    if (!worker)
        return 1;
    printf("{\"start\":%.9f,\"frames\":[", target);
    int ok = 0, frames = 0;
    for (int i = 0; i < 5000; i++) {
        XVPOutput event = xvp_apple_v1_poll(worker);
        if (event.kind == XVPOutputKindPending) {
            usleep(1000);
            continue;
        }
        if (event.link)
            xvp_apple_v1_free_link(event.link);
        if (event.kind == XVPOutputKindVideo) {
            double pts = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(event.sample));
            double duration = CMTimeGetSeconds(CMSampleBufferGetDuration(event.sample));
            printf("%s{\"length\":%.9f,\"pts\":%.9f,\"span\":%.9f}", frames ? "," : "",
                   event.length, pts, duration);
            frames++;
        }
        if (event.sample)
            CFRelease(event.sample);
        if (event.kind == XVPOutputKindEnded) {
            ok = 1;
            break;
        }
        if (event.kind == XVPOutputKindError)
            break;
    }
    xvp_apple_v1_stop(worker);
    for (int i = 0; i < 2000 && !xvp_apple_v1_finished(worker); i++)
        usleep(1000);
    printf("]}");
    return !(ok && frames && xvp_apple_v1_finished(worker));
}
int main(int argc, char **argv) {
    if (argc == 4) {
        double end = atof(argv[2]), target = atof(argv[3]);
        double selected = xvp_apple_v1_target(XVPSeekKindTime, target, 0, 0, end);
        CHECK(isfinite(end) && end > 0 && isfinite(target) && target > 0);
        printf("{\"requested\":%.9f,\"clamped\":%.9f,\"startup\":", target, selected);
        CHECK(!probe(argv[1], 0));
        printf(",\"navigation\":");
        CHECK(!probe(argv[1], fmax(0, fmin(selected, end - 0.001))));
        printf(",\"direct\":");
        CHECK(!probe(argv[1], target));
        puts("}");
        return 0;
    }
    CHECK(argc == 2);
    uint64_t worker = xvp_apple_v1_start(argv[1], 0, "{\"inspect\":true,\"hardware\":false}");
    CHECK(worker != 0);
    int ok = 0;
    for (int i = 0; i < 5000; i++) {
        XVPOutput event = xvp_apple_v1_poll(worker);
        if (event.kind == XVPOutputKindPending) {
            usleep(1000);
            continue;
        }
        if (event.kind == XVPOutputKindMetadata && event.link) {
            puts(event.link);
            ok = 1;
        }
        if (event.sample)
            CFRelease(event.sample);
        if (event.link)
            xvp_apple_v1_free_link(event.link);
        break;
    }
    xvp_apple_v1_stop(worker);
    for (int i = 0; i < 2000 && !xvp_apple_v1_finished(worker); i++)
        usleep(1000);
    CHECK(ok && xvp_apple_v1_finished(worker));
}
#elif defined(VLC)
#include <vlc/vlc.h>
int main(int argc, char **argv) {
    CHECK(argc == 2);
    const char *args[] = {
        "--ignore-config", "--no-plugins-cache", "--no-media-library",      "--intf=dummy",
        "--vout=dummy",    "--aout=dummy",       "--no-sub-autodetect-file"};
    libvlc_instance_t *vlc = libvlc_new(sizeof args / sizeof args[0], args);
    CHECK(vlc);
    libvlc_media_t *m = libvlc_media_new_path(vlc, argv[1]);
    CHECK(m);
    CHECK(!libvlc_media_parse_with_options(m, libvlc_media_parse_local, 5000));
    for (int i = 0; i < 5000 && !libvlc_media_get_parsed_status(m); ++i)
        usleep(1000);
    CHECK(libvlc_media_get_parsed_status(m) == libvlc_media_parsed_status_done);
    libvlc_media_track_t **tracks = NULL;
    unsigned n = libvlc_media_tracks_get(m, &tracks), v = 0, a = 0, s = 0;
    for (unsigned i = 0; i < n; ++i) {
        v += tracks[i]->i_type == libvlc_track_video;
        a += tracks[i]->i_type == libvlc_track_audio;
        s += tracks[i]->i_type == libvlc_track_text;
    }
    printf("%s\t%.6f\t%u/%u/%u\n", libvlc_get_version(), libvlc_media_get_duration(m) / 1000., v, a,
           s);
    if (n)
        libvlc_media_tracks_release(tracks, n);
    libvlc_media_release(m);
    libvlc_release(vlc);
}
#elif defined(MPV)
// IINA ships the library without development headers. Only libmpv's stable
// public client.h API is used. FILE_LOADED is event 8, END_FILE is 7.
typedef struct mpv_handle mpv_handle;
typedef struct {
    int event_id, error;
    uint64_t reply_userdata;
    void *data;
} mpv_event;
extern mpv_handle *mpv_create(void);
extern int mpv_initialize(mpv_handle *);
extern int mpv_set_option_string(mpv_handle *, const char *, const char *);
extern int mpv_command(mpv_handle *, const char **);
extern mpv_event *mpv_wait_event(mpv_handle *, double);
extern char *mpv_get_property_string(mpv_handle *, const char *);
extern void mpv_free(void *);
extern void mpv_terminate_destroy(mpv_handle *);
int main(int argc, char **argv) {
    CHECK(argc == 2);
    mpv_handle *m = mpv_create();
    CHECK(m);
    const char *opts[][2] = {{"config", "no"},
                             {"load-scripts", "no"},
                             {"scripts", ""},
                             {"ytdl", "no"},
                             {"osc", "no"},
                             {"terminal", "no"},
                             {"input-default-bindings", "no"},
                             {"sub-auto", "no"},
                             {"audio-file-auto", "no"},
                             {"vo", "null"},
                             {"ao", "null"},
                             {"hwdec", "no"},
                             {"pause", "yes"}};
    for (size_t i = 0; i < sizeof opts / sizeof opts[0]; i++) {
        if (mpv_set_option_string(m, opts[i][0], opts[i][1]) < 0) {
            fprintf(stderr, "mpv option failed: %s\n", opts[i][0]);
            return 1;
        }
    }
    CHECK(!mpv_initialize(m));
    CHECK(!mpv_command(m, (const char *[]){"loadfile", argv[1], NULL}));
    int id;
    do {
        id = mpv_wait_event(m, 5)->event_id;
        CHECK(id && id != 7);
    } while (id != 8);
    char *version = mpv_get_property_string(m, "mpv-version");
    char *length = mpv_get_property_string(m, "duration");
    char *count = mpv_get_property_string(m, "track-list/count");
    CHECK(version && length && count);
    int v = 0, a = 0, s = 0;
    for (int i = 0; i < atoi(count); i++) {
        char name[64];
        snprintf(name, sizeof name, "track-list/%d/type", i);
        char *type = mpv_get_property_string(m, name);
        CHECK(type);
        v += !strcmp(type, "video");
        a += !strcmp(type, "audio");
        s += !strcmp(type, "sub");
        mpv_free(type);
    }
    printf("%s\t%s\t%d/%d/%d\n", version, length, v, a, s);
    mpv_free(version);
    mpv_free(length);
    mpv_free(count);
    mpv_terminate_destroy(m);
}
#endif
