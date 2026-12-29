// The feature matrix. States and counts come from features.json. The words that
// explain a limit live here, because the data only says that there is one.
import { strict as assert } from 'node:assert'
import { checked, coverage, featureCount, featureTable as data } from '../features.mjs'
import { latest } from '../data/releases.mjs'
import { note } from '../lib/ui.mjs'

export const ids = data.platforms.map((name) => name.toLowerCase())

const stateOf = (value) =>
  typeof value !== 'string'
    ? 'unchecked'
    : ({ Yes: 'works', Planned: 'planned' }[value] ?? 'limited')
export const words = {
  works: 'Works',
  limited: 'Works with limits',
  planned: 'Planned',
  unchecked: 'Not checked',
}

const addon = 'Needs the add-on xvp-android-ffmpeg.'
const fileVersion =
  'XVP’s file reader needs a strong ETag from the server. It rejects later ranges if that tag changes or disappears.'
const gateway = 'Needs a gateway, run by your service, that turns the feed into an HTTP stream.'
const review =
  'Labels, order and keys are in place. A full review with screen readers is still to come.'
const pinned = `Version ${latest.version}. Interfaces can still change before 1.0, so pin the exact version.`
// Exact limits, from the SDK guides and the code. `apple` stands for macOS, iOS
// and tvOS where they share one answer.
const limits = {
  'File version checks on HTTP ranges': {
    web: 'The server must expose a strong ETag. If a range has a different or missing tag, XVP can bypass the cache once and accepts only the original version.',
    apple: fileVersion,
    android: fileVersion,
  },
  'Servers without range support': {
    web: 'Files up to 64 MiB. A larger file needs a server that can send parts of it.',
    apple:
      'Files up to 64 MiB play and seek. A larger file plays only from start to end, and the app has to turn that mode on.',
    android: 'Files up to 64 MiB. A larger file needs a server that supports range requests.',
  },
  'Custom request headers': {
    apple:
      'An app can add any header to a request before XVP sends it. From a fixed list, formats that need the FFmpeg reader take only the common ones and those that begin with X-.',
  },
  'Per-source timeout controls': {
    apple:
      'An app can set 0.1 to 15 seconds for files and DASH. A source with this setting cannot be HLS.',
  },
  'Proxy configuration and cookie storage': {
    web: 'A proxy has to be a reverse proxy that you run. The browser keeps the cookies.',
    apple:
      'HLS, DASH and common files use the proxy of the system and the cookies of the app. An app can send other cookies as a header, but cannot set a proxy for one player.',
    android:
      'Uses the proxy of the device and the cookie handler of the app. A proxy or cookies for one player need your own MediaLoader.',
  },
  'Origin allowlists and redirect controls': {
    apple:
      'XVP never follows HTTPS to HTTP. An app can check and refuse each address before XVP loads it, but not the address of a redirect.',
  },
  'Offline downloads': {
    apple: 'Single files up to 64 MiB, not streams. The system can delete them at any time.',
  },
  'Low-latency HLS parts and reloads': {
    web: 'For fragmented MP4, XVP can use rendition reports when switching quality. MPEG-TS or AES-128 parts play further behind live.',
    apple:
      'For parts in fragmented MP4. Streams with MPEG-TS or AES-128 parts play from whole segments.',
    android:
      'Parts in fragmented MP4 only. Streams with MPEG-TS or encrypted parts play from whole segments, further behind live.',
  },
  'DASH timelines, lists and byte indexes': {
    web: 'Templates, lists and MP4 recordings with a byte index. A WebM recording has to be cut into segments.',
    apple:
      'Templates, timelines, lists and byte indexes in MP4 all play. A recording with a byte index has to say in the manifest where the index is.',
    android:
      'WebM segments do not play. A recording with a byte index needs its index range in the manifest.',
  },
  'DASH across periods': {
    web: 'Periods have to follow each other without gaps, and each needs the same audio tracks and languages. Video qualities can differ.',
    apple:
      'Periods have to follow each other without gaps. Each needs picture and sound if the first has them, but qualities and subtitles can differ.',
    android:
      'Periods must follow each other within 0.1 seconds and have the same audio languages, the same number of audio tracks and a common video codec.',
  },
  'Low-latency DASH': {
    web: 'Streams with DRM play from whole segments, further behind live. Safari plays sound once a whole segment is in.',
  },
  'Seamless discontinuities and codec changes': {
    apple:
      'Discontinuities play without a gap. DASH needs one video codec for all periods, and a change of codec in HLS is not tested yet.',
    android:
      'Discontinuities play without a gap. The video codec can only change in HLS, and the picture may then stand still for a moment. DASH needs one codec for all periods.',
  },
  'Local timeshift buffer and instant replay': {
    web: 'For HLS and DASH. Keeps between 5 and 120 seconds, 25 unless you change it.',
    apple:
      'For HLS and DASH. Keeps between 5 and 120 seconds, 25 unless you change it, and less when the device is short of memory.',
    android:
      'HLS and DASH keep 5 to 120 seconds, 25 unless you change it. Radio and live MPEG-TS keep up to five minutes.',
  },
  'Stream health checks and alternate URLs': {
    web: 'For public HLS and DASH addresses, with one or two backups. Not with DRM, custom headers or addresses with a query string.',
  },
  'RTSP and RTP': { web: gateway, apple: gateway },
  'UDP multicast': { web: gateway, apple: gateway },
  'SRT and RIST contribution feeds': { web: gateway, apple: gateway },
  'WebRTC playback': {
    ios: 'In a receiver of its own with its own view, not in the main player. The app exchanges the offer and the answer with your server.',
    macos:
      'In a receiver of its own with its own view, not in the main player. The app exchanges the offer and the answer with your server.',
    tvos: gateway,
  },
  'Temporary protected playback': {
    web: 'For DASH and HLS in fragmented MP4. The app supplies the license. Not tested with a commercial service.',
    apple:
      'For HLS in AVPlayer, with the app’s own key session. The app supplies the license. Not tested with a commercial service.',
  },
  'Commercial DRM and license renewal': {
    web: 'Code for Widevine, PlayReady and FairPlay is there, but not tested with a commercial service. Not for Smooth Streaming.',
    apple:
      'FairPlay, for HLS in AVPlayer. The app supplies the license. Not tested with a commercial service.',
  },
  'Hardware-protected output and HDCP': {
    web: 'You can ask for a minimum HDCP version. The license has to enforce it.',
    apple:
      'For FairPlay in AVPlayer. The license sets the rule, the system enforces it, and XVP reports when the picture is hidden. Not tested with a commercial service.',
  },
  'Offline licenses': {
    web: 'The browser stores the license. The app keeps its ID and saves the media itself, because XVP downloads refuse streams with DRM.',
  },
  'AVI, ASF, WMV and FLV': {
    android:
      'AVI and FLV play. ASF, WMV and old codecs such as DivX 3, Sorenson and VP6 need the add-on xvp-android-ffmpeg.',
  },
  'MPEG-2 in GXF and WTV': { android: addon },
  'MXF, NUT and Y4M': { android: addon },
  'Ogg, RealMedia and DV': {
    android:
      'Ogg with Opus, Vorbis or FLAC plays. Theora, Speex, RealMedia and DV need the add-on xvp-android-ffmpeg.',
  },
  AV1: {
    android:
      'Android 10 and later, or a device with its own decoder. Older devices need the add-on xvp-android-ffmpeg.',
  },
  'MPEG-1, MPEG-2, MPEG-4 Part 2 and H.263': {
    android:
      'H.263 plays only where the device decodes it. The others play everywhere with decoders of XVP.',
  },
  'WMV, MJPEG and Cinepak': {
    android: 'MJPEG plays. WMV and Cinepak need the add-on xvp-android-ffmpeg.',
  },
  'ProRes and DNxHD / DNxHR': { android: addon },
  'FFV1, HuffYUV and raw video': { android: addon },
  'QuickTime RLE, RPZA, v210 and r210': { android: addon },
  'CineForm, Ut Video, MagicYUV, SMC': { android: addon },
  'Avid AVRP and AJA R10k': { android: addon },
  'RealVideo 1 and 2': { android: addon },
  'Theora and VC-1': { android: addon },
  'IVF with AV1 or VP9': { android: addon },
  'VVC / H.266': { web: 'In MP4 files.', android: addon },
  'AVS3 video': { web: 'In files. Not tested with a sample file yet.' },
  AV2: { web: 'In files, at standard definition. Larger pictures play with dropped frames.' },
  'FLAC, ALAC, WavPack and TTA': {
    android: 'FLAC and ALAC play. WavPack and TTA need the add-on xvp-android-ffmpeg.',
  },
  'AC-3, E-AC-3, DTS and TrueHD decode': {
    android:
      'AC-3 and E-AC-3 play. DTS and TrueHD need the add-on xvp-android-ffmpeg, unless the device decodes them.',
  },
  'WMA, PCM and ADPCM': {
    android:
      'PCM and the ADPCM of IMA and Microsoft play. WMA, other ADPCM and surround PCM from discs need the add-on xvp-android-ffmpeg.',
  },
  'AMR-NB, AMR-WB, GSM, GSM MS, G.722 and Speex': {
    android:
      'AMR plays where the device decodes it. The others need the add-on xvp-android-ffmpeg.',
  },
  'Dolby AC-4 and MPEG-H audio': {
    web: 'In streams, not in files, and only where the browser and the device decode it.',
  },
  'Monkey’s Audio (APE)': { android: addon },
  'Common formats without FFmpeg': {
    web: '12 of our 24 test files play in full and 3 without sound, in Chrome on a Mac. 9 still need FFmpeg.',
    ios: '9 of our 24 test files play in full in the simulator with XVP’s readers and Apple’s decoders. The package still brings FFmpeg for the rest.',
    macos:
      '14 of our 24 test files play in full with XVP’s readers and Apple’s decoders. 2 of them need a Mac that decodes AV1 in hardware. The package still brings FFmpeg for the rest.',
    tvos: '9 of our 24 test files play in full in the simulator with XVP’s readers and Apple’s decoders. The package still brings FFmpeg for the rest.',
    android:
      'The SDK contains no FFmpeg. We have not counted yet how many of our test files it plays.',
  },
  'Step forward one frame': { web: 'For files, not for streams.' },
  'Step backward one frame': { web: 'For files, not for streams.' },
  'Reverse playback': {
    web: 'For files, not for streams. Plays without sound.',
    apple: 'For videos on the device, without sound, in the older XVPPlayer.',
  },
  'Frame-accurate seeking across codecs': {
    web: 'Exact in our tests for H.264, VP9, MPEG-4 and some older formats. HEVC, AV1 and ProRes are not measured yet.',
    apple:
      'Correct in our tests. Not yet proven for every codec, and some files lack the timestamps for it.',
    android:
      'Exact with every file of our test lab, in an emulator. Not tried on a real device yet.',
  },
  'Scrub previews and trick-play tracks': {
    web: 'For files and clear HLS and DASH, including HLS I-frames and clear DASH trick-mode tracks the browser can decode. Encrypted streams need separate clear images.',
    apple:
      'For files, HLS and DASH, also without extra preview images. Not for encrypted streams or live MPEG-TS.',
    android:
      'For files, HLS and DASH, also without extra preview images. Not for encrypted streams, live MPEG-TS or DASH trick-mode tracks.',
  },
  'Skip silence': {
    web: 'For files, not for streams. Each call jumps over one quiet part.',
    apple:
      'For files on the device with one mono or stereo track, in the older XVPPlayer. It looks up to 30 seconds ahead.',
  },
  'Multiple synchronized players': {
    web: 'For files, not for streams.',
    apple:
      'In the older XVPPlayer, for videos with a fixed length. The app sends the messages between the players.',
  },
  'M3U and PLS channel lists': { web: 'From a web address. A list in a local file does not open.' },
  'XSPF, ASX, WPL and podcast lists': {
    web: 'From a web address. A list in a local file does not open.',
  },
  'Shuffle and saved queues': {
    web: 'Shuffle works. Saving a queue is up to the app.',
    apple: 'Shuffle works everywhere. Saving a queue needs the older XVPQueue.',
    android: 'Shuffle works. Saving a queue for later is up to the app.',
  },
  'Gapless transitions and preloading': {
    web: 'In a queue the next item loads early, but a short pause remains. Without any pause only for 2 to 32 short audio clips on the device, joined ahead of time.',
    apple:
      'Without a gap between streams and files that XVP’s engine plays, also of different kinds. A live stream, and what needs AVPlayer or FFmpeg, starts anew.',
    android:
      'Without a gap if the next item has the same format. Another format, an ad, a clip, a live stream or a slow network can bring a short pause.',
  },
  Crossfade: {
    web: 'For 2 to 32 short audio clips on the device, joined ahead of time. A fade lasts up to 5 seconds.',
    apple:
      'For 2 to 32 short audio clips on the device, joined ahead of time. A fade lasts up to 5 seconds.',
  },
  'Track inventory and language tags': {
    web: 'For files, HLS and DASH. A live MPEG-TS stream lists no tracks, and neither does a file that the browser plays by itself.',
    android:
      'Complete for files, HLS and DASH. Live MPEG-TS lists only the video and audio track that play.',
  },
  'Probe metadata without playing': {
    web: 'For files. HLS and DASH show their tracks only after they open.',
  },
  'Embedded fonts': {
    web: 'For ASS and SSA subtitles in a file. Up to four TrueType or OpenType fonts, 2 MiB each and 4 MiB in total.',
    apple:
      'For files that the app opens with XVP’s own reader. By default, ASS subtitles show as simple text.',
  },
  'Timed ID3, ICY and event metadata': {
    web: 'Events in fragmented MP4 streams, and titles from MP3 radio. No ID3 inside MPEG-TS, and no events inside the media of streams with DRM.',
    apple:
      'Song titles of radio stations, and events in HLS and DASH manifests. ID3 titles in HLS need the older XVPPlayer.',
    android:
      'Song titles of radio stations, and events in HLS playlists and DASH manifests. Not ID3 or events inside the segments of a stream.',
  },
  'Multiple video angles': { web: 'For files, not for streams.' },
  '4K files': { android: 'On devices whose decoder takes 4K. Not tried on a real one yet.' },
  '8K files': {
    web: 'An MP4 can play if the app hands it to the browser. XVP’s own output stops at 4096 × 2304.',
    apple: 'On devices with a decoder for 8K. XVP’s own software decoding stops at 4096 × 2304.',
  },
  'FFmpeg software decode': {
    web: 'For files and live MPEG-TS. HLS and DASH need a codec that the browser can play.',
    android: 'With the add-on xvp-android-ffmpeg, which is one more dependency.',
  },
  'Force software decoding': {
    web: 'For files and live MPEG-TS. The browser decodes HLS and DASH.',
    apple: 'For files and DASH, when the app picks XVP’s own reader. Not for HLS.',
    android:
      'A preference, not a guarantee. The hardware still decodes formats that have no software decoder in Android or XVP.',
  },
  'Interlaced input': {
    web: 'Shows both fields in one picture unless the app turns deinterlacing on, which works only for files.',
    apple: 'Plays with both fields in one picture, unless the app turns deinterlacing on.',
    android: 'Plays with both fields in one picture. There is no deinterlacing.',
  },
  'Selectable deinterlacing and inverse telecine': {
    web: 'For files, not for streams.',
    apple:
      'For 8-bit files that can seek, decoded in software. The app says which field comes first.',
  },
  'Aspect ratio override': {
    android:
      'No setting for a ratio. The picture can stretch to a view that has the shape you want.',
  },
  'Rotation, mirroring, zoom and pan': {
    android:
      'Follows the rotation stored in the file. Mirrored files mostly need the FFmpeg add-on. In full screen, two fingers zoom in until the picture fills the display. No pan, and no setting to turn or mirror.',
  },
  '10-bit picture path': {
    web: 'For files only in Chromium on an HDR display. Elsewhere they are tone mapped. HLS and DASH use the browser’s own output.',
  },
  'HDR10 and HLG output validation': {
    web: 'Files keep full brightness only in Chromium on an HDR display. Elsewhere they are tone mapped. HLS and DASH use the browser’s own output.',
  },
  'Dolby Vision and HDR10+ validation': {
    web: 'Files with Dolby Vision 7, 8.1 and 8.4 show their standard HDR picture. Profile 5 is converted in software and needs a fast computer above 1080p.',
  },
  'HDR to SDR tone mapping': {
    apple:
      'The system converts HDR for a standard display. XVP’s own conversion works in software, for files and DASH, not for HLS.',
  },
  'Color profiles and calibrated output': {
    web: 'Files show P3 colors only in Chromium. Calibrated output is not certified.',
  },
  'Display refresh matching': {
    web: 'For files. XVP reports the best rate, but a browser cannot change the display.',
    apple: 'In the older XVPPlayer, for video that XVP’s own reader plays.',
    android:
      'From Android 12 on, a TV changes for videos longer than ten minutes, if the viewer allows that in its settings. Streams have to say their frame rate.',
  },
  'GPU scaling and custom shaders': {
    web: 'For files, not for streams.',
    apple:
      'On a second picture, up to 4096 pixels wide, in the older XVPPlayer. The main picture does not change.',
  },
  'End-to-end zero-copy hardware path': {
    web: 'For files in Chromium: HDR and wide color by default, and other video if the app turns it on.',
  },
  '360° and stereoscopic viewing': {
    web: 'For files. Shows a flat view or one eye. No headsets.',
    apple:
      'On a second picture, in standard range, in the older XVPPlayer. The main picture stays flat.',
  },
  'Thumbnail at a requested time': {
    web: 'For files, HLS and DASH. Not for encrypted streams.',
    apple: 'For files, not for HLS.',
    android: 'For files, HLS and DASH. Not for encrypted streams.',
  },
  'External displays and independent outputs': {
    web: 'Up to two more pictures of a file, without controls or subtitles.',
    apple: 'One more picture, for files that XVP’s own reader plays, in the older XVPPlayer.',
    android: 'The picture can move to a second display. It is in one place at a time.',
  },
  'Audio selection during playback': {
    web: 'For files, HLS and DASH. Not in live MPEG-TS.',
    android:
      'For files, and for streams with separate audio. Live MPEG-TS plays its first audio track.',
  },
  'Manual audio delay': {
    web: 'For files, up to 200 ms either way.',
    apple:
      'Up to 200 ms earlier or later. Apps can extend this to 5 seconds for local files. Unavailable with AVPlayer.',
    macos:
      'Up to 5 seconds earlier or later for local files in the Mac app. The SDK defaults to 200 ms. Unavailable with AVPlayer.',
  },
  'Ten-band EQ and presets': {
    web: 'For files, radio and live MPEG-TS. For HLS and DASH only in Safari.',
    apple:
      'For files and DASH, plus HLS with mono or stereo AAC-LC. Protected streams are excluded.',
    android: 'Ten bands for everything that plays. XVP has no presets, so your app brings its own.',
  },
  'Multichannel PCM output': {
    web: 'XVP plays files in stereo. HLS and DASH outside Safari can use more speakers if the browser allows it.',
  },
  'External audio file synchronization': {
    web: 'For files, not for streams.',
    apple: 'For two files on the device whose lengths match within 50 ms.',
  },
  'Independent pitch control': {
    web: 'For files, not for streams.',
    apple: 'Up to 12 semitones for files, with stereo sound, set before opening. Not for HLS.',
  },
  'ReplayGain and loudness normalization': {
    web: 'For files. The app supplies the gain. XVP does not read ReplayGain tags or measure loudness.',
    apple:
      'The app supplies the measured values, since XVP does not read them from the tags. Not for HLS.',
  },
  'Dialogue boost and dynamic range control': {
    web: 'For files. Dialogue boost needs stereo sound.',
    apple: 'For files and DASH, set before opening, with stereo output. Not for HLS.',
  },
  'Channel mapping and stereo downmix controls': {
    web: 'For files, not for streams.',
    apple: 'For files and DASH, set before opening, from stereo or 5.1 to stereo. Not for HLS.',
  },
  'Spatial and object-based audio': {
    web: 'For files. Places up to eight channels around the listener. No Dolby Atmos objects or head tracking.',
    apple:
      'The system’s Spatial Audio works for films. Scenes of your own last up to 12 seconds. Dolby Atmos is not verified.',
  },
  'App-selected audio output device': {
    web: 'Depends on the browser. Files need one that lets Web Audio choose the speaker, such as Chrome or Edge.',
    apple: 'Among the outputs that iOS gives the app. AirPlay has its own button.',
  },
  'Route latency compensation': {
    web: 'Automatic where the browser reports the delay. Safari reports only part of it. Setting it by hand works for files only.',
    apple:
      'The app supplies the correction. The engine can shift audio by up to 200 ms either way, including in HLS. Local files can opt in to a five-second range.',
  },
  'Styled ASS / SSA with embedded fonts': {
    web: 'Fonts, colors, size, position, outlines and shadows. Karaoke and animation are unsupported.',
    apple:
      'For files that the app opens with XVP’s own reader. By default, ASS subtitles show as simple text.',
    android:
      'Alignment, position, bold, italic, underline and strike-through. No custom colors, embedded fonts or animation.',
  },
  'PGS, DVD and DVB bitmap subtitles': {
    web: 'For tracks inside a file. Live MPEG-TS streams do not show picture subtitles.',
    android: 'For tracks inside a file. Live MPEG-TS streams do not show picture subtitles.',
  },
  'Vertical text, regions and collision handling': {
    web: 'Vertical text works in WebVTT, not in TTML. In a crowded picture, captions can still overlap.',
    apple:
      'WebVTT supports vertical text. TTML does not. WebM and Matroska cues keep their positions but lose named regions.',
    android:
      'WebVTT supports vertical text. TTML does not. WebM and Matroska cues keep their positions but lose named regions.',
  },
  'TTML and IMSC subtitle rendering': {
    web: 'Text only. No pictures or animation.',
    apple:
      'Text with bold, italic, underline, strike-through and positions. No colors, fonts or image subtitles.',
    android:
      'Text with its position and with bold, italic, underline and strike-through. No colors or fonts, and no subtitles stored as images.',
  },
  'Explicit CEA-608 and CEA-708 selection': {
    web: 'For HLS streams that announce them, shown as plain text. Not for DASH or files.',
    apple:
      'For HLS streams that announce them. Other video needs an option that decodes in software. Shown as plain text.',
    android:
      'For HLS streams that announce them, shown as plain text. Not for DASH, live MPEG-TS or files.',
  },
  'Simultaneous subtitle tracks': {
    web: 'One separate file beside one track of the video.',
    apple: 'The second track must be a separate text file. It has its own delay.',
    android: 'The second one has to be a separate file.',
  },
  'Accessible controls and focus validation': { web: review, apple: review, android: review },
  'Picture in Picture': {
    web: 'Through the browser. Not every browser offers it, and Chromium leaves out the subtitles of HLS and DASH there.',
    ios: 'Text subtitles work with the engine and the separate reader. The engine also shows bitmap subtitles.',
    macos:
      'Text subtitles work with the engine and the separate reader. The engine also shows bitmap subtitles.',
    tvos: 'For video that AVPlayer plays, which the app can ask for.',
  },
  'Audio focus and interruption handling': {
    web: 'Follows the browser when it pauses a stream or stops the sound. It does not lower the sound or start again by itself.',
  },
  'Pause on audio route loss': {
    web: 'When the app chose the output through XVP and asks for it, in browsers that report the loss.',
  },
  'Background audio and playback restoration': {
    web: 'Keeps playing while the browser lets the page run. The finished player pauses a video on phones, but not a song.',
  },
  'Lock screen and system media commands': {
    web: 'Browsers may hide system controls for files. On macOS, video in the foreground uses the player’s timeline. Background playback and Picture in Picture still report the position to the system.',
  },
  'Fullscreen playback': {
    apple:
      'The app shows the player over the whole screen itself. The built-in controls have no button for it.',
    android:
      'The controls have the button. Your app resizes the player and hides the bars of the system.',
  },
  'Configurable shortcuts and gestures': {
    apple:
      'The controls have fixed keys. Your own keys and gestures need the older view and XVP’s own reader.',
    android:
      'The app sets how far a double tap goes and how fast a resting finger plays, and turns keys and swipes on or off. Single keys cannot change.',
  },
  'AirPlay and Google Cast controls': {
    web: 'For public MP4 files, through the browser. Not for HLS, DASH, DRM or addresses with a query.',
    ios: 'AirPlay has a button. Sound goes to any speaker, video only when AVPlayer plays it, which Player can turn to by itself. No Google Cast.',
    macos: 'An AirPlay button for video in AVPlayer, in the older XVPPlayer. No Google Cast.',
  },
  'Remote renderer discovery and pairing': {
    web: 'For public MP4 files, through the browser’s own picker.',
    apple: 'XVP can tell that another screen is near. Pairing is up to the app.',
  },
  'Route handoff and playback continuity': {
    web: 'Between this device and a receiver for public MP4 files, not for streams.',
    apple:
      'In the older XVPPlayer, for videos with a fixed length. The app carries the messages between the devices.',
    android:
      'XVP knows the item, the place and the speed. Your app takes them to the other device.',
  },
  'Watch parties and synchronized viewing': {
    web: 'For files, not for streams. The app sends the state between viewers.',
    apple:
      'In the older XVPPlayer, for videos with a fixed length. The app needs a server for the messages.',
  },
  'Playback capability queries before opening': {
    apple:
      'By reading the file’s tracks first, or by decoding a first piece of a local file or a DASH stream. No such test for HLS.',
  },
  'Raw frame and PCM callbacks': {
    web: 'For files, up to five minutes in each call. Not for streams.',
    apple:
      'For files on the device and clear DASH, apart from playback. Not for HLS or what is playing.',
    android: 'Pictures, through an ImageReader of your app. Not the sound.',
  },
  'Headless decode without a display': {
    web: 'For files, up to five minutes in each call. Not for streams.',
    apple: 'For files on the device and clear DASH. Not for HLS or files on a server.',
    android:
      'Pictures go to an ImageReader as they play, and small ones come from any time in a file. No decoding faster than playback, and no sound.',
  },
  'Pluggable filters and custom rendering': {
    web: 'For files, not for streams.',
    apple:
      'Your own filter works on a second picture, in the older XVPPlayer. The main one has colors, rotation and zoom.',
  },
  'Redacted support reports and traces': {
    apple: 'Player gives statistics and events. The finished report is in the older XVPPlayer.',
  },
  'Stable versioned SDK and migration policy': { web: pinned, apple: pinned, android: pinned },
}

const rows = data.sections.flatMap(({ rows: found }) => found)
for (const name of Object.keys(limits))
  assert(
    rows.some(([feature]) => feature === name),
    `No feature is called “${name}”`,
  )

/** Why a cell is not a plain yes, in one or two sentences. */
export function reason(feature, value, id) {
  const state = stateOf(value)
  if (state === 'works' || state === 'planned') return ''
  const side = ['ios', 'macos', 'tvos'].includes(id) ? 'apple' : id
  const text = limits[feature]?.[id] ?? limits[feature]?.[side]
  if (state === 'unchecked' && !text)
    return 'An older note says that this works, at least in part. We have not confirmed it yet.'
  assert(text, `Explain the limit of ${feature} on ${id}`)
  return text
}

// Other names that people search for.
const aliases = {
  'Commercial DRM and license renewal': 'Widevine PlayReady FairPlay',
  'Temporary protected playback': 'Widevine PlayReady FairPlay EME Clear Key',
  'Hardware-protected output and HDCP': 'DRM',
  'Offline licenses': 'DRM Widevine FairPlay',
  'AirPlay and Google Cast controls': 'Chromecast',
  'Remote renderer discovery and pairing': 'Chromecast cast',
  'Picture in Picture': 'PiP',
  'Lock screen and system media commands': 'MediaSession notification',
  'Automatic adaptive bitrate': 'ABR quality',
  'Manual rendition selection': 'quality resolution',
  'File version checks on HTTP ranges': 'ETag stale cache',
  'Low-latency HLS parts and reloads': 'LL-HLS EXT-X-RENDITION-REPORT',
  'Scrub previews and trick-play tracks': 'DASH trickmode trick-mode HLS I-frame',
  'Low-latency DASH': 'LL-DASH',
  'HLS interstitial ad breaks': 'advertising SGAI',
  'Events and SCTE-35 in HLS and DASH manifests': 'EventStream daterange ad markers splice',
  'Titles and data for a whole HLS stream': 'EXT-X-SESSION-DATA',
  'HLS on demand and live': 'm3u8',
  'DASH on demand and live': 'mpd',
  'Matroska and WebM': 'mkv',
  'MPEG-TS, MPEG-PS and VOB files': 'm2ts mpg',
  'AC-3, E-AC-3, DTS and TrueHD decode': 'Dolby Digital Atmos',
  'Spatial and object-based audio': 'Atmos',
  'Quality of experience event export': 'QoE analytics',
  'Reconnect and stall statistics': 'analytics buffering',
  'Styled ASS / SSA with embedded fonts': 'libass',
  'External Blu-ray subtitles (.sup)': 'PGS HDMV bitmap picture subtitles',
  'Playback rate from 0.25× to 3×': 'speed',
  'Hardware decode when available': 'GPU acceleration',
  'Watch parties and synchronized viewing': 'SharePlay',
  'Release packages from one command': 'archive distribution',
  'Explicit CEA-608 and CEA-708 selection': 'closed captions CC',
  '360° and stereoscopic viewing': 'VR 3D panorama',
  'Local timeshift buffer and instant replay': 'DVR rewind',
}
for (const name of Object.keys(aliases))
  assert(
    rows.some(([feature]) => feature === name),
    `No feature is called “${name}”`,
  )

export const areas = data.sections.map(({ id, title, rows: found }) => ({
  id,
  title,
  items: found.map(([feature, ...values]) => ({
    feature,
    also: aliases[feature] ?? '',
    cells: values.map((value, at) => ({
      platform: ids[at],
      name: data.platforms[at],
      state: stateOf(value),
      reason: reason(feature, value, ids[at]),
    })),
  })),
}))

const list = (names) => names.join(', ').replace(/, ([^,]+)$/, ' and $1')

/** Platforms that share a reason are named together. */
function explain(cells) {
  const groups = Map.groupBy(
    cells.filter((cell) => cell.reason),
    (cell) => cell.reason,
  )
  return [...groups].map(
    ([text, shared]) =>
      `<div data-for="${shared.map(({ platform }) => platform).join(' ')}"><dt>${shared.length === ids.length ? 'All five' : list(shared.map(({ name }) => name))}</dt><dd>${text}</dd></div>`,
  )
}

const row = ({ feature, also, cells }) => {
  const why = explain(cells)
  const name = why.length
    ? `<details><summary>${feature}</summary><dl>${why.join('')}</dl></details>`
    : feature
  return `<tr role="row" data-row${also ? ` data-also="${also}"` : ''}><th scope="row" role="rowheader">${name}</th>${cells
    .map(
      ({ platform, state }) =>
        `<td role="cell" data-on="${platform}" data-state="${state}"><span class="state ${state}"><span>${words[state]}</span></span></td>`,
    )
    .join('')}</tr>`
}

const table = ({
  id,
  title,
  items,
}) => `<section class="area" id="${id}" aria-labelledby="${id}-title">
  <h3 id="${id}-title">${title}</h3>
  ${id === 'formats' ? '<p>One line here can stand for several formats. <a href="/formats/">Look up a single one</a>.</p>' : ''}
  <table class="matrix" role="table" aria-labelledby="${id}-title">
    <colgroup><col><col><col><col><col><col></colgroup>
    <thead role="rowgroup"><tr role="row"><th scope="col" role="columnheader"><span>Feature</span></th>${data.platforms.map((name, at) => `<th scope="col" role="columnheader" data-on="${ids[at]}"><span>${name}</span></th>`).join('')}</tr></thead>
    <tbody role="rowgroup">${items.map(row).join('')}</tbody>
  </table>
</section>`

const index = `<ol>${areas.map(({ id, title, items }) => `<li><a href="#${id}">${title} <span data-count="${id}">${items.length}</span></a></li>`).join('')}</ol>`

// How an address names a state.
const named = { yes: 'works', some: 'limited', planned: 'planned', unchecked: 'unchecked' }

// One tick for each feature. The bar is drawn by styles from the four counts.
const standing = coverage.map(({ name, full, some, planned, unchecked }, at) => {
  const id = ids[at]
  const link = (state, count) =>
    `<a href="?platform=${id}&amp;status=${state}#matrix" aria-label="${name}: ${count} ${words[named[state]].toLowerCase()}">${count}</a>`
  return `<tr role="row"><th scope="row" role="rowheader"><a href="/platforms/${id}/">${name}</a></th>
    <td role="cell"><div class="reach"><span class="visually-hidden">${full + some} of ${featureCount}</span><span class="ticks" aria-hidden="true" style="--all:${featureCount}">${[
      ['works', full],
      ['limited', some],
      ['planned', planned + unchecked],
    ]
      .map(([state, count]) => `<i class="${state}" style="--count:${count}"></i>`)
      .join('')}</span></div></td>
    <td role="cell">${link('yes', full)}</td><td role="cell">${link('some', some)}</td><td role="cell">${link('planned', planned)}</td><td role="cell">${link('unchecked', unchecked)}</td></tr>`
})

const choices = [['', 'Any state'], ...Object.entries(named)]

export const platformChoices = (label = 'Platform') =>
  `<fieldset class="segments platforms"><legend class="visually-hidden">${label}</legend>${[
    ['', 'All'],
    ...data.platforms.map((name, at) => [ids[at], name]),
  ]
    .map(
      ([value, name]) =>
        `<label><input type="radio" name="platform" value="${value}"${value ? '' : ' checked'}>${name}</label>`,
    )
    .join('')}</fieldset>`

const page = {
  title: 'Features',
  description: `All ${featureCount} features of XVP on the web, macOS, iOS, tvOS and Android: what works, what works with limits, and what is planned.`,
  styles: ['/pages/features.css'],
  scripts: ['/matrix.js'],
  className: 'features',
  body: `<div class="page-top wrap">
  <p class="trail"><a href="/platforms/">Platforms</a></p>
  <h1>Features</h1>
  <p>One list of ${featureCount} features, the same for every platform. Where something has a limit, the list says exactly what it is.${note('features', 'How we keep this list', `Checked against the code on ${checked}. Our tests for iOS, tvOS and Android ran in simulators and emulators. A feature works when an app can use it today, also when the browser or the system does the work, or when the app has to turn it on. It has limits when it covers only some cases, needs something extra or is not proven yet. Not checked means that the entry comes from an older note, and we have not confirmed it.`)}</p>
</div>

<section class="wrap" aria-labelledby="standing-title">
  <h2 class="visually-hidden" id="standing-title">How far along each platform is</h2>
  <table class="standing" role="table" aria-labelledby="standing-title">
    <thead role="rowgroup"><tr role="row"><th scope="col" role="columnheader"><span class="visually-hidden">Platform</span></th><th scope="col" role="columnheader"><span>Each line is one feature</span></th>${Object.keys(
      words,
    )
      .map(
        (state) =>
          `<th scope="col" role="columnheader"><span class="state ${state}">${words[state]}</span></th>`,
      )
      .join('')}</tr></thead>
    <tbody role="rowgroup">${standing.join('')}</tbody>
  </table>
</section>

<section class="chapter wrap" id="matrix" aria-labelledby="matrix-title">
  <div class="chapter-head split">
    <h2 id="matrix-title">All features</h2>
    <p>Open a row to read its exact limits. <span class="scripted">Choose a platform to read all of its limits at once.</span></p>
  </div>
  <div class="indexed" data-matrix>
    <nav class="index" aria-label="Areas">${index}</nav>
    <details class="index-small"><summary>Areas</summary>${index}</details>
    <div class="indexed-body">
      <form class="tools" role="search" aria-label="Features">
        <div class="filters">
          <fieldset class="segments"><legend class="visually-hidden">State</legend>${choices
            .map(
              ([value, state], at) =>
                `<label><input type="radio" name="status" value="${value}"${at ? '' : ' checked'}>${at ? `<span class="state ${state}">${words[state]}</span>` : state}</label>`,
            )
            .join('')}</fieldset>
          <p class="found"><span role="status">${featureCount} features</span> <button type="reset" class="clear" hidden>Clear</button></p>
        </div>
        <div class="bar">
          <input class="field" type="search" name="q" aria-label="Search features" placeholder="Search features" autocomplete="off" spellcheck="false" enterkeyhint="search">
          ${platformChoices()}
        </div>
      </form>
      <div class="areas">
      ${areas.map(table).join('\n')}
      </div>
      <p class="nothing lead" hidden>No feature matches. <button type="button" class="clear">Clear the filters</button></p>
    </div>
  </div>
</section>

<section class="chapter wrap" aria-labelledby="meanings-title">
  <div class="chapter-head"><h2 id="meanings-title">What the marks mean</h2></div>
  <dl class="facts">
    <div><dt><span class="state works">Works</span></dt><dd>You can use it today, with no limit that we know of. XVP, the browser or the system does the work.</dd></div>
    <div><dt><span class="state limited">Works with limits</span></dt><dd>It covers some cases, needs something extra, or is not proven yet. The row says which.</dd></div>
    <div><dt><span class="state planned">Planned</span></dt><dd>Not there yet. The <a href="/platforms/roadmap/">roadmap</a> says what comes first.</dd></div>
    <div><dt><span class="state unchecked">Not checked</span></dt><dd>An older note says that it works. We have not confirmed it against the code or with a test.</dd></div>
    <div><dt>XVP’s own reader</dt><dd>On Apple, the system player opens what it can. XVP reads and decodes the rest itself, when it has to. A few features exist only in XVPPlayer, the older player of the package.</dd></div>
    <div><dt>The add-on for FFmpeg</dt><dd>On Android, XVP is small because it leaves out rare formats. An app that needs them adds xvp-android-ffmpeg, and XVP finds it by itself.</dd></div>
    <div><dt>Windows and Linux</dt><dd>Native ports are planned. Until then, both can use the web player, so read the Web column.</dd></div>
  </dl>
</section>
`,
}

export default { 'platforms/features': page }
