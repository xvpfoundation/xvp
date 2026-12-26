#!/bin/sh
set -eu
# Cross compile only the file readers, elementary stream parsers and decoders
# used in the dedicated worker. All I/O is supplied by the host.
# MPEG-PS and TS probe the elementary stream demuxers to identify PES payloads.
# Matroska tracks, QuickTime headers and several archival codecs use zlib. The
# toolchain pins its source by digest.
src=$1
shift
"$src/configure" --arch=wasm32 --target-os=none --enable-cross-compile \
  --cc=emcc --ar=emar --ranlib=emranlib --nm=emnm --strip=emstrip \
  --disable-everything --disable-autodetect --disable-programs --disable-doc \
  --disable-debug --disable-network --disable-pthreads --disable-w32threads \
  --disable-os2threads --disable-avdevice --disable-avfilter --enable-swscale \
  --disable-iconv --enable-zlib \
  --disable-gpl --disable-nonfree --disable-version3 --disable-shared \
  --enable-demuxer=mpegts,matroska,mov,avi,asf,flv,mpegps,ogg,mxf,rm,dv,nut,gxf,wtv,yuv4mpegpipe \
  --enable-demuxer=mpegvideo,mp3,ac3,eac3,h264,hevc,m4v,aac,dts,truehd,loas \
  --enable-parser=h264,hevc,mpegvideo,mpeg4video,h261,h263,vc1,mjpeg,prores,dnxhd,ffv1,vp3,vp8,vp9,rv34 \
  --enable-parser=aac,aac_latm,mpegaudio,ac3,dca,flac,opus,vorbis,mlp,cook \
  --enable-decoder=h264,hevc,mpeg1video,mpeg2video,mpeg4,msmpeg4v1,msmpeg4v2,msmpeg4v3,h261,h263,h263i,flv \
  --enable-decoder=wmv1,wmv2,wmv3,vc1,vp3,vp4,vp5,vp6,vp6a,vp6f,vp7,vp8,vp9,theora,rv10,rv20,rv30,rv40 \
  --enable-decoder=prores,dnxhd,dvvideo,mjpeg,mjpegb,ffv1,huffyuv,ffvhuff,rawvideo,v210,r210,qtrle,rpza,svq1,svq3,cinepak,msvideo1,msrle \
  --enable-decoder=aac,aac_latm,ac3,eac3,dca,mp1float,mp2float,mp3float,flac,alac,vorbis,opus,mlp,truehd,wavpack,tta \
  --enable-decoder=wmav1,wmav2,wmapro,wmalossless,wmavoice,cook,ra_144,ra_288,atrac3,atrac3p,nellymoser \
  --enable-decoder=pcm_u8,pcm_s8,pcm_s16le,pcm_s16be,pcm_s24le,pcm_s24be,pcm_s32le,pcm_s32be,pcm_f32le,pcm_f32be,pcm_f64le,pcm_f64be,pcm_alaw,pcm_mulaw,pcm_dvd,pcm_bluray,adpcm_ms,adpcm_ima_wav,adpcm_ima_qt,adpcm_swf \
  --extra-cflags="-Os -flto -msimd128 -sUSE_ZLIB=1" --extra-ldflags="-flto -msimd128 -sUSE_ZLIB=1" \
  --optflags=-Os "$@"
