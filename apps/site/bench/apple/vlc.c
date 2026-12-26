// libVLC 3 on macOS, reading the same five luma cells as AVPlayerItemVideoOutput.
#include <mach/mach.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>
#include <vlc/vlc.h>

static unsigned char pixels[1920 * 1080 * 4] __attribute__((aligned(64)));
static atomic_int stamp = -1;

static void *lock(void *opaque, void **planes) {
  planes[0] = pixels;
  return NULL;
}
static void display(void *opaque, void *picture) {
  int value = 0;
  for (int bit = 0; bit < 5; bit++) {
    int total = 0;
    for (int x = 1; x <= 4; x++)
      for (int y = 1; y <= 4; y++)
        total += pixels[4 * ((2 * y * 1080 / 100) * 1920 + (5 * bit + x) * 1920 / 100) + 1];
    if (total > 96 * 16) value |= 1 << bit;
  }
  stamp = value;
}
static double now(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1e6; }

int main(int argc, char **argv) {
  const char *args[] = {"--quiet", "--no-video-title-show"};
  libvlc_instance_t *vlc = libvlc_new(2, args);
  if (!vlc || argc < 2) return 1;
  libvlc_media_player_t *p = libvlc_media_player_new(vlc);
  libvlc_video_set_callbacks(p, lock, NULL, display, NULL);
  libvlc_video_set_format(p, "RV32", 1920, 1080, 1920 * 4);
  libvlc_audio_set_mute(p, 1);
  int targets[] = {0, 3375, 1375, 4625, 2125};
  for (int i = 0; i < 5; i++) {
    if (i) usleep(100000);
    double start = now();
    if (i == 0) {
      libvlc_media_t *media = strstr(argv[1], "://") ? libvlc_media_new_location(vlc, argv[1])
                                                     : libvlc_media_new_path(vlc, argv[1]);
      libvlc_media_player_set_media(p, media);
      libvlc_media_release(media);
      if (libvlc_media_player_play(p) < 0) return 2;
    } else {
      libvlc_media_player_set_time(p, targets[i]);
    }
    while (stamp != targets[i] / 250) {
      if (now() - start > 10000) {
        fprintf(stderr, "Timed out at %d, stamp %d\n", targets[i], stamp);
        return 3;
      }
      usleep(1000);
    }
    printf("%.3f,", now() - start);
    if (!i) {
      libvlc_media_player_set_pause(p, 1);
      while (libvlc_media_player_get_state(p) != libvlc_Paused) {
        if (now() - start > 10000) return 4;
        usleep(1000);
      }
    }
  }
  task_vm_info_data_t info;
  mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
  if (task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&info, &count) != KERN_SUCCESS) return 5;
  printf("%llu\n", (unsigned long long)info.phys_footprint);
  libvlc_media_player_stop(p);
  libvlc_media_player_release(p);
  libvlc_release(vlc);
}
