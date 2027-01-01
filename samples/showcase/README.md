# Night Signal

Mum used to whistle three notes to call a little puffin home. Now the puffin keeps a lighthouse and plays her song across the water. Tonight, the keeper stops at two.

[Play the film on the local website](http://127.0.0.1:8787/#player) after [starting the site](../../apps/site/README.md). Open **Audio & subtitles** and choose **English narration** or **السرد العربي** to hear the story. The website and distribution masters start with music and sea sounds. Single-language copies start with narration. The separate [SDK demo](http://127.0.0.1:5173/) uses the two-track test sample.

## Listen and look

- **Music and sea** combines piano and strings with the sounds of the coast. **Sea and signals** lets you hear the two birds, the bells, the wash against the rocks and the bubbles escaping the chimney. Both mixes are stereo at 48 kHz.
- Jump to **The missing note** at 24 seconds. Listen for two notes on the left and a reply from the right at 31.5 seconds. Watch the color of the light change.
- Jump to **The answer** at 36 seconds with subtitles on. The previous cue should still be visible for about 1.4 seconds. Switch languages while paused to check the same instant in both tracks.
- Listen for the dip in Mum’s third note at 5.25 seconds. It comes back in the reply and in the duet on the railing. The last three notes light three dots under the title.

## Choose a copy

| File                                                                             | Use                                                                                   |
| -------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| `samples/night-signal.mp4`                                                       | Shared 1080p player sample with both audio and subtitle tracks                        |
| `artifacts/Night-Signal.mp4`                                                     | 1080p master with four audio tracks and two subtitle tracks                           |
| `artifacts/Night-Signal-8K.mp4`                                                  | Native 7680 × 4320 HEVC Main 10 master with four audio tracks and two subtitle tracks |
| `artifacts/Night-Signal-4K-EN.mp4` and `artifacts/Night-Signal-4K-AR.mp4`        | 4K copies with narration and permanent subtitles                                      |
| `artifacts/Night-Signal-4K.mp4`                                                  | 3840 × 2160 H.264 master with the same six selectable tracks                          |
| `artifacts/Night-Signal-EN.mp4` and `artifacts/Night-Signal-AR.mp4`              | 1080p copies with narration and permanent subtitles in each language                  |
| `artifacts/Night-Signal-Reunion.mp4` and `artifacts/Night-Signal-Reunion-4K.mp4` | 12-second excerpt of the flight and nuzzle with music and effects                     |
| `artifacts/Night-Signal-Cover.png`                                               | 7680 × 4320 cover composed with a separate camera                                     |
| `artifacts/Night-Signal.m4a`                                                     | Main stereo soundtrack                                                                |
| `artifacts/Night-Signal-EN.m4a` and `artifacts/Night-Signal-AR.m4a`              | Stereo mixes with narration                                                           |
| `artifacts/Night-Signal.blend`                                                   | Blender timeline with the editable 3D scenes and cover                                |
| `artifacts/Night-Signal-Scenes/`                                                 | Individual Blender projects for each shot                                             |

## Refresh the shared sample

The current player sample comes from the 4K render. Keep the master outside Git. To repeat the encode, set `master` to the path of the 60-second master with two audio tracks, English and Arabic subtitles and five chapters. Run from the repository root in Bash.

```sh
mkdir -p .tools/night-signal
encode=(ffmpeg -v error -y -i "$master" -map 0:v:0 -map 0:a -map 0:s -map_chapters 0
  -c copy -vf scale=1920:1080:flags=lanczos,format=yuv420p -c:v libx264 -preset medium
  -b:v 4800k -g 48 -sc_threshold 0 -force_key_frames 0,12,24,36,48
  -passlogfile .tools/night-signal/sample -colorspace bt709 -color_trc bt709 -color_primaries bt709
  -bsf:v h264_metadata=colour_primaries=1:transfer_characteristics=1:matrix_coefficients=1)
"${encode[@]}" -pass 1 -f null -
"${encode[@]}" -pass 2 -movflags +faststart samples/night-signal.mp4
node samples/showcase/verify.mjs
```

Refresh the [website copies and poster](../../apps/site/README.md#cloudflare-workers-builds), the [interactive article](../../apps/site/README.md#interactive-article), the two brand examples and the test clips below. Re-encoding changes byte ranges even when the frame times stay the same.

## Rebuild the original film

The 8K pass composites eleven native-resolution shots, then creates the 4K and 1080p pictures by downsampling. Run these commands from the repository root on a Mac with Metal, Blender 5.3, the Swift compiler, Rust with edition 2024 support and FFmpeg with libx264 and hardware HEVC Main 10 support at 8K via VideoToolbox. Allow about 25 GB for intermediate frames and encodes. Regenerating a scene overwrites its generated Blender file. Save hand edits under a new name.

```sh
bash samples/showcase/render.sh --8k
bash samples/showcase/render.sh --8k --cover
bash samples/showcase/mix.sh --8k
bash samples/showcase/mix.sh --uhd
bash samples/showcase/mix.sh
blender -b --factory-startup --python-exit-code 1 -P samples/showcase/blender/edit.py
```

The render saves the picture under `.tools/night-signal/`. Repeat only the three mix commands after changing the score, [English](english.srt) or Arabic subtitles for the [player](arabic.srt) or [narrated editions](narrated-ar.srt), or [chapters](chapters.txt). The player copy uses fixed two-second keyframe intervals. Each master has a keyframe at every chapter boundary.

Open `Night-Signal.blend` next to `Night-Signal.mp4` and all three M4A files for the review timeline. To review narration, mute channel 1 and unmute channel 4 for English or 5 for Arabic. Select a shot in the scene selector and switch to Animation to edit geometry, materials, lights, camera and keyframes. The timeline plays the finished composite. The 3D scenes render transparent foregrounds. To update the cut after a hand edit, render the edited shot into `.tools/night-signal/eight/frames/` using the original four-digit frame numbers, then composite that shot, join the reels and repeat the mix steps.

For example, the following commands rebuild the animated reunion from source and update its reel. The other ten reels must already exist for the join.

```sh
bash samples/showcase/render.sh --8k Return
bash samples/showcase/render.sh --8k --join
```

Use `bash samples/showcase/render.sh --8k --plates Return` to composite an already-rendered set of edited plates. The 8K renderer removes the temporary PNG frames for each shot after decoding its complete reel successfully. Set `KEEP_PLATES=1` to retain them. The 4K-only build remains available through `bash samples/showcase/render.sh --uhd` for machines without 8K support.

For sharing copies, build the 1080p and 4K masters, then run `bash samples/showcase/share.sh` and `bash samples/showcase/share.sh --uhd`. This step uses Avenir Next Demi Bold, Geeza Pro and the libass subtitles filter. If your default FFmpeg lacks that filter, set `FFMPEG` to the path of a build that includes it.

Run `node samples/showcase/verify.mjs` to check the shared film. Append any additional MP4 paths to check those exports too. The script uses FFprobe and FFmpeg to decode the media, check color tags, duration and track layout, compare selectable subtitles with their sources and test the stereo call and the flash on frame 757.

The Apple and Android tests use the same [four-second excerpt](../../testdata/Clip.mp4). Regenerate it with FFmpeg when the film changes.

```sh
ffmpeg -v error -y -ss 5 -i samples/night-signal.mp4 -t 4 \
  -map 0:v:0 -map 0:a:0 -map_chapters -1 -map_metadata -1 \
  -vf scale=320:180 -c:v libx264 -pix_fmt yuv420p -g 24 -bf 0 -crf 21 \
  -c:a aac -ac 1 -ar 48000 -movflags +faststart \
  testdata/Clip.mp4
```

Other test clips are made from that excerpt or by FFmpeg:

- The pictures in `testdata/stream`, and `Old.avi`, `small.mp4` and `channel.ts` of the Android tests, come from the excerpt. Keep the HLS and DASH byte ranges together with the ranges in the Android tests’ `MediaServer.kt` and `FilmServer.kt`.
- `Camera.mov`, `Disc.mpg`, `Old.wmv`, `Signs.mkv`, `Signs.mp4`, `Still.mp4` and `Studio.mkv` hold test pictures and tones of FFmpeg.
- `dvbsub.ts`, `dvdsub.mpg` and `sup.m2ts` hold the same media as the `.mkv` files of these names.

## How the picture is made

[Blender](blender/film.py) builds eleven animated shots and a separate cover. The scripts use Blender’s Python API and EEVEE. Each camera renders a full-size transparent plate with motion blur. The close shots use ambient occlusion and a shallow depth of field.

### Kit and Mum

The two [puffins](blender/keepers.py) have different proportions, facial masks, bills and feather lengths. The reference for the adult’s grooved bill and Kit’s smaller one was the [Cornell Lab’s Atlantic Puffin guide](https://www.allaboutbirds.org/guide/Atlantic_Puffin/id). [The models](blender/plumage.py) use continuous head and chest surfaces with tapered strands of down. [The groom](blender/groom.py) follows the eye sockets, sweeps over the crown and flows down the chest. Each bird has over 180,000 tapered strands, plus vanes with separate barbs. The inner cheek has its own deformation keys. Sliding eyelids occlude the light reflected on the curved eye surface. The two solo shots track the nearer eye with the camera focus. The animated lower bill shares a hinge with the tongue and drives the lining inside the mouth. Each wing carries overlapping coverts and a wrist that turns the flight feathers together.

At 42 seconds Mum banks toward the rail, pitches up, extends her feet and settles her weight onto them. Her arrival blows the [blue feather](blender/feather.py) out of the spot Kit has been keeping for her. The nuzzle at 48.5 seconds echoes the one in the cabin. Mum tips her cheek down before Kit leans in. The two birds close their eyes at slightly different times.

[Pixar’s paper on character contact](https://graphics.pixar.com/library/CartoonCollision/paper.pdf) informed the treatment of soft shapes. Here the rig finds opposing points on the two cheeks in world space, adjusts both poses and keys a local compression of the skin and down. A slight ridge forms at the edge of the contact patch. The motion is directed and keyframed. Kit glances up once more during the hold and leans back against Mum. A separate [geometry check](blender/check_contact.py) measures the separation of the evaluated facial surfaces on every held frame in the two saved shots.

```sh
for shot in Memory Return; do
  blender -b "artifacts/Night-Signal-Scenes/$shot.blend" --python-exit-code 1 \
    -P samples/showcase/blender/check_contact.py
done
```

To inspect individual frames without rebuilding a reel, run the following command. Add `--orbit` for a fixed off-axis view of the birds, or `--full` for the native 4K size. The images go to `.tools/night-signal/blender/proof/` or `orbit/`.

```sh
blender -b --factory-startup --python-exit-code 1 -P samples/showcase/blender/film.py -- Return 1064 1080 1166 1192
```

### The set and the sea

The [cabin](blender/interior.py) and [submerged house](blender/cottage.py) share a round window. As the light goes out, the camera draws back past the toy sailboat and a school of fish to reveal [the reef](blender/reef.py). The [clockwork](blender/musicbox.py) strikes three suspended tubes in front of the [lighthouse lens](blender/tower.py). The [gallery](blender/gallery.py) includes the winding gear, masonry, entry lamps, steps and a davit carrying supplies.

[The Metal shader](Night.metal) traces the sky, basalt island and waves. Each wave travels at a speed determined by its wavelength. Its slope sets the angle of reflection. A simplified tower stands in for the Blender geometry in the water reflections. The ringed planet, the answering light and the luminous tide are fictional.

[The renderer](Render.swift) samples the background four times per pixel across half a frame, applies defocus and bloom, then [combines the layers](Backdrop.metal). The 8K pass composites 8-bit RGBA Blender plates with a half-float Metal background, then sends 10-bit RGB to the HEVC encoder. All copies use SDR Rec. 709. The web copy targets 4.8 Mbit/s for video.

[The Rust synthesizer](score.rs) generates the two mixes at 80 beats per minute. Each chapter spans four bars. [The effects stem](foley.flac) contains six edited ElevenLabs sound effects for surf, underwater ambience, bubbles, flight, feathers and cloth. [The narration mix](narrate.sh) brings the score down around each line.

### Narration

The [British English](narration-en.flac) and [Modern Standard Arabic](narration-ar.flac) stems combine selected readings generated with the Lily voice in ElevenLabs v3. Both retain the original speaking speed. The opening phrase in Arabic starts earlier so the narrator can finish «ثلاث نغمات» before the first whistle. The [Arabic captions for the narrated copies](narrated-ar.srt) follow that performance. In both languages the narrator pauses for the whistle and leaves the missing note and reply clear. The music dips a little further during the string swell under “I’d know that wobble anywhere.”

The 48 kHz mono FLAC files contain the edited voices. The mix script also writes both finished stereo tracks to [narrated.m4a](narrated.m4a). Rebuild the website after changing this file. You can rebuild all mixes offline without an API key.
