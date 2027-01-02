/// <reference lib="esnext.disposable" preserve="true" />
/** Public, UI-independent ESM entry for xvp-web. */
import { changeLicense } from './eme'
import { prepareFiles } from './files'
import { inspectAudio, inspectVideo } from './output-query'
import { translated } from './labels'
import { version } from '../package.json'
import init from '../generated/xvp.js'
import { extract } from './extract'
import { assemble } from './sequence'
import { mediaURL, playbackSource } from './source'
import { protocolFor, readPlaylist as loadPlaylist } from './playlist'
import { requestPolicy } from './requests'
import { Library } from './downloads'
import { Session } from './session'
import { progress } from './progress'
import { setCodecAssets, setFFmpeg as allowFFmpeg, setSoundFont as useSoundFont } from './codecs'
import type { XvpError } from './errors.js'

export { XvpError, type ErrorCode } from './errors.js'

/** Version of the installed Web SDK, including a prerelease suffix when present. */
export const sdkVersion: string = version

/** The words of playback controls in one language, for buttons, status messages and screen readers.
 * {@link controlLabels} makes them. */
export interface ControlLabels {
  /** The canonical language tag of these words, for a `lang` attribute. */
  readonly language: string
  /** Accessible name of the whole player. */
  readonly player: string
  /** Accessible name of the area with the picture. `<xvp-player>` does not use it. */
  readonly output: string
  /** Accessible name of the group of controls. */
  readonly group: string
  /** Button that starts playback. */
  readonly play: string
  /** Button that pauses playback. */
  readonly pause: string
  /** Button that plays again after the end. */
  readonly replay: string
  /** Accessible name of the slider for the position. */
  readonly seek: string
  /** Name of the setting for the playback speed. */
  readonly speed: string
  /** Accessible name of the volume slider. */
  readonly volume: string
  /** Button that silences the sound. */
  readonly mute: string
  /** Button that brings the sound back. */
  readonly unmute: string
  /** Button that fills the screen. */
  readonly enterFullscreen: string
  /** Button that leaves the full screen. */
  readonly exitFullscreen: string
  /** Button that opens the floating window. */
  readonly enterPip: string
  /** Button that closes the floating window. */
  readonly exitPip: string
  /** Short badge of a live stream, such as `LIVE`. */
  readonly live: string
  /** Short text for the way back to the live edge, such as `Go live`. */
  readonly goLive: string
  /** Accessible name of the button that goes back to the live edge. */
  readonly jumpLive: string
  /** Button that shows the last five seconds of a live stream again. */
  readonly replayFive: string
  /** Stands where a title or a picture would be, for a source with sound only. */
  readonly audioOnly: string
  /** Invites people to drop a file on the player. */
  readonly drop: string
  /** Status while a source opens. */
  readonly loading: string
  /** Status while playback waits for data. */
  readonly buffering: string
  /** Status while a lost connection is made again. */
  readonly reconnecting: string
  /** Message when the floating window cannot open. */
  readonly pipUnavailable: string
  /** Message when the player cannot fill the screen. */
  readonly fullscreenUnavailable: string
  /** Message when a picture cannot be saved. */
  readonly snapshotFailed: string
  /** Label of the large button over the picture, such as `Play video`, or `Play audio` with
   * `audioOnly`. */
  surface(action: 'play' | 'pause' | 'replay', audioOnly: boolean): string
  /** The place on the timeline, such as `1:05 of 3:20`. Takes times that are formatted already. */
  position(current: string, duration: string): string
  /** The distance to the live edge, such as `0:30 from live`. Takes a time that is formatted
   * already. */
  fromLive(lag: string): string
}

/** Resolve transport text without mounting a player or starting the runtime. */
export function controlLabels(
  language = 'en',
  overrides: Partial<ControlLabels> = {},
): ControlLabels {
  return translated(language, overrides)
}

/** How to read a source.
 *
 * - `auto`: go by the ending of the URL path
 * - `file`: a file with an end, also MPEG-TS
 * - `hls`: an HLS playlist
 * - `dash`: a DASH or Smooth Streaming manifest
 * - `ts`: a continuous MPEG-TS stream, whose picture the browser decodes if it can
 * - `ts-wasm`: the same, always with software decoding
 * - `icy`: MP3 radio
 * - `playlist`: a list of channels, such as M3U
 */
export type Protocol = 'auto' | 'file' | 'hls' | 'dash' | 'ts' | 'ts-wasm' | 'icy' | 'playlist'

/** What the player does.
 *
 * - `idle`: there is no source
 * - `loading`: a source opens, or the picture of a seek while paused is on its way
 * - `paused`: ready, and not playing
 * - `playing`: time moves on
 * - `buffering`: it should play and waits for data
 * - `reconnecting`: the connection was lost, and the player tries again
 * - `ended`: the source played to its end
 * - `error`: the source failed, and the player no longer tries
 */
export type State =
  'idle' | 'loading' | 'paused' | 'playing' | 'buffering' | 'reconnecting' | 'ended' | 'error'

/** Where the licenses for one key system come from. */
export interface DrmSystem {
  /** The address of the license service, which gets the challenge of the key system as the body
   * of a POST request without cookies. Or a function that makes the exchange itself. */
  license:
    | string
    | URL
    | { url: string | URL; headers: HeadersInit }
    | ((
        challenge: Uint8Array,
        signal: AbortSignal,
        type: MediaKeyMessageType,
      ) => Promise<ArrayBuffer | ArrayBufferView>)
  /** The certificate, or its address. FairPlay needs one. */
  serverCertificate?: string | URL | ArrayBuffer | ArrayBufferView
  /** EME capability preferences for this title, in priority order. */
  configurations?: MediaKeySystemConfiguration[]
}

/** Source-scoped EME configuration. Playback uses temporary sessions by default.
 *
 * `systems` holds a license service per key system, and the first one that the browser has is
 * used. A title with a single key system can name it in `keySystem` instead. */
export type DrmOptions = {
  /** Require a usable CDM output policy before fetching the protected presentation. */
  minHdcpVersion?: '1.0' | '1.1' | '1.2' | '1.3' | '1.4' | '2.0' | '2.1' | '2.2' | '2.3'
  /** Deadline for each license exchange, including renewals and session update. Default 15000 ms. */
  licenseTimeoutMs?: number
  /** Load existing persistent licenses only. Never provisions missing sessions. */
  storedSessionIds?: readonly string[]
  /** Optional out-of-band initialization data for media without an in-band PSSH. */
  initData?: { type: string; data: Uint8Array }
} & (
  | { systems: Readonly<Record<string, DrmSystem>>; keySystem?: undefined }
  | (DrmSystem & { keySystem: string; systems?: undefined })
)

/** What {@link manageOfflineLicense} does. `acquire` stores a new license: `saveId` gets its opaque
 * ID and must store it before it resolves, and a rejection stops the request. `release` removes the
 * license that has this ID. */
export type OfflineLicenseRequest =
  | { action: 'acquire'; saveId(id: string, signal: AbortSignal): Promise<void> }
  | { action: 'release'; sessionId: string }

/** Explicitly provision or release one CDM license. Acquisition requires initData.
 * Persist the opaque ID before the first license update. Keep it until release succeeds. */
export function manageOfflineLicense(
  drm: DrmOptions,
  request: OfflineLicenseRequest,
  signal?: AbortSignal,
): Promise<void> {
  return changeLicense(drm, request, signal)
}

/** A named part of a file. */
export interface Chapter {
  /** Plain text from the file. A chapter without a name gets its number, such as `Chapter 1`. */
  readonly title: string
  /** Seconds from the start of the file, included. */
  readonly start: number
  /** Seconds from the start of the file, excluded. */
  readonly end: number
}

/** A half-open interval on the playback timeline, in seconds. */
export interface BufferedRange {
  /** The first buffered moment, included. */
  readonly start: number
  /** Where the buffered media stops, excluded. */
  readonly end: number
}

/** Something that a stream says about the whole of it, such as the title in one language. It has
 * either a value or a URL, and nothing here can be trusted. The player never loads the URL. */
export interface SessionData {
  /** A name like `com.example.movie.title`. */
  readonly id: string
  /** Of the value, if the stream says. */
  readonly language?: string
  /** The text itself. Absent if there is a URL. */
  readonly value?: string
  /** The address of the data. Absent if there is a value. */
  readonly url?: string
  /** What is behind the URL: JSON, or anything else. */
  readonly format?: 'json' | 'raw'
}

/** Untrusted ICY title, `emsg` payload, event of a DASH manifest or HLS date range. The player
 * never follows its scheme or value. */
export interface TimedMetadata {
  /** Media seconds, including the fragment timestamp offset. */
  readonly start: number
  /** Seconds. Absent if the stream gives no end. */
  readonly duration?: number
  /** What kind of message it is: `icy`, `EXT-X-DATERANGE`, or the scheme URI of the event. */
  readonly scheme: string
  /** Tells apart messages of one scheme. For an HLS date range it is the `CLASS`. */
  readonly value: string
  /** Number of the event among those with the same scheme and value. */
  readonly id: number
  /** Independent copy of the message data. */
  readonly data: Uint8Array
  /** Plain ICY or ID3v2.4 title. */
  readonly title?: string
}

/** One of the subtitle tracks of the open source. */
export interface SubtitleTrack {
  /** Closed-caption service, CC1–CC4 or SERVICE1–SERVICE63. */
  readonly instreamId?: string
  /** What `subtitles.select()` takes, valid for this source only. Numbers in a file are those of its
   * streams, so they can have gaps. */
  readonly index: number
  /** Name to show to people. */
  readonly label: string
  /** Short name of the format, such as `webvtt` or `ass`. */
  readonly codec: string
  /** Language tag as the source spells it, such as `en` or `eng`. Can be empty or `und`. */
  readonly language: string
  /** Meant for every viewer, such as the translation of a sign or of a foreign language. */
  readonly forced: boolean
  /** A machine wrote these subtitles, as the stream says. */
  readonly machineGenerated?: boolean
  /** Translated from the language of the film, as the stream says. */
  readonly translation?: boolean
}

/** UTF-16 offsets into the cue text, suitable for String.slice. */
export interface CaptionRun {
  /** Offset of the first character. */
  readonly start: number
  /** Offset after the last character. */
  readonly end: number
  /** Authored RGBA text color, when present. */
  readonly color?: string
  /** Whether this part is bold. */
  readonly bold: boolean
  /** Whether this part is italic. */
  readonly italic: boolean
  /** Whether this part is underlined. */
  readonly underline: boolean
  /** Whether this part is struck through. */
  readonly strike: boolean
}

/** One subtitle text on screen. Places are fractions of the picture from 0 to 1, before the player
 * moves cues apart that would overlap. */
export interface CaptionCue {
  /** True for the second language of a film. */
  readonly secondary?: boolean
  /** Canonical embedded or adaptive track language when declared. */
  readonly language?: string
  /** Applied ASS or SSA style. Font family is an untrusted label, size a fraction of picture height. */
  readonly appearance?: {
    readonly color: string
    readonly size: number
    /** Overall opacity, including edges, during a fade. */
    readonly opacity?: number
    /** Horizontal and vertical scale about the line's anchor. One is full size. */
    readonly scale?: readonly [number, number]
    /** Counterclockwise degrees about the line's anchor. */
    readonly rotation?: number
    /** Karaoke ranges in UTF-16 offsets, with their fill from left to right. */
    readonly syllables?: readonly {
      readonly start: number
      readonly end: number
      readonly progress: number
      readonly secondary: string
      readonly outline: boolean
    }[]
    /** Stroke radius as a fraction of picture height, with its RGBA color. */
    readonly outline?: { readonly radius: number; readonly color: string }
    /** Horizontal and vertical offset as a fraction of picture height, with its RGBA color. */
    readonly shadow?: { readonly offset: number; readonly color: string }
    readonly family?: string
    readonly embedded: boolean
    readonly bold: boolean
    readonly italic: boolean
    readonly underline: boolean
    readonly strike: boolean
  }
  /** The styled parts of `text`, in order and without overlap. Absent without any. */
  readonly runs?: readonly CaptionRun[]
  /** Fraction of the picture along the writing direction. */
  readonly size?: number
  /** How the lines sit in their box. `start` and `end` follow the direction of the text. Absent
   * means centered. */
  readonly align?: 'start' | 'center' | 'end' | 'left' | 'right'
  /** Numeric identity within the sidecar, line capacity and overflow direction. */
  readonly region?: { readonly index: number; readonly lines: number; readonly scrollUp: boolean }
  /** Vertical text whose next lines go to the right (`lr`) or to the left (`rl`). Absent for
   * horizontal text. */
  readonly vertical?: 'lr' | 'rl'
  /** WebVTT line relative to the block edge. The first is 0, the last is -1. */
  readonly line?: number
  /** Playback time in seconds when it appears, with the subtitle delay added. */
  readonly start: number
  /** Playback time in seconds when it is gone, with the subtitle delay added. */
  readonly end: number
  /** Plain text with line breaks, never markup. */
  readonly text: string
  /** Fraction of the picture width from the left, where the anchor lies. Absent if the cue names no
   * place. */
  readonly x?: number
  /** Fraction of the picture height from the top, where the anchor lies. Absent if the cue names no
   * place. */
  readonly y?: number
  /** The part of the text box that lies at `x`: 0 for its left edge, 0.5 for its middle, 1 for its
   * right edge. */
  readonly anchorX?: number
  /** The part of the text box that lies at `y`: 0 for its top, 0.5 for its middle, 1 for its
   * bottom. */
  readonly anchorY?: number
}

/** The look of text subtitles. A field that is left out takes its default. */
export interface CaptionStyle {
  /** Opt into ASS or SSA styles and animation. Explicit positions apply regardless. Defaults to false. */
  authored?: boolean
  /** Allow attached fonts on a styled ASS or SSA file track. Defaults to false. */
  embeddedFonts?: boolean
  /** A CSS `font-family`. Defaults to `sans-serif`. */
  font?: string
  /** Pixels from 8 to 120, or any CSS length, such as `clamp(15px, 2.5cqw, 42px)`. */
  size?: number | string
  /** CSS color of the text. Overrides speaker colors. Defaults to white for uncolored text. */
  color?: string
  /** CSS color behind the text. Transparent for authored outlines, `rgba(0,0,0,.8)` otherwise. */
  background?: string
  /** Draw a dark edge for contrast. Defaults to off. */
  edge?: 'off' | 'shadow' | 'outline'
  /** Politely announce newly active text, including when visual captions are hidden. */
  announce?: boolean
  /** Hide the built-in overlay when rendering active cues yourself. */
  hidden?: boolean
  /** Distance from the top of the visible picture to the top of the second subtitle text, as a
   * fraction from 0 to 1. Leave out for automatic placement. */
  secondTop?: number
}

/** Descriptive container tags. Values are untrusted plain text. */
export interface FileTags {
  /** Name of the film or song. */
  readonly title?: string
  /** Who performs it. */
  readonly artist?: string
  /** Name of the album that it belongs to. */
  readonly album?: string
  /** Artist of the whole album, which can differ from the one of the song. */
  readonly album_artist?: string
  /** Who wrote the music. */
  readonly composer?: string
  /** Kind of music or film, in the words of the file. */
  readonly genre?: string
  /** Date or year, as the file writes it. */
  readonly date?: string
  /** Number of the song on the album, as the file writes it. */
  readonly track?: string
  /** Number of the disc in a set, as the file writes it. */
  readonly disc?: string
  /** Copyright notice of the file. */
  readonly copyright?: string
}

/** What the header of a file says, from `probe()` or `player.info`. */
export interface FileInfo {
  /** Absent if none were read. */
  readonly tags?: FileTags
  /** Original attached JPEG or static PNG. May contain private image metadata. */
  readonly artwork?: Blob
  /** Audio-only files report zero dimensions and fps, and the primary audio codec. */
  readonly audioOnly: boolean
  /** Length in seconds. */
  readonly duration: number
  /** Pixels of the stored picture, before rotation and pixel aspect ratio. */
  readonly width: number
  /** Pixels of the stored picture, before rotation and pixel aspect ratio. */
  readonly height: number
  /** Pictures per second. */
  readonly fps: number
  /** Short name of the video codec, such as `h264`. */
  readonly codec: string
  /** What decodes it, to show people, such as `WebCodecs` or `FFmpeg · WASM`. */
  readonly decoder: string
  /** Of the sound that plays, in hertz. Absent without one that can be decoded. */
  readonly sampleRate?: number
  /** Number of channels of the sound that plays. Absent without one that can be decoded. */
  readonly channels?: number
  /** In order. Empty if the file has none. */
  readonly chapters: readonly Chapter[]
  /** Tracks inside the file. Empty if it has none. */
  readonly subtitles: readonly SubtitleTrack[]
  /** Embedded picture streams, excluding cover art. */
  readonly video?: FileInfo['audio']
  /** Audio tracks inside the file. `tracks.select('audio', index)` takes the `index`. `description`
   * marks sound that also describes the picture for blind viewers. */
  readonly audio: readonly {
    index: number
    label: string
    language: string
    codec: string
    description: boolean
  }[]
}

/** One clear MP4 video track. Use codec strings from the source manifest. */
export interface VideoOutputQuery {
  /** `media-source` asks about segments as in HLS and DASH. Defaults to `file`. */
  type?: 'file' | 'media-source'
  /** One codec string, such as `avc1.640028`. A `TypeError` rejects anything else. */
  codec: string
  /** Whole pixels, above zero. */
  width: number
  /** Whole pixels, above zero. */
  height: number
  /** Bits per second, a whole number above zero. */
  bitrate: number
  /** Pictures per second, above 0 and up to 1000. */
  framerate: number
  /** The colors that the video uses. Not part of the question if left out. */
  colorGamut?: 'srgb' | 'p3' | 'rec2020'
  /** How brightness is coded. `pq` and `hlg` are high dynamic range. Not part of the question if
   * left out. */
  transferFunction?: 'srgb' | 'pq' | 'hlg'
  /** `smpteSt2086` for HDR10, `smpteSt2094-10` for Dolby Vision, `smpteSt2094-40` for HDR10+. Not
   * part of the question if left out. */
  hdrMetadataType?: 'smpteSt2086' | 'smpteSt2094-10' | 'smpteSt2094-40'
}

/** CSS capabilities of a display plane. An absent value means unknown. */
export interface DisplayCapabilities {
  /** Shows brighter highlights and deeper contrast than a standard display. */
  readonly highDynamicRange?: boolean
  /** Shows about all colors of Display P3, or more. */
  readonly p3?: boolean
  /** Shows about all colors of BT.2020, or more. */
  readonly rec2020?: boolean
}

/** What the browser says about one video format and about the display. */
export interface VideoOutputReport extends DecodeHints {
  /** For the page and its canvases. */
  readonly graphics: DisplayCapabilities
  /** For video elements, which some devices show on a plane of their own. */
  readonly video: DisplayCapabilities
}

/** One clear MP4 audio track. Channels is the number of encoded channels. */
export interface AudioOutputQuery {
  /** `media-source` asks about segments as in HLS and DASH. Defaults to `file`. */
  type?: 'file' | 'media-source'
  /** One codec string, such as `mp4a.40.2`. A `TypeError` rejects anything else. */
  codec: string
  /** From 1 to 255. Not part of the question if left out. */
  channels?: number
  /** Bits per second, a whole number above zero. */
  bitrate: number
  /** In hertz, a whole number above zero. */
  sampleRate: number
  /** Ask for spatial sound. Not part of the question if left out. */
  spatialRendering?: boolean
}

/** What the browser predicts for one format. An absent value means that it gave no answer. */
export interface DecodeHints {
  /** Browser format hint from canPlayType or MediaSource.isTypeSupported. */
  readonly container?: boolean
  /** Optional Media Capabilities prediction. Engines may ignore optional fields. */
  readonly prediction?: {
    readonly supported: boolean
    readonly smooth: boolean
    readonly powerEfficient: boolean
  }
}

/** Request container and audio decoding hints. Engines may ignore spatialRendering.
 * A positive prediction does not establish receiver bitstream delivery. */
export function queryAudioOutput(
  query: AudioOutputQuery,
  signal?: AbortSignal,
): Promise<DecodeHints> {
  return inspectAudio(query, signal)
}

/** Sample browser hints without opening media or asking for protected playback.
 * These hints do not establish the active decoder, HDR signal or physical output. */
export function queryVideoOutput(
  query: VideoOutputQuery,
  signal?: AbortSignal,
): Promise<VideoOutputReport> {
  return inspectVideo(query, signal)
}

/** A second view of the picture on a canvas of the page, from `picture.attach()`. */
export interface VideoOutput {
  /** False once detached, failed, or retired with its source. */
  readonly active: boolean
  /** Redraw after resizing the secondary canvas while paused. */
  redraw(): void
  /** Clear and release the canvas without closing the host window. */
  close(): void
}

/** How the picture fills the player, and its colors. A field that is left out takes its default. */
export interface VideoStyle {
  /** `contain` shows the whole picture, `cover` fills the player and crops, `fill` stretches.
   * Defaults to `contain`. */
  fit?: 'contain' | 'cover' | 'fill'
  /** Display width divided by height, before rotation. Requires contain or cover. */
  aspectRatio?: number
  /** Degrees clockwise. Defaults to 0. */
  rotation?: 0 | 90 | 180 | 270
  /** Swap left and right. Defaults to false. */
  mirror?: boolean
  /** From 1 to 8. Defaults to 1. */
  zoom?: number
  /** Move the picture by this part of the player's width, from −1 to 1. Positive goes right.
   * Defaults to 0. */
  panX?: number
  /** Move the picture by this part of the player's height, from −1 to 1. Positive goes down.
   * Defaults to 0. */
  panY?: number
  /** From 0 to 3. Defaults to 1, which changes nothing. */
  brightness?: number
  /** From 0 to 3. Defaults to 1, which changes nothing. */
  contrast?: number
  /** From 0, which is gray, to 3. Defaults to 1, which changes nothing. */
  saturation?: number
}

/** A part of the title that viewers may want to skip. */
export interface PlaybackMarker {
  /** The opening titles or the closing credits. */
  readonly kind: 'intro' | 'credits'
  /** Seconds from the start of the title, included. */
  readonly start: number
  /** Seconds from the start of the title, excluded. `skipMarker()` goes here. */
  readonly end: number
}

/** A place that the viewer marked. */
export interface Bookmark {
  /** Seconds from the start of the title. */
  readonly position: number
  /** One line of plain text, at most 256 bytes in UTF-8. Can be empty. */
  readonly label: string
}

/** Source-scoped navigation for finite playback. Persistence is opt-in. */
export interface PlayerNavigation {
  /** Replace the ordered list of up to 32 non-overlapping intervals, in seconds. */
  setMarkers(markers: readonly PlaybackMarker[]): void
  /** Seek to the end of the current marker without changing play intent. */
  skipMarker(): boolean
  /** Sorted by position, at most 64. Empty after a new source. */
  readonly bookmarks: readonly Bookmark[]
  /** Add or rename at the current position. Returns the new sorted index. */
  bookmark(label?: string): number
  /** Later ones move down by one. Throws a `RangeError` if there is none at this index. */
  removeBookmark(index: number): void
  /** Seek to a bookmark and keep playing or stay paused. Throws a `RangeError` if there is none at
   * this index. */
  goToBookmark(index: number): void
  /** Persist the current position and bookmarks using opaque profile and edition IDs. */
  save(profile: string, media: string): Promise<void>
  /** After play, save periodically, on pause, at completion and when hidden.
   * Stop before switching profiles. Source replacement and shutdown also
   * stop these best-effort writes. Use save() for an awaited checkpoint. */
  autoSave(profile: string, media: string, onError: (error: unknown) => void): () => void
  /** Request a paused seek and restore bookmarks. False for no record or a duration mismatch. */
  restore(profile: string, media: string): Promise<boolean>
}

/** Remove one saved title, or all saved titles in this profile. */
export async function clearViewingHistory(profile: string, media?: string): Promise<void> {
  await progress(profile, media, 'delete')
}

/** Synchronous, source-scoped rendering on an isolated copy of the picture. */
export type VideoFilter = (context: OffscreenCanvasRenderingContext2D, position: number) => void

/** WebGL 2 output for managed SDR video files. Use only application-owned shader code. */
export interface VideoShader {
  /** Dimensions of the rendered canvas, in pixels. */
  width: number
  /** At most 8192 for each side, and 4096 × 2304 pixels in total. */
  height: number
  /** `linear` scales smoothly, `nearest` keeps the edges of pixels hard. Defaults to `linear`. */
  interpolation?: 'linear' | 'nearest'
  /** Reconstruct a single field from alternate rows of a woven frame. */
  deinterlace?: 'top' | 'bottom'
  /** GLSL ES 3.00 function vec3 shade(vec3 rgb, vec2 uv, float time). */
  source?: string
  /** Equirectangular view in degrees. Positive yaw looks right, positive pitch looks up. */
  panorama?: { yaw: number; pitch: number; fieldOfView: number }
  /** Extract one packed eye before projecting the picture. */
  stereo?: { layout: 'side-by-side' | 'top-bottom'; eye: 'left' | 'right' }
}

/** The player at one moment, from `player.playback` and `subscribe()`. */
export interface Playback {
  /** A silent, backward file traversal is active. */
  readonly reversing?: boolean
  /** A watched output was lost. Resets on output selection or source replacement. */
  readonly audioOutputLost?: boolean
  /** Optional host measurement of this audio route's delay, in seconds. */
  readonly calibratedLatency?: number
  /** Receiver connection of a public browser file. Absent on other routes. */
  readonly castState?: 'unsupported' | 'disconnected' | 'connecting' | 'connected'
  /** Undefined until explicit discovery reports availability. */
  readonly castAvailable?: boolean
  /** The managed file uses a separate audio source. */
  readonly externalAudio?: boolean
  /** The alternate reader failed and XVP returned to the original track. */
  readonly externalAudioLost?: boolean
  /** A filter failed and was detached. Playback continues unfiltered. */
  readonly filterFailed?: boolean
  /** The marker at the current position. Absent outside of all. */
  readonly activeMarker?: PlaybackMarker
  /** The source has sound and no picture. */
  readonly audioOnly: boolean
  /** The source is not open yet. `play()`, `pause()` and `seek()` already count. */
  readonly opening: boolean
  /** Whether it plays or is about to. Stays true while a playing source buffers. */
  readonly playing: boolean
  /** XVP plays the source. False while the browser's own player does. */
  readonly managed: boolean
  /** How a stream is read, such as `HLS · Rust` or `Native HLS`, to show people.
   * Absent for a file that XVP plays. */
  readonly reader?: string
  /** The format in one line, such as `1920 × 1080 · 24 fps · H.264 · AAC`, to show people. */
  readonly summary: string
  /** Size of the picture in pixels. Zero without one. */
  readonly width: number
  /** Zero without a picture. */
  readonly height: number
  /** Whether the floating window is open. */
  readonly pictureInPicture: boolean
  /** Latest replay interval in media seconds. Seeking outside the buffer can fetch segments. */
  readonly liveWindow?: { readonly start: number; readonly end: number }
  /** Locally replayable live media up to the playhead. Excludes remote history and gaps. */
  readonly localHistory?: BufferedRange
  /** Seconds behind the latest known playable edge, not camera-to-screen latency. */
  readonly liveOffset?: number
  /** Wall-clock time of the current picture in milliseconds since 1970, from
   * the program dates of an HLS stream. */
  readonly programTime?: number
  /** True while temporarily speeding up to approach the live target. */
  readonly catchingUp?: boolean
  /** What decodes the source, to show people, such as `WebCodecs` or `Browser`. */
  readonly decoder: string
  /** Started stream reconnects or file reader reopens. Excludes HTTP request retries. */
  readonly retries: number
  /** Selected adaptive URL in host order, zero for the primary. */
  readonly endpointIndex: number
  /** HLS or DASH resources successfully retrieved from a configured mirror. */
  readonly mirroredResources: number
  /** Why the chosen subtitles cannot be read, in plain English. Empty without a problem. */
  readonly subtitleError: string
  /** Text cues only. Bitmap subtitle images have no text equivalent. */
  readonly activeCues: readonly CaptionCue[]
  /** What the player does now. `idle` without a source. */
  readonly state: State
  /** What the player last had to say in plain English, such as why it stopped,
   * or that a file plays without its sound. */
  readonly message: string
  /** Why the source failed, while `state` is `error`. */
  readonly error?: XvpError
  /** Seconds from the start of the timeline. */
  readonly currentTime: number
  /** Seconds. Zero while unknown and for a live stream. */
  readonly duration: number
  /** The source has no known end. */
  readonly live: boolean
  /** Pictures shown so far. Can start again from zero within a source, such as after a reconnect.
   */
  readonly presented: number
  /** Pictures that came too late to be shown. Can start again from zero, like `presented`. */
  readonly dropped: number
  /** Stable rate of the last 48 decoded managed file pictures, before speed changes. */
  readonly contentFps?: number
  /** Estimated animation callback frequency during playback, not physical scanout. */
  readonly refreshHz?: number
}

/** The break that is playing over a stream. */
export interface InterstitialBreak {
  /** The ID of the date range in the playlist. */
  readonly id: string
  /** Position of the current asset in the break, from zero. */
  readonly index: number
  /** How many assets the break has. */
  readonly count: number
  /** Seconds into the current asset. */
  readonly currentTime: number
  /** Length of the current asset in seconds. Zero while unknown. */
  readonly duration: number
  /** Whether the current asset plays now. False while it is paused or loads. */
  readonly playing: boolean
  /** False while the stream does not allow skipping. */
  readonly skippable: boolean
  /** Whether the service asks for a button to skip now. */
  readonly offered: boolean
}

/** Controls the breaks of a stream, from `playInterstitials()`. */
export interface InterstitialControls {
  /** Return to the stream. False if no break plays or it cannot be skipped yet. */
  skip(): boolean
  /** Stop playing breaks and remove a current one. The stream stays paused. */
  stop(): void
}

/** `video` for qualities and camera angles, `audio` for languages and other versions of the
 * sound. */
export type TrackKind = 'video' | 'audio'

/** One selectable file track or adaptive rendition. File indexes are container stream IDs. */
export interface Rendition {
  /** Whether it is picture or sound. `tracks.select()` takes it with the `index`. */
  readonly kind: TrackKind
  /** What `tracks.select()` takes, valid for this source only. */
  readonly index: number
  /** Name to show to people. Can be empty in a stream. */
  readonly label: string
  /** Language tag as the source spells it. Absent if a stream does not say. */
  readonly language?: string
  /** Short name of the codec of a file track, such as `h264`. Absent in streams. */
  readonly codec?: string
  /** The sound also describes the picture for blind viewers. */
  readonly description?: boolean
  /** A machine made this track, such as a voice that nobody spoke, as the stream says. */
  readonly machineGenerated?: boolean
  /** Translated from the language of the film, as the stream says. */
  readonly translation?: boolean
  /** Explicit HLS VIDEO-RANGE declaration, not a display capability. */
  readonly videoRange?: 'SDR' | 'PQ' | 'HLG'
  /** HLS variant CODECS, including associated audio and text. */
  readonly variantCodecs?: readonly string[]
  /** HLS SUPPLEMENTAL-CODECS entries, including slash-separated brands. */
  readonly supplementalCodecs?: readonly string[]
  /** Bits per second that the stream advertises, in HLS for the whole variant. Zero for file
   * tracks. */
  readonly bandwidth: number
  /** A manual adaptive preference can precede the next aligned switch. */
  readonly pinned?: boolean
  /** Whether it is in use now. False for all audio of a file while external audio plays. */
  readonly selected: boolean
}

/** What happens at the end of an item: `off` goes on to the next and stops after the last, `one`
 * plays the same again, `all` starts the list again after the last. */
export type RepeatMode = 'off' | 'one' | 'all'

/** A finite, stable byte address space. Track readers may run concurrently. */
export interface RandomAccessSource {
  /** Total number of bytes. It must not change. */
  readonly size: number
  /** Return exactly count bytes. The SDK never detaches the returned view. */
  read(offset: number, count: number, signal: AbortSignal): Uint8Array | Promise<Uint8Array>
}

/** File extends Blob. Typed arrays are snapshotted when the source is accepted. */
export type PlaybackSource = Blob | ArrayBuffer | Uint8Array | RandomAccessSource | URL | string

/** A block of decoded sound from {@link decodeFile}. */
export interface DecodedAudio {
  /** Time of the first returned sample, relative to the file, in seconds. */
  readonly position: number
  /** In hertz. */
  readonly sampleRate: number
  /** One independent floating-point view per channel. */
  readonly planes: readonly Float32Array[]
}

/**
 * Software decoder samples before display conversion, in storage order.
 * Planes and rows are contiguous. No browser color management or rotation.
 * Color identifiers are the numeric codes in ITU-T H.273.
 */
export interface DecodedPixels {
  /** Order and layout of the samples. `rgb` and `bgr` formats are packed, `yuv` and `gbrp` have a
   * plane per component. `10le` uses the low ten bits of little-endian 16-bit words. */
  readonly format:
    'rgb24' | 'bgr24' | 'rgba' | 'rgb555le' | 'gbrp10le' | 'yuv420p' | 'yuv420p10le' | 'yuv422p10le'
  /** Pixels in a row, before rotation. */
  readonly width: number
  /** Rows of the picture, before rotation. */
  readonly height: number
  /** All planes, one after the other. */
  readonly data: Uint8Array
  /** H.273 code of the conversion between RGB and YUV. */
  readonly matrix: number
  /** Whether samples use the full range of numbers rather than the limited video range. Undefined if
   * unknown. */
  readonly fullRange?: boolean
  /** H.273 code of the color primaries. */
  readonly primaries: number
  /** H.273 code of the transfer function. */
  readonly transfer: number
}

/** What {@link decodeFile} decodes, and who gets it. At least one callback is necessary. */
export interface DecodeOptions {
  /** Presentation interval [start, end) in seconds. At most five minutes. */
  start?: number
  /** Seconds, excluded. At most 300 after `start`. */
  end: number
  /** Stop decoding. The promise then rejects with the reason of the signal. */
  signal?: AbortSignal
  /** How to load the file. For a URL only. */
  requests?: RequestOptions
  /** Borrowed until return, promise settlement or abort. Clone to keep a frame. */
  onVideo?(frame: VideoFrame, position: number): void | Promise<void>
  /** Owned native planes, up to 32 MiB. Mutually exclusive with onVideo. */
  onPixels?(picture: DecodedPixels, position: number): void | Promise<void>
  /** Clipped to the requested sample boundaries. */
  onAudio?(block: DecodedAudio): void | Promise<void>
}

/** How much the callbacks of {@link decodeFile} got. */
export interface DecodeResult {
  /** Number of pictures. */
  readonly pictures: number
  /** Sample frames per channel. */
  readonly samples: number
}

let activeDecodes = 0

/** Decode clear finite media with software workers, without a mounted player. */
export async function decodeFile(
  source: PlaybackSource,
  options: DecodeOptions,
): Promise<DecodeResult> {
  options.signal?.throwIfAborted()
  if (activeDecodes >= 2) throw new RangeError('At most two concurrent decode jobs.')
  activeDecodes++
  try {
    const request = { ...options }
    // Snapshot mutable inputs now, but defer the Rust URL checks until
    // initialization. This API can be the first call into the SDK.
    const snapshot =
      typeof source === 'string' || source instanceof URL
        ? new URL(source, document.baseURI).href
        : playbackSource(source)
    await prepareRuntime()
    return await extract(
      typeof snapshot === 'string' ? playbackSource(snapshot) : snapshot,
      request,
    )
  } finally {
    activeDecodes--
  }
}

/** Sample-aligned half-open interval of a local audio track, in seconds. */
export interface AudioClip {
  /** A local file with mono or stereo sound. All clips need the same sample rate and number of
   * channels. */
  source: Blob
  /** Seconds, included. Defaults to 0. */
  start?: number
  /** Seconds, excluded. At most 300 after `start`. */
  end: number
}

/** One seekable queue item with track positions on its continuous timeline. */
export interface PreparedAudio {
  /** A WAVE file with 32-bit float samples, to open like any other. */
  readonly source: Blob
  /** Where each clip begins, in seconds, in the order of the clips. */
  readonly starts: readonly number[]
  /** In hertz. */
  readonly sampleRate: number
  /** Length of the whole sequence in seconds. */
  readonly duration: number
}

/** Preload 2–32 compatible local clips. Zero seconds joins without overlap. */
export async function prepareAudioSequence(
  clips: readonly AudioClip[],
  { crossfade = 0, signal }: { crossfade?: number; signal?: AbortSignal } = {},
): Promise<PreparedAudio> {
  signal?.throwIfAborted()
  if (activeDecodes >= 2) throw new RangeError('At most two concurrent decode jobs.')
  if (
    !Array.isArray(clips) ||
    clips.length < 2 ||
    clips.length > 32 ||
    !Number.isFinite(crossfade) ||
    crossfade < 0 ||
    crossfade > 5
  )
    throw new RangeError('Choose 2–32 clips and a crossfade of 0–5 seconds.')
  activeDecodes++
  try {
    const snapshot = Array.from(clips, ({ source, start = 0, end }: AudioClip) => {
      if (
        !(source instanceof Blob) ||
        !Number.isFinite(start) ||
        !Number.isFinite(end) ||
        start < 0 ||
        end <= start ||
        end - start > 300
      )
        throw new RangeError('Choose a local clip and a finite interval up to 300 seconds.')
      return { source, start, end }
    })
    await prepareRuntime()
    return await assemble(snapshot, crossfade, signal)
  } finally {
    activeDecodes--
  }
}

/** A title in a {@link PlaybackQueue}. */
export interface QueueItem {
  /** What to play: a file, bytes, a reader, an address or a stored download. */
  source: PlaybackSource | Download
  /** Name for `labels`. Defaults to the name of a file, the host of an address, or else `Media`. */
  label?: string
  /** How to read an address. By default its ending decides. */
  protocol?: Exclude<Protocol, 'playlist'>
  /** How to open it, once it has its turn. */
  options?: FileOptions
}

/** Titles that play one after the other. Opening another source with `player.open()` clears it. */
export interface PlaybackQueue {
  /** Names of the items, in order. */
  readonly labels: readonly string[]
  /** Position of the current item. −1 without one. */
  readonly index: number
  /** Defaults to `off`. Another value than those of {@link RepeatMode} throws a `RangeError`. */
  repeat: RepeatMode
  /** Start a new queue paused at the requested item. */
  replace(items: readonly QueueItem[], index?: number): Promise<void>
  /** Add an item at the end. Throws a `RangeError` beyond 2,000 items. */
  append(item: QueueItem): void
  /** Take an item out. The current one plays on, and `index` becomes −1. Throws a `RangeError` for
   * an unknown index. */
  remove(index: number): void
  /** Put an item at another place. The current item stays the current one. Throws a `RangeError` for
   * an unknown index. */
  move(from: number, to: number): void
  /** Mix the items after the current one. The others keep their places. */
  shuffle(): void
  /** Open an item. Without `play`, it plays if the player was playing. Resolves once the item is
   * open, and rejects with a `RangeError` for an unknown index. */
  goTo(index: number, play?: boolean): Promise<void>
  /** Open the next item, also while `repeat` is `one`. After the last one, `all` goes to the first.
   * Resolves with false if there is none. */
  next(): Promise<boolean>
  /** Open the item before, also while `repeat` is `one`. Before the first one, `all` goes to the
   * last. Resolves with false if there is none. */
  previous(): Promise<boolean>
}

/** Something that happened while a source was open. */
export interface QualityEvent {
  /** Elapsed time since open(), without a wall clock or a media position. */
  readonly atMs: number
  /** A new state, or a step in the life of the source. `play` and `seek` are requests, `switch` is a
   * change of the output or of the decoder. */
  readonly kind:
    Exclude<State, 'loading' | 'idle'> | 'open' | 'ready' | 'play' | 'seek' | 'switch' | 'closed'
}

/** How well one source played. It holds no addresses and no titles. */
export interface QualityReport {
  /** Time to first open resolution, when available. */
  readonly readyMs?: number
  /** Time from a successful play request to the first playing state. */
  readonly startupMs?: number
  /** Number of seeks, also of those that a later one replaced. */
  readonly seeks: number
  /** Interruptions after playback had started. The start, seeks and pauses do not count. */
  readonly stalls: number
  /** Includes an interruption in progress. */
  readonly stalledMs: number
  /** Time that it has played, without pauses and waiting. */
  readonly playedMs: number
  /** Pictures that came too late for the screen. */
  readonly droppedFrames: number
  /** Bits per second that the network carried lately, for HLS, DASH and Smooth Streaming. */
  readonly bandwidth?: number
  /** How many older events are no longer in `events`. */
  readonly discardedEvents: number
  /** At most 128 recent events in chronological order. */
  readonly events: readonly QualityEvent[]
}

/** How the workers of a player ended, from `shutdown()`. */
export interface ShutdownReport {
  /** Active and idle workers that acknowledged the shutdown request. */
  readonly acknowledgedWorkers: number
  /** Workers terminated without acknowledgment, including on immediate destroy(). */
  readonly forcedWorkers: number
}

/** Names a feed that the gateway knows. */
export interface GatewayFeed {
  /** The protocol in which the gateway receives the feed. */
  readonly transport: 'rtsp' | 'rtp' | 'udp-multicast' | 'srt' | 'rist'
  /** Host catalogue ID. No raw network addresses or credentials. */
  readonly id: string
}

/** Where the browser finds a feed that a gateway made playable. */
export interface GatewayOutput {
  /** An absolute HTTPS address, or one of this computer for tests. */
  url: string | URL
  /** How to read the address. See {@link Protocol}. */
  protocol: 'ts' | 'ts-wasm' | 'hls' | 'dash'
  /** How to load it. By default only from the origin of the address, without cookies. */
  requests?: RequestOptions
  /** Quality and language, for HLS and DASH. */
  adaptive?: AdaptiveOptions
}

/** A contribution feed that a gateway of the application makes playable. */
export interface GatewaySource {
  /** What to play. */
  feed: GatewayFeed
  /** Finds the address where the feed plays. */
  gateway: MediaGateway
  /** How long the gateway may take, in milliseconds from 1 to 60000. Defaults to
   * 15000. Media requests have deadlines of their own. */
  timeoutMs?: number
}

/** The host maps an opaque feed to a browser output. Release any lease
 * when the source signal aborts, including on replacement and setup failure. */
export type MediaGateway = (
  feed: GatewayFeed,
  signal: AbortSignal,
) => GatewayOutput | Promise<GatewayOutput>

/** What a key or a gesture does. `toggle` plays or pauses, `backward` and `forward` seek by five
 * seconds, `louder` and `quieter` change the volume by 0.05, `mute` turns the sound off or on. */
export type ControlAction = 'toggle' | 'backward' | 'forward' | 'louder' | 'quieter' | 'mute'

/** What counts as silence for `skipSilence()`. */
export interface SilenceOptions {
  /** Peak amplitude threshold in dBFS, from −90 to −30. Defaults to −50. */
  thresholdDb?: number
  /** Required quiet in seconds, from 0.25 to 10. Defaults to 0.5. */
  minimum?: number
  /** Stop the search. */
  signal?: AbortSignal
}

/** Keys and gestures for `bindControls()`. */
export interface ControlBindings {
  /** Physical key codes for the focused host surface. */
  keys?: Readonly<Record<string, ControlAction>>
  /** Actions for swipes of at least 40 CSS pixels within 750 ms. */
  swipes?: Partial<Record<'up' | 'down' | 'left' | 'right', ControlAction>>
  /** Move between native buttons marked data-xvp-focus using the arrow keys. */
  directionalFocus?: boolean
}

/** A serializable observation. The host authenticates the sender and binds
 * each unique session ID to a single leader and edition of the same title. */
export interface SyncSample {
  /** Same on both sides. From 1 to 128 letters, digits, `_` and `-`. */
  session: string
  /** Counts up from 1. Followers ignore a sample that is not newer. */
  sequence: number
  /** Length of the leader's title in seconds. The follower's has to match within a millisecond. */
  duration: number
  /** Where the leader was, in seconds. */
  position: number
  /** Whether the leader plays. */
  playing: boolean
  /** Speed of the leader, from 0.5 to 2. */
  rate: number
}

/** Keeps this player at the place of a leader, from `sync.follow()`. */
export interface SyncFollower {
  /** Apply a trusted sample with its estimated transit time. Rejected samples
   * return null. Positive drift (seconds) means this player was behind. */
  apply(sample: SyncSample, ageSeconds: number): { drift: number; seek: boolean } | null
  /** Keep playing independently with the last accepted settings. */
  stop(): void
}

/** Keeps several players at the same place. The page carries the samples from the leader to the
 * others. It needs a file that XVP plays. */
export interface PlaybackSync {
  /** Create a source-scoped sampler. Returns null during loading or after replacement. */
  lead(session: string): () => SyncSample | null
  /** Follow one leader until stop, a local transport command or replacement. */
  follow(session: string): SyncFollower
}

/** How to open a source. */
export interface OpenOptions extends FileOptions {
  /** Defaults to `auto`, which goes by the ending of the URL path. */
  protocol?: Protocol
  /** Keys for a protected HLS or DASH presentation. */
  drm?: DrmOptions
  /** Open a recording here, in seconds, and load nothing before it. Live
   * streams start at their live edge. */
  startTime?: number
  /** The answer to a request for the address that the page has made itself, so that a file loads
   * beside the engine: `fetch(address, { headers: { Range: 'bytes=0-8388607' } })`. For HLS and
   * DASH it is the manifest: `fetch(address)`. If that fails, XVP makes a request of its own. */
  response?: Response | PromiseLike<Response>
  /** Stop opening. The pending `open()` rejects with an AbortError. */
  signal?: AbortSignal
}

/** When a listener of `on()` goes away by itself. */
export interface ListenerOptions {
  /** Remove the listener when this signal aborts. */
  signal?: AbortSignal
  /** Remove the listener after its first event. */
  once?: boolean
}

/** How often `subscribe()` calls back, and until when. */
export interface SubscribeOptions {
  /** Unsubscribe when this signal aborts. */
  signal?: AbortSignal
  /** Milliseconds between updates while the state stays the same. Defaults to
   * zero, for every displayed picture. A clock needs no more than 250. */
  interval?: number
}

/** The events of `player.on()` and what they carry. */
export interface PlayerEvents {
  /** Another state, with the one before. */
  statechange: { readonly state: State; readonly previous: State }
  /** Up to four times a second, and when the state changes. */
  timeupdate: { readonly currentTime: number; readonly duration: number }
  /** The length became known or changed. Seconds, or zero while unknown and for a live stream. */
  durationchange: { readonly duration: number }
  /** The text cues on screen. Empty when the last one ends. */
  cuechange: { readonly cues: readonly CaptionCue[] }
  /** Another volume, from 0 to 1, or the sound went off or on. */
  volumechange: { readonly volume: number; readonly muted: boolean }
  /** Another speed. */
  ratechange: { readonly playbackRate: number }
  /** A seek has begun. Here is the place where it goes. */
  seeking: { readonly currentTime: number }
  /** The picture of the last seek is there. */
  seeked: { readonly currentTime: number }
  /** Another list of tracks, or another choice in it, also by automatic adaptation. */
  trackschange: { readonly tracks: readonly Rendition[] }
  /** Another list of subtitles, or another choice in it. */
  subtitleschange: {
    readonly tracks: readonly SubtitleTrack[]
    readonly selected: number | null
    readonly second: number | null
  }
  /** The source played to its end. */
  ended: { readonly currentTime: number }
  /** The source failed. `open()` also rejects with this error. */
  error: XvpError
}

/** Tracks of a file, and qualities and languages of a stream. */
export interface PlayerTracks {
  /** Available camera angles, adaptive video levels and audio tracks. */
  readonly list: readonly Rendition[]
  /** Pin a track by index. Null restores automatic adaptation or the first file track. */
  select(kind: TrackKind, index: number | null): Promise<void>
}

/** The subtitles of the source, documents of the page, and their look. */
export interface PlayerSubtitles {
  /** Tracks of the open source. Empty without any. */
  readonly list: readonly SubtitleTrack[]
  /** Selected file track or adaptive text rendition. Null when switched off. */
  readonly selected: number | null
  /** Whether a selected subtitle carries authored ASS or SSA styles. */
  readonly hasStyles: boolean
  /** Whether a second subtitle document can play with this selection. */
  readonly canLoadSecond: boolean
  /** Subtitle tracks that can play with the current subtitle. */
  readonly availableSecond: readonly SubtitleTrack[]
  /** Index of the second track, or null for a document or when off. */
  readonly second: number | null
  /** Select a track from availableSecond. Null clears any second language. */
  selectSecond(index: number | null): void
  /** Supply a second subtitle document. The same limits and encoding rules apply as for load(). */
  loadSecond(
    document: string | ArrayBuffer | Uint8Array,
    encoding?: string,
    language?: string,
  ): void
  /** The track that suits a viewer of these languages best, such as `navigator.languages`.
   * With `forced`, it is one for everybody, such as the words of an alien, in the language of
   * the sound. Undefined if none suits. This selects nothing. */
  preferred(languages: readonly string[], forced?: boolean): SubtitleTrack | undefined
  /** Select an embedded text or bitmap track, or a clear HLS/DASH rendition. Null
   * leaves only a loaded document. */
  select(index: number | null): void
  /** Select a unique caption service by its instreamId. Use `select(index)` for ambiguous groups. */
  selectService(instreamId: string | null): void
  /**
   * Supply Blu-ray picture subtitles (.sup) as bytes up to 32 MiB, or a text
   * document of up to 2 MiB: SRT, WebVTT, ASS, SSA, media-time TTML with text
   * or embedded PNG images, MicroDVD, SubViewer, SAMI, Scenarist (SCC), MPL2, VPlayer,
   * JacoSub, MPSub, AQTitle, RealText, SBV and similar. Null clears it. Text bytes
   * are decoded by their byte order mark, as UTF-8, or else in the code page
   * of the supplied language or the browser language. Name an encoding to override that.
   */
  load(
    document: string | ArrayBuffer | Uint8Array | null,
    encoding?: string,
    language?: string,
  ): void
  /** Show subtitles later, or earlier with a negative number, by up to 600 seconds. A new source
   * starts at zero. Throws a `RangeError` beyond that. */
  setDelay(seconds: number): void
  /** Replaces all earlier settings, so `{}` restores the defaults. It stays for later sources.
   * Throws a `RangeError` for an invalid size or second subtitle position. */
  setStyle(style: CaptionStyle): void
}

/** What the viewer hears. Most of it needs a file that XVP plays. */
export interface PlayerSound {
  /** Play through the device with this ID from `enumerateDevices()`, or through the default one with
   * an empty string. `pauseOnLoss` pauses when the device goes away. Needs an open source. */
  setOutput(deviceId: string, options?: { pauseOnLoss?: boolean }): Promise<void>
  /** Set the measured delay of the output for managed A/V, or null for automatic pacing. */
  setLatency(seconds: number | null): void
  /** Offset file audio by up to 200 ms in either direction. */
  setDelay(seconds: number): void
  /** Replace the managed file soundtrack, aligning each source's own time zero.
   * Null restores embedded audio. AbortSignal cancels selection until committed. */
  setExternal(
    source: PlaybackSource | null,
    options?: { requests?: RequestOptions; signal?: AbortSignal },
  ): Promise<void>
  /** Remap managed file audio to stereo. Null restores the native layout. */
  setMix(mix: StereoMix | null): void
  /** Attenuate stereo differences by 0–12 dB, preserving centered sound.
   * Replaces the stereo matrix or spatial scene. Null bypasses the matrix. */
  setDialogueBoost(db: number | null): void
  /** Linked peak compression on a managed audio track. Changing the curve
   * rebuilds queued sound at the current position. Null disables it. */
  setDynamicRange(settings: DynamicRange | null): void
  /** Render selected managed file channels as mono objects in a stereo field.
   * Replaces the stereo matrix. Null restores the native layout. */
  setSpatial(scene: SpatialAudio | null): void
  /** Effective model. Equal-power panning continues while binaural filters load. */
  readonly spatialModel: PanningModelType | undefined
  /** Set measured gain on a managed audio track. Returns the applied linear gain. */
  setLevel(level: TrackLevel | null): number
  /** Managed files with one to eight channels. −12…12 semitones from the
   * original recording. Zero, the default, keeps the pitch at every playback
   * speed. Null lets the pitch follow the speed. */
  setPitch(semitones: number | null): void
  /** A preset, or ten gains from −12 to 12 dB for the octaves from 31.25 Hz to 16 kHz. Throws a
   * `RangeError` for other values, and an error while the browser plays the sound itself. */
  setEqualizer(value: EqualizerPreset | readonly number[]): void
  /** Listen to the sound that XVP plays, after the volume, to draw a level or a
   * spectrum. It stays silent while the browser plays the sound itself. */
  openAnalyser(options?: AnalyserOptions): SoundAnalyser
  /** Skip a silent file passage once, leaving 80 ms before the next sound. */
  skipSilence(options?: SilenceOptions): Promise<boolean>
}

/** A tap on the sound of the player, from `openAnalyser()`. */
export interface SoundAnalyser {
  /** The Web Audio node that levels and spectra are read from. */
  readonly node: AnalyserNode
  /** Disconnect the node from the player. */
  close(): void
}

/** What the viewer sees. Most of it needs a video file that XVP plays. */
export interface PlayerPicture {
  /** Replaces all earlier settings, so `{}` restores the defaults. Works for every source and leaves
   * snapshots as they are. Throws a `RangeError` for a value out of range. */
  setStyle(style: VideoStyle): void
  /** Null restores the original picture. */
  setFilter(filter: VideoFilter | null): void
  /** Replaces any 2D filter. Null restores the original picture. */
  setShader(options: VideoShader | null): void
  /** Recover an aligned repeating 2:3 sequence from a managed software file. */
  setInverseTelecine(order: 'top-first' | 'bottom-first' | null): void
  /** Show every managed picture through the browser's compositor instead of a
   * canvas, where the browser supports it. HDR and wide color always do. Saves
   * GPU work in large videos. The compositor can skip an occasional picture. */
  setDirect(enabled: boolean): void
  /** Attach one of up to two independent, unfiltered views of a managed video file. */
  attach(canvas: HTMLCanvasElement, fit?: 'contain' | 'cover' | 'fill'): VideoOutput
  /** Lowest compatible rate offered by the host. Does not change the display. */
  matchDisplayRate(availableHz: readonly number[]): number | undefined
}

/** Moves a file between XVP, the browser's own player and a receiver. */
export interface PlayerOutput {
  /** Switch an open or failed browser or cast file to XVP at its current position.
   * Await before using frame, audio processing and embedded track controls.
   * A new source or destruction cancels the switch. */
  useManaged(): Promise<void>
  /**
   * Hand the current managed MP4 to the browser's own player at the same
   * position, rate, volume and play state. Only the browser can send media to
   * a Cast or AirPlay receiver, or pass Dolby and DTS audio through unchanged.
   * Pass a public HTTPS URL when the receiver needs another copy of the file.
   * If the browser cannot play it, XVP continues where it was and rejects.
   * Call this from a click. Safari pauses a new player that starts without one.
   */
  useBrowser(source?: string | URL): Promise<void>
  /** Opt in to browser receiver availability events for the current cast file. */
  setCastDiscovery(enabled: boolean): Promise<void>
  /** Open the system's receiver picker directly from a user action. Observe castState for the result. */
  promptCast(): Promise<void>
}

/**
 * A player for files, streams and live broadcasts.
 *
 * What nearly every application uses is on the player itself. The rest is in groups
 * named after what they change, such as `player.sound` and `player.subtitles`.
 *
 * ```ts
 * const player = await createPlayer(stage)
 * player.on('error', ({ code, message }) => report(code, message))
 * await player.open('https://media.example.org/film.mp4', { startTime: 90 })
 * playButton.onclick = () => player.play()
 * ```
 */
export interface XvpPlayer extends Disposable, AsyncDisposable {
  /** `idle` without a source. */
  readonly state: State
  /** Seconds from the start. Assign to seek. */
  currentTime: number
  /** Seconds. Zero while unknown and for a live stream, see `playback.live`. */
  readonly duration: number
  /** Locally buffered media, sampled on demand. Gaps remain separate. */
  readonly buffered: readonly BufferedRange[]
  /** Chapters of the open file. Empty without any, and for streams. */
  readonly chapters: readonly Chapter[]
  /** What an HLS service says about the whole stream with `EXT-X-SESSION-DATA`. Here before
   * the first picture, and empty until then. */
  readonly sessionData: readonly SessionData[]
  /** The open file, as `probe()` describes it. Some formats leave out the tags and the
   * cover, which only `probe()` always reads. A new object when its tracks or decoders
   * change. Undefined until the header is read, and for most streams. */
  readonly info: FileInfo | undefined
  /** From 0 to 1. Unaffected by `muted`. */
  volume: number
  /** Silence the sound and keep `volume`. */
  muted: boolean
  /** From 0.25 to 3. The pitch stays the same unless `sound.setPitch(null)`. */
  playbackRate: number
  /** Everything there is to know about playback right now. */
  readonly playback: Playback

  /**
   * Replace the current source. Resolves with the first picture shown or the
   * first sound ready. Playback stays paused unless `play()` was called
   * meanwhile. Rejects with an {@link XvpError} if the source fails, or an
   * AbortError if it is cancelled or replaced.
   *
   * A `MediaStream`, such as one that WebRTC receives, has no timeline: it cannot
   * seek or change its speed, and the application keeps its tracks. It and a
   * {@link GatewaySource} take no option other than `signal`.
   *
   * A {@link Download} brings its own request settings.
   */
  open(
    source: PlaybackSource | Download | MediaStream | GatewaySource,
    options?: OpenOptions,
  ): Promise<void>
  /** Start or resume. During `open()` it applies once the source is ready. Browsers
   * allow sound only after the viewer has used the page. Set `muted` first to start
   * without that. The promise resolves once it plays. It rejects with a
   * `NotAllowedError` if the browser does not let it start, with an `AbortError`
   * after `pause()` or another `open()`, and with the error of the source. */
  play(): Promise<void>
  /** Pause and keep the source open. */
  pause(): void
  /** Move to a time in seconds and keep playing or stay paused. After the end it plays on
   * from there, unless somebody paused since. A seek during `open()` applies once the
   * source is ready. */
  seek(seconds: number): void
  /** Seek relative to the current time. Negative seconds go back. */
  skip(seconds: number): void
  /** Pause and move one file picture. A backward step primes a new seek. */
  stepFrame(direction: -1 | 1): boolean
  /** Traverse a managed video file backward without audio. True at the beginning, false if interrupted. */
  playReverse(): Promise<boolean>
  /** Repeat a finite interval in seconds. Null cancels repetition. */
  setLoop(range: { start: number; end: number } | null): void
  /**
   * Jump near the playable edge without changing play/pause intent.
   * Omit the offset for stream-dependent headroom. False without a replay window.
   */
  goLive(secondsBehind?: number): boolean
  /** Rewind within local live history, preserving pause. False if the full interval is unavailable. */
  instantReplay(seconds: number): boolean
  /** Play the breaks an HLS stream announces, such as ads, over the video and
   * return to it. Follows the `com.apple.hls.interstitial` date ranges. Pass a
   * callback to draw your own controls. Applies to every source until stopped. */
  playInterstitials(changed?: (current: InterstitialBreak | null) => void): InterstitialControls

  /** The qualities, camera angles and languages of the source. */
  readonly tracks: PlayerTracks
  /** Subtitle tracks, documents and their look. */
  readonly subtitles: PlayerSubtitles
  /** Output device, delay, mix and effects. */
  readonly sound: PlayerSound
  /** Fit, colors, filters and further views. */
  readonly picture: PlayerPicture
  /** Who plays the file: XVP, the browser, or a receiver such as a television. */
  readonly output: PlayerOutput
  /** Markers to skip, bookmarks and the place to go on from. */
  readonly navigation: PlayerNavigation
  /** Titles that play one after the other. */
  readonly queue: PlaybackQueue
  /** Playback in step with other players. */
  readonly sync: PlaybackSync

  /** PNG before effects. Optionally fit the longest side within 1–2048 pixels. */
  snapshot(maxSize?: number): Promise<Blob>
  /** A picture from any moment of a file, HLS or DASH video, apart from playback.
   * Streams use their image grids or key frames, or else their lowest quality.
   * A new request cancels the previous one. */
  thumbnail(seconds: number, maxSize?: number, signal?: AbortSignal): Promise<Blob>
  /** Whether the open source has pictures for `thumbnail()`. */
  readonly canThumbnail: boolean
  /** Probe a finite file independently of the current playback session. */
  probe(
    source: PlaybackSource | Download,
    signal?: AbortSignal,
    requests?: RequestOptions,
  ): Promise<FileInfo>
  /** Retained events of ICY, fMP4 and manifests beginning in [start, end), in media seconds. */
  metadataBetween(start: number, end: number): readonly TimedMetadata[]
  /** Local, redacted, per-source snapshot. Undefined before opening a source. */
  qualityReport(): QualityReport | undefined

  /** Whether the floating window can open for the source now. False for sound only. */
  readonly canPictureInPicture: boolean
  /** Open or close the floating window. Call this from a click. Rejects if the browser refuses or if
   * there is no picture. */
  setPictureInPicture(enabled: boolean): Promise<void>
  /** Fill the screen with the picture and its subtitles, without controls of the page, or leave it.
   * Call this from a click. Rejects if the browser refuses. */
  setFullscreen(enabled: boolean): Promise<void>
  /** Claim system controls or pass null to release them. Metadata clears on source change. */
  setMediaSession(metadata: MediaMetadataInit | null): boolean
  /** Replace the player input bindings. Call the returned function to detach. */
  bindControls(surface: HTMLElement, config: ControlBindings): () => void
  /** Report a network route change. True when a buffered adaptive resource
   * read was interrupted for retry against its original time and attempt limits. */
  notifyNetworkChange(): boolean

  /** Call back when something happens. Returns a function that removes the
   * listener. Events start with the next change. */
  on<T extends keyof PlayerEvents>(
    type: T,
    listener: (event: PlayerEvents[T]) => void,
    options?: ListenerOptions,
  ): () => void
  /** Receive the current snapshot and subsequent updates. Returns an unsubscribe function. */
  subscribe(listener: (playback: Playback) => void, options?: SubscribeOptions): () => void

  /** Release workers, object URLs, audio resources and owned DOM elements.
   * `using player = await createPlayer(stage)` does this at the end of a block. */
  destroy(): void
  /** Cancel synchronously, then await worker shutdown and browser resource
   * release. `await using` does this at the end of a block. */
  shutdown(): Promise<ShutdownReport>
}

/** Linear gains in decoded input order, one row per output. */
export type StereoMix = {
  /** One gain per input channel for the left speaker. Without their signs they add up to at most
   * one. */
  left: readonly number[]
  /** One gain per input channel for the right speaker. Without their signs they add up to at most
   * one. */
  right: readonly number[]
}

/** Makes loud parts quieter, so that the difference to quiet ones gets smaller. */
export interface DynamicRange {
  /** Peak threshold in dB relative to full scale, −60 through 0. */
  thresholdDb: number
  /** Input dB per output dB above threshold, 1 through 20. */
  ratio: number
  /** Release time constant in milliseconds, 20 through 2000. */
  releaseMs: number
}

/** Listener at the origin facing −Z. Positions in metres, linear gains sum to at most one. */
export interface SpatialAudio {
  /** `HRTF` is for headphones, `equalpower` pans between two speakers. Defaults to `equalpower`. */
  model?: 'equalpower' | 'HRTF'
  /** Places input channels in the room, each at most once. `channel` counts from zero, and each
   * coordinate goes from −1000 to 1000. Channels that are not here stay silent. */
  objects: readonly { channel: number; x: number; y: number; z: number; gain: number }[]
}

/** Host measurements for the selected track. Peak is linear full scale. */
export type TrackLevel = { peak: number } & (
  { gainDb: number } | { integratedLufs: number; targetLufs: number }
)

/** `flat` changes nothing, `voice` lifts speech, `bass` and `treble` lift low and high tones. */
export type EqualizerPreset = 'flat' | 'voice' | 'bass' | 'treble'

/** What `authorize` adds to one request. */
export interface MediaAuthorization {
  /** A replacement absolute URL for the same origin and path. Only the query can change. */
  url?: string
  /** Added to the source headers for this request only. XVP owns Range and If-Range. */
  headers?: Record<string, string>
}

/** What requests for media send, where they may go and how long they may take. */
export interface RequestOptions {
  /** Browser-managed credentials on the source origin only. Defaults to omit
   * when request settings are present. Credentialed requests reject redirects. */
  credentials?: RequestCredentials
  /** Route the source origin through a dedicated reverse proxy, preserving
   * paths and queries. Requires HTTPS or loopback. No source credentials. */
  proxyOrigin?: string
  /** Optional HTTPS mirror of public, query-free HLS and DASH segments.
   * Paths and byte ranges must match. Never used for keys or manifests.
   * Excludes credentials, headers, proxies and authorization callbacks. */
  adaptiveMirrorOrigin?: string
  /** Called on the host for each initial-origin request and once more on 401/403.
   * Return undefined to keep the initial request or decline a challenge.
   * The original deadline and cancellation cover both calls and both fetches. */
  authorize?: (request: {
    url: string
    method: 'GET' | 'HEAD'
    status?: 401 | 403
    signal: AbortSignal
  }) => MediaAuthorization | undefined | Promise<MediaAuthorization | undefined>
  /** Custom headers apply only to the initial origin. Redirects are rejected. */
  headers?: Record<string, string>
  /** Extra origins allowed for subresources. Use [] for same-origin media. */
  allowedOrigins?: readonly string[]
  /** How long a request may wait for a response, in milliseconds from 1 to
   * 60000, and a media segment or download for its next bytes. Defaults to 15000. */
  timeoutMs?: number
  /** Optional deadline per outstanding ICY or continuous TS body read, in
   * milliseconds from 1 to 60000. Excludes decoder and queue backpressure. */
  broadcastReadTimeoutMs?: number
}

/** Initial selection and advertised video limits for Rust-managed HLS and DASH. */
export interface AdaptiveOptions {
  /** Highest bits per second, a whole number above zero. HLS compares the bandwidth of a variant
   * with it. Opening fails if no quality fits. */
  maxVideoBitrate?: number
  /** Preferred language tag, such as `en` or `pt-BR`. If no track has exactly this one, one with the
   * same main language plays. */
  audioLanguage?: string
  /** Within a language tier prefer a described (true) or ordinary (false)
   * mix. Omit to keep the manifest order. This does not mix narration. */
  audioDescription?: boolean
  /** Follow the edge with up to 5% catch-up at normal playback speed.
   * Choose 1.5 through 60 seconds. A manual rewind disables following until goLive(). */
  liveTargetSeconds?: number
  /** Local live replay target in whole seconds from 5 to 120. Defaults to 25.
   * Browser eviction, seeks and reconnects can shorten this interval. */
  historySeconds?: number
  /** Never choose a quality with more pixels than the player covers on screen.
   * Saves data in small players. Off by default. */
  limitToPlayerSize?: boolean
  /** Send Common Media Client Data (CTA-5004) with every request for playback
   * analytics on the server. Off by default. */
  analytics?: AnalyticsOptions
}

/** What the player tells the server for playback analytics. */
export interface AnalyticsOptions {
  /** Your identifier for the content, at most 64 printable ASCII characters. */
  contentId?: string
  /** Your identifier for this playback, with the same limits. A random UUID
   * by default. */
  sessionId?: string
  /** Send request headers instead of a query parameter. The server must allow
   * them with CORS. */
  headers?: boolean
}

/** How to open one source, also in a queue. */
export interface FileOptions {
  /** Require software-decoded BT.2020 limited-range I420P10 with PQ or HLG.
   * Produce sRGB for SDR presentation on the managed file route. */
  toneMapping?: 'sdr'
  /** One or two equivalent public HLS or DASH manifests. Requires HTTPS
   * or loopback, without query strings, DRM or custom request settings.
   * Each endpoint must serve its own subresources without redirects. The next
   * one takes over from a server that fails, falls silent or stalls. */
  alternateURLs?: readonly (string | URL)[]
  /** Who plays the file. The default uses XVP's decoders and frame controls.
   * `browser` hands it to the browser's own player: a video/mp4 or audio/mp4 Blob,
   * or a public HTTPS MP4 URL, which it can also cast. That excludes embedded track
   * controls, chapters, frame stepping, thumbnails, audio delay and the equalizer.
   * A ready video can still lack audio. */
  output?: 'managed' | 'browser'
  /** Quality, language and live delay, for HLS and DASH. */
  adaptive?: AdaptiveOptions
  /** Headers, cookies, allowed origins and deadlines, for an address. */
  requests?: RequestOptions
  /** Decode both tracks of a finite file with FFmpeg only. */
  software?: boolean
}

/** What to store of a stream. A file is stored as it is. */
export interface DownloadOptions {
  /** Your name for it, by which `get()` finds it. By default the whole address. Give one if
   * the address has a token that changes. */
  id?: string
  /** Store the best quality with at most this many lines, such as 720. */
  maxHeight?: number
  /** Store the sound in each of these languages that the stream has, such as `en`. By default
   * only the one that a player starts with. */
  audioLanguages?: readonly string[]
  /** Store the subtitles in these languages. */
  subtitleLanguages?: readonly string[]
  /** Prefer a picture in high dynamic range. */
  highDynamicRange?: boolean
}

/** What a download does.
 *
 * - `waiting`: it goes on once it has its turn or the network is back
 * - `running`: it loads
 * - `paused`: it stays until `resume()`
 * - `complete`: it plays without a network
 * - `removed`: it is deleted and no longer in the list
 * - `error`: it stopped, see `error`
 */
export type DownloadState = 'waiting' | 'running' | 'paused' | 'complete' | 'removed' | 'error'

/** A film or a stream that is stored, or on its way. `player.open()` takes it like an address:
 * once it is complete, everything comes from the disk. */
export interface Download {
  /** Name by which `get()` finds it. The whole address unless `add()` got another one. */
  readonly id: string
  /** The address that it was added with. */
  readonly source: string
  /** What it does now. The `change` event of {@link Downloads} follows it. */
  readonly state: DownloadState
  /** Why it stopped, in the state `error`. `resume()` tries again. */
  readonly error?: XvpError
  /** How much is on the disk. */
  readonly bytes: number
  /** How large it will be. Absent at first, and for many streams an estimate until the end. */
  readonly totalBytes?: number
  /** From 0 to 1. */
  readonly progress: number
  /** Stop, also after a reload, until `resume()`. What is stored stays. */
  pause(): void
  /** Go on after `pause()` or an error. */
  resume(): void
  /** Stop and delete the files. */
  remove(): Promise<void>
  /** Resolves when it is complete. Rejects with its error, or with an AbortError if it is
   * removed, closed or no longer waited for. */
  finished(options?: { signal?: AbortSignal }): Promise<void>
}

/** The downloads of a page. */
export interface Downloads {
  /** The oldest first. */
  readonly list: readonly Download[]
  /** Find a download by its `id`. Undefined if there is none. */
  get(id: string): Download | undefined
  /** Store a film or a stream on demand. One that is there already goes on, from the new
   * address. It keeps the options that it began with. */
  add(source: string | URL, options?: DownloadOptions): Download
  /** Called for each change of a state or of the progress. Returns a function that removes the
   * listener. */
  on(
    type: 'change',
    listener: (event: { readonly download: Download }) => void,
    options?: ListenerOptions,
  ): () => void
  /** Stop everything. It goes on when a page opens the downloads again. */
  close(): void
}

/**
 * Store films and streams, to watch them without a network. Unfinished downloads go on at once,
 * unless they are paused.
 * Keep the result for as long as something loads or plays from it.
 *
 * `name` keeps apart what does not belong together, such as the viewers of a shared computer.
 * `requests` applies to all of them. It is not stored, so give it each time.
 */
export async function openDownloads({
  name = 'default',
  requests,
}: { name?: string; requests?: RequestOptions } = {}): Promise<Downloads> {
  await prepareRuntime()
  return Library.open(name, requests)
}

/**
 * Download and compile the engine before a player exists, for example when a visitor points at
 * a play button. The first source then starts without waiting for it.
 *
 * `files` loads as well what only files need, about a quarter of all. A page that plays nothing but
 * streams can leave that out with `false`.
 */
export async function preload({ files = true }: { files?: boolean } = {}): Promise<void> {
  const ready = prepareRuntime()
  warmAudio()
  await Promise.all([ready, files && prepareFiles()])
}

/**
 * Choose the SoundFont 2 instruments that MIDI files play with, of at most
 * 96 MB. Without one, or after calling this with no argument, a small built-in
 * set plays every part. A file already open keeps the instruments it has.
 */
export async function setSoundFont(font?: Blob | URL | string): Promise<void> {
  await useSoundFont(font)
}

/**
 * Turn FFmpeg off for this page with `false`, before the first player opens a
 * source. XVP then never requests one of its files, so an application can leave
 * them out. A source that only FFmpeg reads fails with an `unsupported` error.
 * What plays with FFmpeg already stops at the next seek. `true` allows it again.
 */
export function setFFmpeg(enabled: boolean): void {
  allowFFmpeg(enabled)
}

/** One channel of a playlist. */
export interface PlaylistEntry {
  /** The absolute address of the channel. */
  readonly url: URL
  /** Name from the list, or else one made of its number and host. */
  readonly label: string
  /** Absent for a file. */
  readonly protocol?: Exclude<Protocol, 'auto' | 'file' | 'playlist'>
}

/** Read an M3U channel list without playing it, to let people choose. An HLS
 * playlist gives itself as the only entry. */
export async function readPlaylist(
  source: string | URL,
  { signal, requests }: { signal?: AbortSignal; requests?: RequestOptions } = {},
): Promise<readonly PlaylistEntry[]> {
  signal?.throwIfAborted()
  await prepareRuntime()
  const url = mediaURL(new URL(source, document.baseURI).href)
  const lifetime = signal ?? new AbortController().signal
  return loadPlaylist(url, lifetime, requestPolicy(url, requests))
}

/** What `auto` makes of a URL, going by the ending of its path. Throws for an
 * address that XVP does not open. Await `preload()` or `createPlayer()` first. */
export function detectProtocol(source: string | URL): Exclude<Protocol, 'auto'> {
  if (!started) throw new Error('Await preload() or createPlayer() first.')
  return protocolFor(mediaURL(new URL(source, document.baseURI).href)) ?? 'file'
}

/** Settings for {@link createPlayer}. */
export interface PlayerOptions {
  /** Play the sound through this context. The player owns it from then on. Safari starts
   * sound only in the seconds after a tap, so a page that loads the SDK because of a tap
   * makes the context and calls `resume()` while it handles that. */
  audioContext?: AudioContext
}

/**
 * Mount one player. The caller owns the container and controls.
 *
 * @param container An element with a width and a height. The player fills it.
 */
export async function createPlayer(
  container: HTMLElement,
  { audioContext }: PlayerOptions = {},
): Promise<XvpPlayer> {
  if (!(container instanceof HTMLElement)) throw new TypeError('Expected a player container.')
  const ready = prepareRuntime()
  // Beside the engine's download on a first player, not after it.
  warmAudio()
  await ready
  return new Session(container, audioContext)
}

// The first sound of a page starts the browser's audio service, which takes 100 to 200 ms.
// A video element waits for that before its first picture, and a new audio context blocks the
// page. A silent sample wakes the service meanwhile. It never plays, so it needs no gesture.
let audioWarmed = false
function warmAudio() {
  if (audioWarmed || typeof Audio === 'undefined') return
  audioWarmed = true
  const sample = atob('UklGRiYAAABXQVZFZm10IBAAAAABAAEAgLsAAAB3AQACABAAZGF0YQIAAAAAAA==')
  const bytes = Uint8Array.from(sample, (letter) => letter.charCodeAt(0))
  const address = URL.createObjectURL(new Blob([bytes], { type: 'audio/wav' }))
  const audio = new Audio(address)
  audio.onloadeddata = audio.onerror = () => URL.revokeObjectURL(address)
}

let started = false
let initializing: Promise<void> | undefined
function prepareRuntime() {
  return (initializing ??= startRuntime().catch((error) => {
    initializing = undefined
    throw error
  }))
}

// The first platform decode of a page starts the browser's video decoder
// service, which takes 60 to 80 ms away from the page's own thread. Decode
// one 96-byte H.264 picture while the engine loads, so the first picture of
// the first source does not wait for it.
let videoWarmed = false
function warmVideo() {
  if (videoWarmed || typeof VideoDecoder === 'undefined') return
  videoWarmed = true
  try {
    const decoder = new VideoDecoder({ output: (frame) => frame.close(), error: () => {} })
    decoder.configure({
      codec: 'avc1.64000d',
      codedWidth: 320,
      codedHeight: 240,
      hardwareAcceleration: 'prefer-hardware',
    })
    const data = Uint8Array.from(
      atob(
        'AAAAAWdkEA2suCg/YCIAAAMAAgAAAwB4CAAAAAFo7g8siwAAAWWIhAS//vet34FNwys1a7pXOLTLq5Q0PVH2lKZ4tkgAZAWL1EEVSG8c8qBJwAACoBSbLAQmU14sJJzP',
      ),
      (c) => c.charCodeAt(0),
    )
    decoder.decode(new EncodedVideoChunk({ type: 'key', timestamp: 0, data }))
    const close = () => {
      if (decoder.state !== 'closed') decoder.close()
    }
    void decoder.flush().then(close, close)
  } catch {
    // Playback configures its own decoder and reports a failure there.
  }
}

async function startRuntime() {
  warmVideo()
  setCodecAssets({
    engine: new URL('../generated/xvp_bg.wasm', import.meta.url).href,
    reader: new URL('../public/codecs/reader.mjs', import.meta.url).href,
    readerWasm: new URL('../public/codecs/reader.wasm', import.meta.url).href,
    decoder: new URL('../public/codecs/ffmpeg.mjs', import.meta.url).href,
    decoderWasm: new URL('../public/codecs/ffmpeg.wasm', import.meta.url).href,
    extra: new URL('../public/codecs/extra.mjs', import.meta.url).href,
    extraWasm: new URL('../public/codecs/extra.wasm', import.meta.url).href,
    av2: new URL('../public/codecs/av2.mjs', import.meta.url).href,
    av2Wasm: new URL('../public/codecs/av2.wasm', import.meta.url).href,
    own: new URL('../generated/decoders_bg.wasm', import.meta.url).href,
  })
  await init()
  started = true
}
