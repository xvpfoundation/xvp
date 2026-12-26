// Local Mac or simulator check. The app and XVP must see their own FFmpeg builds.
#include "XVPBridge.h"
#include <CoreFoundation/CoreFoundation.h>
#include <libavcodec/avcodec.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

extern const char *av_version_info(void);
extern const char *xvp_private_av_version_info(void);

int main(int argc, char **argv) {
    if (argc != 2 || strcmp(xvp_private_av_version_info(), "xvp-relink-test") != 0 ||
        strcmp(av_version_info(), "xvp-relink-test") == 0)
        return 1;
    printf("Host FFmpeg %s, XVP FFmpeg %s\n", av_version_info(), xvp_private_av_version_info());
    const AVCodec *decoder = avcodec_find_decoder(AV_CODEC_ID_H264);
    AVCodecContext *host = decoder ? avcodec_alloc_context3(decoder) : NULL;
    if (!host || avcodec_open2(host, decoder, NULL) < 0)
        return 3;
    uint64_t worker = xvp_apple_v1_decode(argv[1], 0);
    if (!worker) {
        avcodec_free_context(&host);
        return 2;
    }
    int video = 0, audio = 0;
    for (int i = 0; i < 5000 && !(video && audio); ++i) {
        XVPOutput output = xvp_apple_v1_poll(worker);
        if (output.link)
            xvp_apple_v1_free_link(output.link);
        if (output.sample) {
            video |= output.kind == XVPOutputKindVideo;
            audio |= output.kind == XVPOutputKindAudio;
            CFRelease(output.sample);
        }
        if (output.kind == XVPOutputKindError || output.kind == XVPOutputKindEnded)
            break;
        if (output.kind == XVPOutputKindPending)
            usleep(1000);
    }
    xvp_apple_v1_stop(worker);
    for (int i = 0; i < 2000 && !xvp_apple_v1_finished(worker); ++i)
        usleep(1000);
    avcodec_free_context(&host);
    return !(video && audio && xvp_apple_v1_finished(worker));
}
