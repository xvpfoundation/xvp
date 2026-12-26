// The feature matrix. States and counts come from features.json. The words that
// explain a limit live here, because the data only says that there is one.
import { strict as assert } from 'node:assert'
import { readFileSync } from 'node:fs'
import { checked, coverage, featureCount } from '../features.mjs'
import { latest } from '../data/releases.mjs'
import { note } from '../lib/ui.mjs'

const data = JSON.parse(readFileSync(new URL('../features.json', import.meta.url), 'utf8'))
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

// What a word in the data means where no row below says more. A pair is for the
// platforms on the left; a string is for every platform.
const generic = {
  Reader: 'For what XVP’s own reader plays, which an app can ask for. Not for HLS.',
  Files: 'For files, not for streams.',
  Gateway: 'Needs a gateway, run by your service, that turns the feed into an HTTP stream.',
  'Opt-in': 'Off until the app turns it on.',
  'HLS, DASH': 'For HLS and DASH streams.',
  Adaptive: 'For streams that change quality as they play, such as HLS and DASH.',
  'HTTP(S)': 'For lists loaded from a web address.',
  Browser: 'Through the browser, so it depends on the browser and the device.',
  AVPlayer: 'Played by AVPlayer, Apple’s own player.',
  FFmpeg: 'With the add-on for FFmpeg, which is one more dependency.',
  VideoToolbox: 'Through VideoToolbox, Apple’s interface to the hardware decoders.',
  MediaCodec: 'Through MediaCodec, Android’s interface to the hardware decoders.',
  Paused: 'While playback is paused.',
  SwiftPM: 'A Swift package.',
  Gradle: 'A Gradle library.',
  'ES module': 'A JavaScript module with TypeScript types.',
  'Keyboard and touch':
    'The XVP player’s controls are made for a keyboard and a pointer, and for touch.',
  'Keyboard and trackpad':
    'The XVP player’s controls are made for a keyboard and a pointer, with gestures for the trackpad.',
  Touch: 'The XVP app’s controls are made for touch.',
  Remote: 'The XVP app’s controls are made for the remote.',
  'Touch, keys and remote':
    'The XVP app’s controls work with touch, with a keyboard and with the remote of a TV.',
}
const system = {
  web: 'Through the browser, so it depends on the browser and the device.',
  apple: 'Handled by AVPlayer, Apple’s own player.',
}
// Rows about formats: the same word says which side decodes.
const decoded = {
  apple: 'Read and decoded by XVP’s own reader, because Apple’s decoders do not take it.',
}

const clips = 'For 2 to 32 short audio clips on the device, joined ahead of time.'
const review =
  'Labels, order and keys are in place. A full review with screen readers is still to come.'
const pinned = `Version ${latest.version}. Interfaces can still change before 1.0, so pin the exact version.`
const parts =
  'For parts in fragmented MP4. Streams with MPEG-TS or AES-128 parts play from whole segments.'
const indexes =
  'Templates, lists and recordings with a byte index. The manifest has to say where the index is.'
const periods =
  'Periods have to follow each other without gaps, with the same languages and tracks.'
const kept = 'For HLS and DASH. Keeps between 5 and 120 seconds, 25 unless you change it.'
const keys = 'The app supplies the license. Not tested with a commercial service.'
const addon = 'the add-on for FFmpeg'
// Exact limits, from the SDK guides and the code. `apple` stands for iOS, macOS
// and tvOS where they share one answer.
const limits = {
  'Servers without range support': {
    web: 'Files up to 64 MiB. A larger file needs a server that can send parts of it.',
    apple: 'Files up to 64 MiB. A larger file can play from start to end, without seeking.',
    android: 'Files up to 64 MiB. A larger file needs a server that can send parts of it.',
  },
  'Per-source timeout controls': {
    apple: 'For what XVP’s own reader loads, from 0.1 to 15 seconds.',
  },
  'Proxy configuration and cookie storage': {
    web: 'Through a reverse proxy that you run. The browser keeps the cookies.',
    apple:
      'XVP uses the cookies of the app and the proxy of the system. You cannot set others for one player.',
    android:
      'XVP uses the proxy of the device and the cookies of the app. Others for one player need a loader of your own.',
  },
  'Origin allowlists and redirect controls': {
    apple: 'XVP never follows HTTPS to HTTP. You cannot set a list of servers.',
  },
  'Offline downloads': {
    tvos: 'For files up to 64 MiB, which the system can delete at any time.',
  },
  'Low-latency HLS parts and reloads': {
    web: parts,
    apple: parts,
    android: parts,
  },
  'DASH timelines, lists and byte indexes': {
    web: indexes,
    apple: indexes,
    android: `${indexes} No segments in WebM.`,
  },
  'DASH across periods': {
    web: periods,
    apple: periods,
    android: periods,
  },
  'Low-latency DASH': {
    web: 'For fragmented MP4 sent in chunks, without DRM. Safari plays sound once a whole segment is in.',
    apple: 'For fragmented MP4 sent in chunks, without DRM.',
    android: 'For fragmented MP4 sent in chunks, without DRM.',
  },
  'Seamless discontinuities and codec changes': {
    web: 'Needs a new initialization segment, and a browser that can switch between the two codecs.',
    apple: 'Needs a new initialization segment, and a device that decodes both codecs.',
    android: 'Needs a new initialization segment, and a device that decodes both codecs.',
  },
  'Local timeshift buffer and instant replay': {
    web: kept,
    apple: kept,
    android: `${kept} Radio and live MPEG-TS keep up to five minutes.`,
  },
  'Temporary protected playback': {
    web: `Through Encrypted Media Extensions, the browser’s protected playback. ${keys}`,
    apple: `For HLS in AVPlayer, with the app’s own key session. ${keys}`,
  },
  'Commercial DRM and license renewal': {
    web: `Through the browser’s protected playback. ${keys}`,
    apple: `FairPlay, for HLS in AVPlayer. ${keys}`,
  },
  'Hardware-protected output and HDCP': {
    web: 'You can ask for a minimum HDCP version. The license has to enforce it.',
    apple: 'XVP reports when the system hides the picture. The license has to enforce it.',
  },
  'Offline licenses': {
    web: 'Through the browser’s stored licenses. The app keeps their IDs and saves the media.',
  },
  'AVI, ASF, WMV and FLV': { android: `AVI and FLV. ASF and WMV need ${addon}.` },
  'Ogg, RealMedia and DV': { android: `Ogg. RealMedia and DV need ${addon}.` },
  AV1: {
    android: `Where the device has a decoder for it, as from Android 10 on. Elsewhere it needs ${addon}.`,
  },
  'MPEG-1, MPEG-2, MPEG-4 Part 2 and H.263': {
    android: 'H.263 needs a device that decodes it. XVP brings its own decoders for the others.',
  },
  'WMV, MJPEG and Cinepak': { android: `MJPEG. WMV and Cinepak need ${addon}.` },
  'VVC / H.266': { web: 'In MP4 files.' },
  AV2: { web: 'In files, at standard definition. Larger pictures play with dropped frames.' },
  'FLAC, ALAC, WavPack and TTA': { android: `FLAC and ALAC. WavPack and TTA need ${addon}.` },
  'AC-3, E-AC-3, DTS and TrueHD decode': {
    android: `AC-3 and E-AC-3. DTS and TrueHD need ${addon}.`,
  },
  'WMA, PCM and ADPCM': {
    android: `PCM, and the ADPCM of IMA and Microsoft. WMA, other ADPCM and surround PCM from discs need ${addon}.`,
  },
  'AMR-NB, AMR-WB, GSM, GSM MS, G.722 and Speex': {
    android: `AMR, on a device that decodes it. The others need ${addon}.`,
  },
  'Common formats without FFmpeg': {
    web: '12 of our 24 test files play in full and 3 without sound, in Chrome on a Mac. 9 still need FFmpeg.',
    apple:
      '12 of our 24 test files play in full on a Mac with XVP’s readers and Apple’s decoders. The package still brings FFmpeg for the rest.',
    android:
      'The SDK has no FFmpeg in it. ProRes, WMV, DTS and other rare formats need the add-on that brings it.',
  },
  'Frame-accurate seeking across codecs': {
    web: 'Correct in our tests. Not yet proven for every codec.',
    apple:
      'Correct in our tests. Not yet proven for every codec, and some files lack the timestamps for it.',
    android:
      'Not yet proven for every codec and device. We have checked it only in an emulator so far.',
  },
  'Reverse playback': { apple: 'For videos on the device, without sound.' },
  'Scrub previews and trick-play tracks': {
    web: 'For files, HLS image and I-frame playlists, and DASH tiles. Not for encrypted streams.',
    apple:
      'For files, HLS image and I-frame playlists, and DASH tiles, or with pictures from the app.',
    android: 'For files, HLS image and I-frame playlists, and DASH tiles.',
  },
  'Skip silence': { apple: 'For files on the device with one mono or stereo track.' },
  'Shuffle and saved queues': {
    web: 'Shuffle works. Saving a queue is up to the app.',
    android: 'Shuffle works. Saving a queue is up to the app.',
  },
  'Gapless transitions and preloading': {
    web: `${clips} In an ordinary queue, the start of the next item loads ahead of time, and a short pause remains.`,
    apple:
      'Between items that the engine of XVP plays. An item that needs AVPlayer or FFmpeg and a live stream start anew.',
    android:
      'If the next item has the same format. Another format, an ad, a clip, a live stream or a slow network can bring a short pause.',
  },
  Crossfade: {
    web: `${clips} A fade lasts up to 5 seconds.`,
    apple: `${clips} A fade lasts up to 5 seconds.`,
  },
  'Track inventory and language tags': {
    web: 'For files, HLS and DASH. A file that the browser plays by itself may not list its tracks.',
    android: 'For files and streams. Live MPEG-TS lists only the tracks that play.',
  },
  'Timed ID3, ICY and event metadata': {
    web: 'Events in fragmented MP4 streams and titles from MP3 radio. Not ID3 inside MPEG-TS.',
    apple: 'Titles in HLS, events in DASH and titles from MP3 radio, in the older XVPPlayer.',
    android:
      'Date ranges in HLS and the titles of radio stations. Not ID3 or events inside the segments of a stream.',
  },
  'Events and SCTE-35 in HLS and DASH manifests': { web: 'Not for films with DRM.' },
  '4K files': {
    android: 'XVP hands them to the decoder of the device. We have not tried it on a real one yet.',
  },
  'FFmpeg software decode': {
    web: 'Runs as WebAssembly, and loads only when a file needs it.',
    apple: 'Part of XVP’s own reader.',
  },
  'Force software decoding': {
    web: 'For files. The browser decodes streams.',
    apple: 'For files and DASH.',
    android: 'Where Android or XVP has a software decoder for the format.',
  },
  'Interlaced input': {
    web: 'Plays with both fields in one picture, unless the app turns deinterlacing on.',
    apple: 'Plays with both fields in one picture, unless the app turns deinterlacing on.',
    android: 'Plays with both fields in one picture. Deinterlacing is still to come.',
  },
  'Selectable deinterlacing and inverse telecine': {
    apple: 'For files that can seek, decoded in software.',
  },
  'Aspect ratio override': {
    android:
      'No setting for a ratio. The picture can stretch to a view that has the shape you want.',
  },
  'Rotation, mirroring, zoom and pan': {
    android:
      'Follows the rotation stored in the file. In full screen, two fingers zoom in until the picture fills the display.',
  },
  '10-bit picture path': {
    web: 'Full depth in Chromium on an HDR display. Elsewhere the picture is tone mapped.',
    apple: 'XVP hands 10-bit pictures to the system. We have not measured them on a display.',
    android: 'XVP hands 10-bit pictures to the system. We have not tried it on a real display yet.',
  },
  'HDR10 and HLG output validation': {
    web: 'Full brightness in Chromium on an HDR display. Elsewhere the picture is tone mapped.',
  },
  'Dolby Vision and HDR10+ validation': {
    web: 'Profiles 7, 8.1 and 8.4 show their standard HDR picture. Profile 5 is converted in software.',
  },
  'Color profiles and calibrated output': {
    web: 'P3 color in Chromium. Calibrated output is not certified.',
  },
  'Snapshot of current picture': {
    apple: 'At any time if Apple’s decoders play the video. Otherwise while it is paused.',
  },
  'Display refresh matching': {
    web: 'XVP reports the best rate for a video. A browser cannot change the display.',
    ios: 'XVP asks the system to draw in step with the video, for files that it reads.',
    macos: 'XVP asks the system to draw in step with the video, for files that it reads.',
    tvos: 'On the full screen, following the Match Content setting of the Apple TV.',
    android:
      'XVP tells Android the frame rate. A TV changes for a long film, if the viewer allows that in its settings.',
  },
  'GPU scaling and custom shaders': {
    apple: 'On a second picture, up to 4,096 pixels wide. The main picture does not change.',
  },
  'End-to-end zero-copy hardware path': {
    web: 'For HDR and wide color in Chromium. The app can turn it on for other video.',
    apple: 'For what Apple’s decoders play. XVP never touches the decoded picture.',
    android: 'For what the decoders of the device play. XVP never touches the decoded picture.',
  },
  '360° and stereoscopic viewing': {
    apple: 'On a second picture, in standard range. The main picture stays flat.',
  },
  'External displays and independent outputs': {
    web: 'Up to two more pictures of a file, without controls or subtitles.',
    apple: 'One more picture, for files that XVP reads.',
    android: 'The picture can move to a second display. It is in one place at a time.',
  },
  'Audio selection during playback': {
    web: 'For files, and for HLS and DASH with separate audio. Not when sound is mixed into the video.',
    android:
      'For files, and for streams with separate audio. Live MPEG-TS plays its first audio track.',
  },
  'Manual audio delay': { apple: 'Up to 200 ms either way.' },
  'Ten-band EQ and presets': {
    web: 'For sound that XVP plays itself, through Web Audio.',
    android: 'Ten bands for everything that plays. Presets are up to the app.',
  },
  'Multichannel PCM output': {
    web: 'XVP decodes every channel. The browser decides how many reach the output, often two.',
    apple: '5.1 for files that XVP reads, when the app turns it on.',
    android: 'XVP decodes every channel. Android decides how many reach the output.',
  },
  'Pitch preservation at different speeds': {
    apple: 'Handled by Apple’s audio system.',
    android: 'Handled by Android’s audio system.',
  },
  'Spatial and object-based audio': {
    web: 'Places up to eight channels around the listener. No Dolby Atmos objects or head tracking.',
    apple: 'For files up to 12 seconds on headphones. No Dolby Atmos objects or head tracking.',
  },
  'App-selected audio output device': {
    ios: 'Among the outputs that iOS offers to the app. AirPlay has its own button.',
  },
  'Route latency compensation': {
    apple: 'For recordings that XVP reads, up to 200 ms.',
    android: 'As exact as what Android says about the delay of the output.',
  },
  'Styled ASS / SSA with embedded fonts': {
    web: 'Fonts, color, size and position. No outlines, karaoke or animation.',
    apple: 'In files that XVP reads, drawn in full by libass.',
    android:
      'The words, with bold, italic, underline and strike-through. No positions, colors, fonts or animation.',
  },
  'PGS, DVD and DVB bitmap subtitles': {
    web: 'For tracks inside a file.',
    android: 'For tracks inside a file.',
  },
  'Bold, italic, underline and strike-through': {
    web: 'For text subtitles, not for those stored as pictures.',
  },
  'Horizontal WebVTT cue positioning': {
    apple: 'Positions in percent, with alignment.',
    android: 'For streams and separate files. Subtitles inside a file lose their positions.',
  },
  'Vertical text, regions and collision handling': {
    web: 'In a crowded picture, captions can still cover part of each other.',
    apple: 'For WebVTT files that the app adds. Not in Picture in Picture or snapshots.',
    android:
      'For WebVTT in streams and separate files. In a crowded picture, captions can still cover part of each other.',
  },
  'TTML and IMSC subtitle rendering': {
    web: 'Text only. No pictures or animation.',
    apple: 'Text only, with bold, italic, underline and strike-through.',
    android: 'Text only, with bold, italic, underline and strike-through.',
  },
  'Explicit CEA-608 and CEA-708 selection': {
    web: 'For HLS streams that announce them, shown as plain text.',
    apple: 'For HLS streams that announce them and video decoded in software, as plain text.',
    android: 'For HLS streams that announce them, shown as plain text.',
  },
  'Forced tracks and language preferences': {
    web: 'Subtitles stay off until someone picks a track, even a forced one.',
  },
  'Simultaneous subtitle tracks': {
    web: 'One separate file beside one track of the video.',
    android: 'The second one has to be a separate file.',
  },
  'Screen-reader text for active captions': {
    web: 'For text subtitles, when the app turns it on.',
    apple: 'For text subtitles, not for those stored as pictures.',
    android: 'For text subtitles, not for those stored as pictures.',
  },
  'Audio description selection by role': { web: 'For complete described mixes in HLS and DASH.' },
  'Accessible controls and focus validation': { web: review, apple: review, android: review },
  'Picture in Picture': {
    web: 'Through the browser. Not every browser offers it.',
    ios: 'Through AVKit, Apple’s player interface. Subtitles stay in the app.',
    macos: 'Through AVKit, Apple’s player interface. Subtitles stay in the app.',
    tvos: 'For video that AVPlayer plays, which the app can ask for.',
  },
  'Audio focus and interruption handling': {
    macos: 'XVP handles the Mac going to sleep and waking up.',
  },
  'Pause on audio route loss': {
    web: 'When the app chose the output and asks for it.',
    macos: 'When the app chose the output. Otherwise playback moves with the system.',
  },
  'Background audio and playback restoration': {
    web: 'Up to the browser. A page that it freezes stops.',
    apple:
      'The sound goes on if the app has the background mode for audio. The picture comes back with the app.',
    android:
      'With the library xvp-android-session. It can also go on after a restart of the phone.',
  },
  'Fullscreen playback': {
    web: 'Through the browser.',
    ios: 'In the XVP app, not yet in the SDK.',
    macos: 'Through the system’s own full screen.',
    tvos: 'Through the system’s own full screen.',
    android:
      'The controls have the button. Your app gives the player the room and hides the bars of the system.',
  },
  'Configurable shortcuts and gestures': {
    android:
      'The app sets how far a double tap goes and how fast a resting finger plays, and turns keys and swipes on or off. Single keys cannot change.',
  },
  'AirPlay and Google Cast controls': {
    apple: 'AirPlay, for video in AVPlayer. Google Cast is up to the app.',
  },
  'Remote renderer discovery and pairing': {
    web: 'Through the browser’s own picker.',
    apple: 'XVP can tell that another screen is near. Pairing is up to the app.',
  },
  'Route handoff and playback continuity': {
    android:
      'XVP knows the item, the place and the speed. Your app takes them to the other device.',
  },
  'Rendered and dropped frame counters': {
    apple: 'Not for everything that plays in AVPlayer.',
  },
  'Playback capability queries before opening': {
    web: 'Hints from the browser. Only playing a file can prove it.',
    apple: 'By reading the file’s tracks first. Only playing a file can prove it.',
    android: 'By reading the file’s tracks first. Only playing a file can prove it.',
  },
  'Raw frame and PCM callbacks': {
    android: 'Pictures, through an ImageReader of your app. Not the sound.',
  },
  'Headless decode without a display': {
    android:
      'Pictures go to an ImageReader as they play, and small ones come from any time in a file.',
  },
  'Pluggable filters and custom rendering': {
    apple:
      'Your own filter on a second picture. The main one has brightness, contrast and saturation.',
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
export function reason(feature, value, id, area) {
  const state = stateOf(value)
  if (state === 'works' || state === 'planned') return ''
  const own = limits[feature]
  if (state === 'unchecked' && !own?.[id])
    return /^(Yes|System)$/.test(value.claim)
      ? 'An older note says that this works. We have not confirmed it yet.'
      : 'An older note says that this works in part. We have not confirmed it yet.'
  const side = ['ios', 'macos', 'tvos'].includes(id) ? 'apple' : id
  const text =
    own?.[id] ??
    own?.[side] ??
    (value === 'System' ? system[side] : undefined) ??
    (value === 'Reader' && area === 'formats' ? decoded[side] : undefined) ??
    generic[value]
  assert(text, `Explain “${value}” for ${feature} on ${id}`)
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
  'Low-latency HLS parts and reloads': 'LL-HLS',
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
  'Playback rate from 0.5× to 2×': 'speed',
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
      reason: reason(feature, value, ids[at], id),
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
  description: `All ${featureCount} features of XVP on the web, iOS, macOS, tvOS and Android: what works, what works with limits, and what is planned.`,
  styles: ['/pages/features.css'],
  scripts: ['/matrix.js'],
  className: 'features',
  body: `<div class="page-top wrap">
  <p class="trail"><a href="/platforms/">Platforms</a></p>
  <h1>Features</h1>
  <p>One list of ${featureCount} features, the same for every platform. Where something has a limit, the list says exactly what it is.${note('features', 'How we keep this list', `Checked against the code on ${checked}. Our tests for iOS, tvOS and Android ran in simulators and emulators. A feature has limits when it covers only some cases, when the app has to turn it on, or when the browser or the system does the work. Not checked means that the entry comes from an older note, and we have not confirmed it.`)}</p>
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
    <div><dt><span class="state works">Works</span></dt><dd>You can use it today, with no limit that we know of.</dd></div>
    <div><dt><span class="state limited">Works with limits</span></dt><dd>It covers some cases, waits for the app to turn it on, or relies on the browser or the system. The row says which.</dd></div>
    <div><dt><span class="state planned">Planned</span></dt><dd>Not there yet. The <a href="/platforms/roadmap/">roadmap</a> says what comes first.</dd></div>
    <div><dt><span class="state unchecked">Not checked</span></dt><dd>An older note says that it works. We have not confirmed it against the code or with a test.</dd></div>
    <div><dt>XVP’s own reader</dt><dd>On Apple, the system player opens what it can. XVP reads and decodes the rest itself, and some features exist only there.</dd></div>
    <div><dt>The add-on for FFmpeg</dt><dd>On Android, XVP is small because it leaves out rare formats. An app that needs them adds xvp-android-ffmpeg, and XVP finds it by itself.</dd></div>
    <div><dt>Windows and Linux</dt><dd>Native ports are planned. Until then, both can use the web player, so read the Web column.</dd></div>
  </dl>
</section>
`,
}

export default { 'platforms/features': page }
