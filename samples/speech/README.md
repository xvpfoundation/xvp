# Speech codec samples

These five short mono clips come from the first six seconds of [Night Signal](../night-signal.mp4), via the lab's `mp4-h264-aac` fixture. They exercise speech decoders with the same music and sea sounds as the other lab cases. They are separate from the generated catalogue because common FFmpeg builds lack these encoders. They are not distributed in the web SDK.

| File       | Encoding                                         | Container |
| ---------- | ------------------------------------------------ | --------- |
| amr-nb.3gp | OpenCORE AMR 0.1.6, 8 kHz, MR122                 | 3GP       |
| amr-wb.3gp | VisualOn AMR-WB 0.1.3, 16 kHz, mode 8            | 3GP       |
| gsm.mov    | libgsm 1.0.24, 8 kHz, 33-byte frames             | QuickTime |
| gsm-ms.wav | libgsm 1.0.24, 8 kHz, WAV49, 65-byte frame pairs | WAV       |
| speex.flv  | Speex 1.2.1, 16 kHz, wideband, one frame per tag | FLV       |

To make equivalent clips with a full encoder build of FFmpeg, set `source` to the generated MP4. The wideband inputs here were resampled from the same 8 kHz mono reference. FFmpeg muxer versions, encoder settings and resampling filters can change the bytes.

```sh
ffmpeg -i "$source" -vn -ac 1 -ar 8000 voice.wav
ffmpeg -i voice.wav -c:a libopencore_amrnb -b:a 12200 amr-nb.3gp
ffmpeg -i voice.wav -ar 16000 -c:a libvo_amrwbenc -b:a 23850 amr-wb.3gp
ffmpeg -i voice.wav -c:a libgsm gsm.mov
ffmpeg -i voice.wav -c:a libgsm_ms gsm-ms.wav
ffmpeg -i voice.wav -ar 16000 -c:a libspeex speex.flv
```

Run `node --test lab/web/speech.test.mjs` after building the web player. The test verifies the actual stream descriptors with FFprobe, reads the audio signal before and after a seek, and checks that playback never presents video.
