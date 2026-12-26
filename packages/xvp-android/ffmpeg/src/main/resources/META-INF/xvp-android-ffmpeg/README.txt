libxvp_ffmpeg.so in this package contains:

FFmpeg 9.0.3, https://ffmpeg.org
  Under the GNU Lesser General Public License, version 2.1 or later: see LGPL-2.1-or-later.txt.
  Nothing in it is under the GPL, and nothing in it is non-free.
  It is based in part on the work of the Independent JPEG Group.
  Source: https://ffmpeg.org/releases/ffmpeg-9.0.3.tar.xz

dav1d 1.5.4, https://code.videolan.org/videolan/dav1d
  Copyright 2018-2025, VideoLAN and dav1d authors: see BSD-2-Clause-dav1d.txt.
  Source: https://downloads.videolan.org/pub/videolan/dav1d/1.5.4/dav1d-1.5.4.tar.xz

Both are unchanged. What stands between them and the player is in crates/xvp-android/ffmpeg of
https://github.com/xvpfoundation/xvp, under the MIT License.

You may replace the library with one of your own. Change the sources as you like, and build it with

  cargo xtask android-ffmpeg --out FOLDER

which also has every option that FFmpeg was configured with. Then either put the library of each
ABI into src/main/jniLibs of your app, which wins over the one from this package, or build this
package with -PxvpFfmpegLibraries=FOLDER.
