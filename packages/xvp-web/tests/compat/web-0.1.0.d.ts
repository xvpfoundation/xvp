/// <reference lib="esnext.disposable" preserve="true" />
/** Why playback failed. Codes are stable. Messages can change between releases.
 *
 * - `network`: the source cannot be reached or the connection was lost
 * - `http`: the server refused a request, see `status`
 * - `timeout`: the source or the decoder took too long
 * - `unsupported`: this browser or XVP cannot play the format
 * - `media`: the file, stream or manifest is damaged or incomplete
 * - `drm`: the key system or a license request failed, or a download would need a license
 * - `live`: a live stream cannot be downloaded
 * - `space`: a download has no room on the disk
 */
export type ErrorCode = 'network' | 'http' | 'timeout' | 'unsupported' | 'media' | 'drm' | 'live' | 'space';
/** A source that cannot open or go on. Wrong arguments throw a `TypeError` or
 * a `RangeError`, and cancelled work an `AbortError`, as in the web platform. */
export declare class XvpError extends Error {
    readonly name = "XvpError";
    readonly code: ErrorCode;
    /** The HTTP status of a refused request. */
    readonly status?: number;
    /** How many seconds the server wants to be left alone, if it says so. */
    readonly retryAfter?: number;
    constructor(code: ErrorCode, message: string, { status, retryAfter, cause }?: {
        status?: number;
        retryAfter?: number;
        cause?: unknown;
    });
}
/** Give a failed source its code. A cancellation stays as it is. */
export declare function playbackError(reason: unknown, message?: string): Error;
/** Version of the installed Web SDK, including a prerelease suffix when present. */
export declare const sdkVersion: string;
export interface ControlLabels {
    readonly language: string;
    readonly player: string;
    readonly output: string;
    readonly group: string;
    readonly play: string;
    readonly pause: string;
    readonly replay: string;
    readonly seek: string;
    readonly speed: string;
    readonly volume: string;
    readonly mute: string;
    readonly unmute: string;
    readonly enterFullscreen: string;
    readonly exitFullscreen: string;
    readonly enterPip: string;
    readonly exitPip: string;
    readonly live: string;
    readonly goLive: string;
    readonly jumpLive: string;
    readonly replayFive: string;
    readonly audioOnly: string;
    readonly drop: string;
    readonly loading: string;
    readonly buffering: string;
    readonly reconnecting: string;
    readonly pipUnavailable: string;
    readonly fullscreenUnavailable: string;
    readonly snapshotFailed: string;
    surface(action: 'play' | 'pause' | 'replay', audioOnly: boolean): string;
    position(current: string, duration: string): string;
    fromLive(lag: string): string;
}
/** Resolve transport text without mounting a player or starting the runtime. */
export declare function controlLabels(language?: string, overrides?: Partial<ControlLabels>): ControlLabels;
export type Protocol = 'auto' | 'file' | 'hls' | 'dash' | 'ts' | 'ts-wasm' | 'icy' | 'playlist';
export type State = 'idle' | 'loading' | 'paused' | 'playing' | 'buffering' | 'reconnecting' | 'ended' | 'error';
/** Where the licenses for one key system come from. */
export interface DrmSystem {
    /** The address of the license service, which gets the challenge of the key system as the body
     * of a POST request without cookies. Or a function that makes the exchange itself. */
    license: string | URL | {
        url: string | URL;
        headers: HeadersInit;
    } | ((challenge: Uint8Array, signal: AbortSignal, type: MediaKeyMessageType) => Promise<ArrayBuffer | ArrayBufferView>);
    /** The certificate, or its address. FairPlay needs one. */
    serverCertificate?: string | URL | ArrayBuffer | ArrayBufferView;
    /** EME capability preferences for this title, in priority order. */
    configurations?: MediaKeySystemConfiguration[];
}
/** Source-scoped EME configuration. Playback uses temporary sessions by default.
 *
 * `systems` holds a license service per key system, and the first one that the browser has is
 * used. A title with a single key system can name it in `keySystem` instead. */
export type DrmOptions = {
    /** Require a usable CDM output policy before fetching the protected presentation. */
    minHdcpVersion?: '1.0' | '1.1' | '1.2' | '1.3' | '1.4' | '2.0' | '2.1' | '2.2' | '2.3';
    /** Deadline for each license exchange, including renewals and session update. Default 15000 ms. */
    licenseTimeoutMs?: number;
    /** Load existing persistent licenses only. Never provisions missing sessions. */
    storedSessionIds?: readonly string[];
    /** Optional out-of-band initialization data for media without an in-band PSSH. */
    initData?: {
        type: string;
        data: Uint8Array;
    };
} & ({
    systems: Readonly<Record<string, DrmSystem>>;
    keySystem?: undefined;
} | (DrmSystem & {
    keySystem: string;
    systems?: undefined;
}));
export type OfflineLicenseRequest = {
    action: 'acquire';
    saveId(id: string, signal: AbortSignal): Promise<void>;
} | {
    action: 'release';
    sessionId: string;
};
/** Explicitly provision or release one CDM license. Acquisition requires initData.
 * Persist the opaque ID before the first license update. Keep it until release succeeds. */
export declare function manageOfflineLicense(drm: DrmOptions, request: OfflineLicenseRequest, signal?: AbortSignal): Promise<void>;
export interface Chapter {
    readonly title: string;
    readonly start: number;
    readonly end: number;
}
/** A half-open interval on the playback timeline, in seconds. */
export interface BufferedRange {
    readonly start: number;
    readonly end: number;
}
/** Something that a stream says about the whole of it, such as the title in one language. It has
 * either a value or a URL, and nothing here can be trusted. The player never loads the URL. */
export interface SessionData {
    /** A name like `com.example.movie.title`. */
    readonly id: string;
    /** Of the value, if the stream says. */
    readonly language?: string;
    readonly value?: string;
    readonly url?: string;
    /** What is behind the URL: JSON, or anything else. */
    readonly format?: 'json' | 'raw';
}
/** Untrusted ICY title, `emsg` payload, event of a DASH manifest or HLS date range. The player
 * never follows its scheme or value. */
export interface TimedMetadata {
    /** Media seconds, including the fragment timestamp offset. */
    readonly start: number;
    readonly duration?: number;
    readonly scheme: string;
    readonly value: string;
    readonly id: number;
    /** Independent copy of the message data. */
    readonly data: Uint8Array;
    /** Plain ICY or ID3v2.4 title. */
    readonly title?: string;
}
export interface SubtitleTrack {
    /** HLS closed-caption service, CC1–CC4 or SERVICE1–SERVICE63. */
    readonly instreamId?: string;
    readonly index: number;
    readonly label: string;
    readonly codec: string;
    readonly language: string;
    readonly forced: boolean;
    /** A machine wrote these subtitles, as the stream says. */
    readonly machineGenerated?: boolean;
    /** Translated from the language of the film, as the stream says. */
    readonly translation?: boolean;
}
/** UTF-16 offsets into the cue text, suitable for String.slice. */
export interface CaptionRun {
    readonly start: number;
    readonly end: number;
    readonly bold: boolean;
    readonly italic: boolean;
    readonly underline: boolean;
    readonly strike: boolean;
}
export interface CaptionCue {
    /** Canonical embedded or adaptive track language when declared. */
    readonly language?: string;
    /** Applied ASS or SSA style. Font family is an untrusted label, size a fraction of picture height. */
    readonly appearance?: {
        readonly color: string;
        readonly size: number;
        readonly family?: string;
        readonly embedded: boolean;
        readonly bold: boolean;
        readonly italic: boolean;
        readonly underline: boolean;
        readonly strike: boolean;
    };
    readonly runs?: readonly CaptionRun[];
    /** Fraction of the picture along the writing direction. */
    readonly size?: number;
    readonly align?: 'start' | 'center' | 'end' | 'left' | 'right';
    /** Numeric identity within the sidecar, line capacity and overflow direction. */
    readonly region?: {
        readonly index: number;
        readonly lines: number;
        readonly scrollUp: boolean;
    };
    readonly vertical?: 'lr' | 'rl';
    /** WebVTT line relative to the block edge. The first is 0, the last is -1. */
    readonly line?: number;
    readonly start: number;
    readonly end: number;
    readonly text: string;
    readonly x?: number;
    readonly y?: number;
    readonly anchorX?: number;
    readonly anchorY?: number;
}
export interface CaptionStyle {
    /** Opt into static ASS or SSA styles and positions. Defaults to false. */
    authored?: boolean;
    /** Allow attached fonts on a styled ASS or SSA file track. Defaults to false. */
    embeddedFonts?: boolean;
    font?: string;
    /** Pixels from 8 to 120, or any CSS length, such as `clamp(15px, 2.5cqw, 42px)`. */
    size?: number | string;
    color?: string;
    background?: string;
    /** Politely announce newly active text, including when visual captions are hidden. */
    announce?: boolean;
    /** Hide the built-in overlay when rendering active cues yourself. */
    hidden?: boolean;
    /** Distance from the top of the visible picture to the top of the second subtitle text, as a
     * fraction from 0 to 1. Leave out for automatic placement. */
    secondTop?: number;
}
/** Descriptive container tags. Values are untrusted plain text. */
export interface FileTags {
    readonly title?: string;
    readonly artist?: string;
    readonly album?: string;
    readonly album_artist?: string;
    readonly composer?: string;
    readonly genre?: string;
    readonly date?: string;
    readonly track?: string;
    readonly disc?: string;
    readonly copyright?: string;
}
export interface FileInfo {
    readonly tags?: FileTags;
    /** Original attached JPEG or static PNG. May contain private image metadata. */
    readonly artwork?: Blob;
    /** Audio-only files report zero dimensions and fps, and the primary audio codec. */
    readonly audioOnly: boolean;
    readonly duration: number;
    readonly width: number;
    readonly height: number;
    readonly fps: number;
    readonly codec: string;
    readonly decoder: string;
    /** Of the sound that plays, in hertz. Absent without one that can be decoded. */
    readonly sampleRate?: number;
    readonly channels?: number;
    readonly chapters: readonly Chapter[];
    readonly subtitles: readonly SubtitleTrack[];
    /** Embedded picture streams, excluding cover art. */
    readonly video?: FileInfo['audio'];
    readonly audio: readonly {
        index: number;
        label: string;
        language: string;
        codec: string;
        description: boolean;
    }[];
}
/** One clear MP4 video track. Use codec strings from the source manifest. */
export interface VideoOutputQuery {
    type?: 'file' | 'media-source';
    codec: string;
    width: number;
    height: number;
    bitrate: number;
    framerate: number;
    colorGamut?: 'srgb' | 'p3' | 'rec2020';
    transferFunction?: 'srgb' | 'pq' | 'hlg';
    hdrMetadataType?: 'smpteSt2086' | 'smpteSt2094-10' | 'smpteSt2094-40';
}
/** CSS capabilities of a display plane. An absent value means unknown. */
export interface DisplayCapabilities {
    readonly highDynamicRange?: boolean;
    readonly p3?: boolean;
    readonly rec2020?: boolean;
}
export interface VideoOutputReport extends DecodeHints {
    readonly graphics: DisplayCapabilities;
    readonly video: DisplayCapabilities;
}
/** One clear MP4 audio track. Channels is the number of encoded channels. */
export interface AudioOutputQuery {
    type?: 'file' | 'media-source';
    codec: string;
    channels?: number;
    bitrate: number;
    sampleRate: number;
    spatialRendering?: boolean;
}
export interface DecodeHints {
    /** Browser format hint from canPlayType or MediaSource.isTypeSupported. */
    readonly container?: boolean;
    /** Optional Media Capabilities prediction. Engines may ignore optional fields. */
    readonly prediction?: {
        readonly supported: boolean;
        readonly smooth: boolean;
        readonly powerEfficient: boolean;
    };
}
/** Request container and audio decoding hints. Engines may ignore spatialRendering.
 * A positive prediction does not establish receiver bitstream delivery. */
export declare function queryAudioOutput(query: AudioOutputQuery, signal?: AbortSignal): Promise<DecodeHints>;
/** Sample browser hints without opening media or asking for protected playback.
 * These hints do not establish the active decoder, HDR signal or physical output. */
export declare function queryVideoOutput(query: VideoOutputQuery, signal?: AbortSignal): Promise<VideoOutputReport>;
export interface VideoOutput {
    /** False once detached, failed, or retired with its source. */
    readonly active: boolean;
    /** Redraw after resizing the secondary canvas while paused. */
    redraw(): void;
    /** Clear and release the canvas without closing the host window. */
    close(): void;
}
export interface VideoStyle {
    fit?: 'contain' | 'cover' | 'fill';
    /** Display width divided by height, before rotation. Requires contain or cover. */
    aspectRatio?: number;
    rotation?: 0 | 90 | 180 | 270;
    mirror?: boolean;
    zoom?: number;
    panX?: number;
    panY?: number;
    brightness?: number;
    contrast?: number;
    saturation?: number;
}
export interface PlaybackMarker {
    readonly kind: 'intro' | 'credits';
    readonly start: number;
    readonly end: number;
}
export interface Bookmark {
    readonly position: number;
    readonly label: string;
}
/** Source-scoped navigation for finite playback. Persistence is opt-in. */
export interface PlayerNavigation {
    /** Replace the ordered list of up to 32 non-overlapping intervals, in seconds. */
    setMarkers(markers: readonly PlaybackMarker[]): void;
    /** Seek to the end of the current marker without changing play intent. */
    skipMarker(): boolean;
    readonly bookmarks: readonly Bookmark[];
    /** Add or rename at the current position. Returns the new sorted index. */
    bookmark(label?: string): number;
    removeBookmark(index: number): void;
    goToBookmark(index: number): void;
    /** Persist the current position and bookmarks using opaque profile and edition IDs. */
    save(profile: string, media: string): Promise<void>;
    /** After play, save periodically, on pause, at completion and when hidden.
     * Stop before switching profiles. Source replacement and shutdown also
     * stop these best-effort writes. Use save() for an awaited checkpoint. */
    autoSave(profile: string, media: string, onError: (error: unknown) => void): () => void;
    /** Request a paused seek and restore bookmarks. False for no record or a duration mismatch. */
    restore(profile: string, media: string): Promise<boolean>;
}
/** Remove one saved title, or all saved titles in this profile. */
export declare function clearViewingHistory(profile: string, media?: string): Promise<void>;
/** Synchronous, source-scoped rendering on an isolated copy of the picture. */
export type VideoFilter = (context: OffscreenCanvasRenderingContext2D, position: number) => void;
/** WebGL 2 output for managed SDR video files. Use only application-owned shader code. */
export interface VideoShader {
    /** Dimensions of the rendered canvas, in pixels. */
    width: number;
    height: number;
    interpolation?: 'linear' | 'nearest';
    /** Reconstruct a single field from alternate rows of a woven frame. */
    deinterlace?: 'top' | 'bottom';
    /** GLSL ES 3.00 function vec3 shade(vec3 rgb, vec2 uv, float time). */
    source?: string;
    /** Equirectangular view in degrees. Positive yaw looks right, positive pitch looks up. */
    panorama?: {
        yaw: number;
        pitch: number;
        fieldOfView: number;
    };
    /** Extract one packed eye before projecting the picture. */
    stereo?: {
        layout: 'side-by-side' | 'top-bottom';
        eye: 'left' | 'right';
    };
}
export interface Playback {
    /** A silent, backward file traversal is active. */
    readonly reversing?: boolean;
    /** A watched output was lost. Resets on output selection or source replacement. */
    readonly audioOutputLost?: boolean;
    /** Optional host measurement of this audio route's delay, in seconds. */
    readonly calibratedLatency?: number;
    /** Receiver connection of a public browser file. Absent on other routes. */
    readonly castState?: 'unsupported' | 'disconnected' | 'connecting' | 'connected';
    /** Undefined until explicit discovery reports availability. */
    readonly castAvailable?: boolean;
    /** The managed file uses a separate audio source. */
    readonly externalAudio?: boolean;
    /** The alternate reader failed and XVP returned to the original track. */
    readonly externalAudioLost?: boolean;
    /** A filter failed and was detached. Playback continues unfiltered. */
    readonly filterFailed?: boolean;
    readonly activeMarker?: PlaybackMarker;
    readonly audioOnly: boolean;
    /** The source is not open yet. `play()`, `pause()` and `seek()` already count. */
    readonly opening: boolean;
    /** Whether it plays or is about to. Stays true while a playing source buffers. */
    readonly playing: boolean;
    /** XVP plays the source. False while the browser's own player does. */
    readonly managed: boolean;
    /** How a stream is read, such as `HLS · Rust` or `Native HLS`, to show people.
     * Absent for a file that XVP plays. */
    readonly reader?: string;
    /** The format in one line, such as `1920 × 1080 · 24 fps · H.264 · AAC`, to show people. */
    readonly summary: string;
    /** Size of the picture in pixels. Zero without one. */
    readonly width: number;
    readonly height: number;
    readonly pictureInPicture: boolean;
    /** Latest replay interval in media seconds. Seeking outside the buffer can fetch segments. */
    readonly liveWindow?: {
        readonly start: number;
        readonly end: number;
    };
    /** Locally replayable live media up to the playhead. Excludes remote history and gaps. */
    readonly localHistory?: BufferedRange;
    /** Seconds behind the latest known playable edge, not camera-to-screen latency. */
    readonly liveOffset?: number;
    /** Wall-clock time of the current picture in milliseconds since 1970, from
     * the program dates of an HLS stream. */
    readonly programTime?: number;
    /** True while temporarily speeding up to approach the live target. */
    readonly catchingUp?: boolean;
    readonly decoder: string;
    /** Started stream reconnects or file reader reopens. Excludes HTTP request retries. */
    readonly retries: number;
    /** Selected adaptive URL in host order, zero for the primary. */
    readonly endpointIndex: number;
    /** HLS or DASH resources successfully retrieved from a configured mirror. */
    readonly mirroredResources: number;
    readonly subtitleError: string;
    /** Text cues only. Bitmap subtitle images have no text equivalent. */
    readonly activeCues: readonly CaptionCue[];
    readonly state: State;
    /** What the player last had to say in plain English, such as why it stopped,
     * or that a file plays without its sound. */
    readonly message: string;
    /** Why the source failed, while `state` is `error`. */
    readonly error?: XvpError;
    readonly currentTime: number;
    readonly duration: number;
    readonly live: boolean;
    readonly presented: number;
    readonly dropped: number;
    /** Stable rate of the last 48 decoded managed file pictures, before speed changes. */
    readonly contentFps?: number;
    /** Estimated animation callback frequency during playback, not physical scanout. */
    readonly refreshHz?: number;
}
/** The break that is playing over a stream. */
export interface InterstitialBreak {
    /** The ID of the date range in the playlist. */
    readonly id: string;
    /** Position of the current asset in the break, from zero. */
    readonly index: number;
    readonly count: number;
    /** Seconds into the current asset. */
    readonly currentTime: number;
    readonly duration: number;
    readonly playing: boolean;
    /** False while the stream does not allow skipping. */
    readonly skippable: boolean;
    /** Whether the service asks for a button to skip now. */
    readonly offered: boolean;
}
export interface InterstitialControls {
    /** Return to the stream. False if no break plays or it cannot be skipped yet. */
    skip(): boolean;
    /** Stop playing breaks and remove a current one. The stream stays paused. */
    stop(): void;
}
export type TrackKind = 'video' | 'audio';
/** One selectable file track or adaptive rendition. File indexes are container stream IDs. */
export interface Rendition {
    readonly kind: TrackKind;
    readonly index: number;
    readonly label: string;
    readonly language?: string;
    readonly codec?: string;
    readonly description?: boolean;
    /** A machine made this track, such as a voice that nobody spoke, as the stream says. */
    readonly machineGenerated?: boolean;
    /** Translated from the language of the film, as the stream says. */
    readonly translation?: boolean;
    /** Explicit HLS VIDEO-RANGE declaration, not a display capability. */
    readonly videoRange?: 'SDR' | 'PQ' | 'HLG';
    /** HLS variant CODECS, including associated audio and text. */
    readonly variantCodecs?: readonly string[];
    /** HLS SUPPLEMENTAL-CODECS entries, including slash-separated brands. */
    readonly supplementalCodecs?: readonly string[];
    readonly bandwidth: number;
    /** A manual adaptive preference can precede the next aligned switch. */
    readonly pinned?: boolean;
    readonly selected: boolean;
}
export type RepeatMode = 'off' | 'one' | 'all';
/** A finite, stable byte address space. Track readers may run concurrently. */
export interface RandomAccessSource {
    readonly size: number;
    /** Return exactly count bytes. The SDK never detaches the returned view. */
    read(offset: number, count: number, signal: AbortSignal): Uint8Array | Promise<Uint8Array>;
}
/** File extends Blob. Typed arrays are snapshotted when the source is accepted. */
export type PlaybackSource = Blob | ArrayBuffer | Uint8Array | RandomAccessSource | URL | string;
export interface DecodedAudio {
    /** Time of the first returned sample, relative to the file, in seconds. */
    readonly position: number;
    readonly sampleRate: number;
    /** One independent floating-point view per channel. */
    readonly planes: readonly Float32Array[];
}
/**
 * Software decoder samples before display conversion, in storage order.
 * Planes and rows are contiguous. No browser color management or rotation.
 * Color identifiers are the numeric codes in ITU-T H.273.
 */
export interface DecodedPixels {
    readonly format: 'rgb24' | 'bgr24' | 'rgba' | 'rgb555le' | 'gbrp10le' | 'yuv420p' | 'yuv420p10le' | 'yuv422p10le';
    readonly width: number;
    readonly height: number;
    readonly data: Uint8Array;
    readonly matrix: number;
    readonly fullRange?: boolean;
    readonly primaries: number;
    readonly transfer: number;
}
export interface DecodeOptions {
    /** Presentation interval [start, end) in seconds. At most five minutes. */
    start?: number;
    end: number;
    signal?: AbortSignal;
    requests?: RequestOptions;
    /** Borrowed until return, promise settlement or abort. Clone to keep a frame. */
    onVideo?(frame: VideoFrame, position: number): void | Promise<void>;
    /** Owned native planes, up to 32 MiB. Mutually exclusive with onVideo. */
    onPixels?(picture: DecodedPixels, position: number): void | Promise<void>;
    /** Clipped to the requested sample boundaries. */
    onAudio?(block: DecodedAudio): void | Promise<void>;
}
export interface DecodeResult {
    readonly pictures: number;
    /** Sample frames per channel. */
    readonly samples: number;
}
/** Decode clear finite media with software workers, without a mounted player. */
export declare function decodeFile(source: PlaybackSource, options: DecodeOptions): Promise<DecodeResult>;
/** Sample-aligned half-open interval of a local audio track, in seconds. */
export interface AudioClip {
    source: Blob;
    start?: number;
    end: number;
}
/** One seekable queue item with track positions on its continuous timeline. */
export interface PreparedAudio {
    readonly source: Blob;
    readonly starts: readonly number[];
    readonly sampleRate: number;
    readonly duration: number;
}
/** Preload 2–32 compatible local clips. Zero seconds joins without overlap. */
export declare function prepareAudioSequence(clips: readonly AudioClip[], { crossfade, signal }?: {
    crossfade?: number;
    signal?: AbortSignal;
}): Promise<PreparedAudio>;
export interface QueueItem {
    source: PlaybackSource | Download;
    label?: string;
    protocol?: Exclude<Protocol, 'playlist'>;
    options?: FileOptions;
}
export interface PlaybackQueue {
    readonly labels: readonly string[];
    readonly index: number;
    repeat: RepeatMode;
    /** Start a new queue paused at the requested item. */
    replace(items: readonly QueueItem[], index?: number): Promise<void>;
    append(item: QueueItem): void;
    remove(index: number): void;
    move(from: number, to: number): void;
    shuffle(): void;
    goTo(index: number, play?: boolean): Promise<void>;
    next(): Promise<boolean>;
    previous(): Promise<boolean>;
}
export interface QualityEvent {
    /** Elapsed time since open(), without a wall clock or a media position. */
    readonly atMs: number;
    readonly kind: Exclude<State, 'loading' | 'idle'> | 'open' | 'ready' | 'play' | 'seek' | 'switch' | 'closed';
}
export interface QualityReport {
    /** Time to first open resolution, when available. */
    readonly readyMs?: number;
    /** Time from a successful play request to the first playing state. */
    readonly startupMs?: number;
    readonly seeks: number;
    readonly stalls: number;
    /** Includes an interruption in progress. */
    readonly stalledMs: number;
    /** Time that it has played, without pauses and waiting. */
    readonly playedMs: number;
    /** Pictures that came too late for the screen. */
    readonly droppedFrames: number;
    /** Bits per second that the network carried lately, for HLS, DASH and Smooth Streaming. */
    readonly bandwidth?: number;
    readonly discardedEvents: number;
    /** At most 128 recent events in chronological order. */
    readonly events: readonly QualityEvent[];
}
export interface ShutdownReport {
    /** Active and idle workers that acknowledged the shutdown request. */
    readonly acknowledgedWorkers: number;
    /** Workers terminated without acknowledgment, including on immediate destroy(). */
    readonly forcedWorkers: number;
}
export interface GatewayFeed {
    readonly transport: 'rtsp' | 'rtp' | 'udp-multicast' | 'srt' | 'rist';
    /** Host catalogue ID. No raw network addresses or credentials. */
    readonly id: string;
}
export interface GatewayOutput {
    url: string | URL;
    protocol: 'ts' | 'ts-wasm' | 'hls' | 'dash';
    requests?: RequestOptions;
    adaptive?: AdaptiveOptions;
}
/** A contribution feed that a gateway of the application makes playable. */
export interface GatewaySource {
    feed: GatewayFeed;
    gateway: MediaGateway;
    /** How long the gateway may take, in milliseconds from 1 to 60000. Defaults to
     * 15000. Media requests have deadlines of their own. */
    timeoutMs?: number;
}
/** The host maps an opaque feed to a browser output. Release any lease
 * when the source signal aborts, including on replacement and setup failure. */
export type MediaGateway = (feed: GatewayFeed, signal: AbortSignal) => GatewayOutput | Promise<GatewayOutput>;
export type ControlAction = 'toggle' | 'backward' | 'forward' | 'louder' | 'quieter' | 'mute';
export interface SilenceOptions {
    /** Peak amplitude threshold in dBFS, from −90 to −30. Defaults to −50. */
    thresholdDb?: number;
    /** Required quiet in seconds, from 0.25 to 10. Defaults to 0.5. */
    minimum?: number;
    signal?: AbortSignal;
}
export interface ControlBindings {
    /** Physical key codes for the focused host surface. */
    keys?: Readonly<Record<string, ControlAction>>;
    swipes?: Partial<Record<'up' | 'down' | 'left' | 'right', ControlAction>>;
    /** Move between native buttons marked data-xvp-focus using the arrow keys. */
    directionalFocus?: boolean;
}
/** A serializable observation. The host authenticates the sender and binds
 * each unique session ID to a single leader and edition of the same title. */
export interface SyncSample {
    session: string;
    sequence: number;
    duration: number;
    position: number;
    playing: boolean;
    rate: number;
}
export interface SyncFollower {
    /** Apply a trusted sample with its estimated transit time. Rejected samples
     * return null. Positive drift (seconds) means this player was behind. */
    apply(sample: SyncSample, ageSeconds: number): {
        drift: number;
        seek: boolean;
    } | null;
    /** Keep playing independently with the last accepted settings. */
    stop(): void;
}
export interface PlaybackSync {
    /** Create a source-scoped sampler. Returns null during loading or after replacement. */
    lead(session: string): () => SyncSample | null;
    /** Follow one leader until stop, a local transport command or replacement. */
    follow(session: string): SyncFollower;
}
/** How to open a source. */
export interface OpenOptions extends FileOptions {
    /** Defaults to `auto`, which goes by the ending of the URL path. */
    protocol?: Protocol;
    /** Keys for a protected HLS or DASH presentation. */
    drm?: DrmOptions;
    /** Open a recording here, in seconds, and load nothing before it. Live
     * streams start at their live edge. */
    startTime?: number;
    /** The answer to a request for the address that the page has made itself, so that a file loads
     * beside the engine: `fetch(address, { headers: { Range: 'bytes=0-8388607' } })`. For HLS and
     * DASH it is the manifest: `fetch(address)`. If that fails, XVP makes a request of its own. */
    response?: Response | PromiseLike<Response>;
    /** Stop opening. The pending `open()` rejects with an AbortError. */
    signal?: AbortSignal;
}
export interface ListenerOptions {
    /** Remove the listener when this signal aborts. */
    signal?: AbortSignal;
    /** Remove the listener after its first event. */
    once?: boolean;
}
export interface SubscribeOptions {
    /** Unsubscribe when this signal aborts. */
    signal?: AbortSignal;
    /** Milliseconds between updates while the state stays the same. Defaults to
     * zero, for every displayed picture. A clock needs no more than 250. */
    interval?: number;
}
/** The events of `player.on()` and what they carry. */
export interface PlayerEvents {
    statechange: {
        readonly state: State;
        readonly previous: State;
    };
    /** Up to four times a second, and when the state changes. */
    timeupdate: {
        readonly currentTime: number;
        readonly duration: number;
    };
    durationchange: {
        readonly duration: number;
    };
    /** The text cues on screen. Empty when the last one ends. */
    cuechange: {
        readonly cues: readonly CaptionCue[];
    };
    volumechange: {
        readonly volume: number;
        readonly muted: boolean;
    };
    ratechange: {
        readonly playbackRate: number;
    };
    /** A seek has begun. Here is the place where it goes. */
    seeking: {
        readonly currentTime: number;
    };
    /** The picture of the last seek is there. */
    seeked: {
        readonly currentTime: number;
    };
    /** Another list of tracks, or another choice in it, also by automatic adaptation. */
    trackschange: {
        readonly tracks: readonly Rendition[];
    };
    /** Another list of subtitles, or another choice in it. */
    subtitleschange: {
        readonly tracks: readonly SubtitleTrack[];
        readonly selected: number | null;
    };
    /** The source played to its end. */
    ended: {
        readonly currentTime: number;
    };
    /** The source failed. `open()` also rejects with this error. */
    error: XvpError;
}
/** Tracks of a file, and qualities and languages of a stream. */
export interface PlayerTracks {
    /** Available camera angles, adaptive video levels and audio tracks. */
    readonly list: readonly Rendition[];
    /** Pin a track by index. Null restores automatic adaptation or the first file track. */
    select(kind: TrackKind, index: number | null): Promise<void>;
}
export interface PlayerSubtitles {
    readonly list: readonly SubtitleTrack[];
    /** Selected file track or adaptive text rendition. Null when switched off. */
    readonly selected: number | null;
    /** The track that suits a viewer of these languages best, such as `navigator.languages`.
     * With `forced`, it is one for everybody, such as the words of an alien, in the language of
     * the sound. Undefined if none suits. This selects nothing. */
    preferred(languages: readonly string[], forced?: boolean): SubtitleTrack | undefined;
    /** Select an embedded text or bitmap track, or a clear HLS/DASH rendition. Null
     * leaves only a loaded document. */
    select(index: number | null): void;
    /** Select a unique HLS INSTREAM-ID. Use `select(index)` for ambiguous groups. */
    selectService(instreamId: string | null): void;
    /**
     * Supply a subtitle document of up to 2 MiB: SRT, WebVTT, ASS, SSA, text-only
     * media-time TTML, MicroDVD, SubViewer, SAMI, Scenarist (SCC), MPL2, VPlayer,
     * JacoSub, MPSub, AQTitle, RealText, SBV and similar. Null clears it. Bytes
     * are decoded by their byte order mark, as UTF-8, or else in the code page
     * of the browser language. Name an encoding to override that.
     */
    load(document: string | ArrayBuffer | Uint8Array | null, encoding?: string): void;
    setDelay(seconds: number): void;
    setStyle(style: CaptionStyle): void;
}
/** What the viewer hears. Most of it needs a file that XVP plays. */
export interface PlayerSound {
    setOutput(deviceId: string, options?: {
        pauseOnLoss?: boolean;
    }): Promise<void>;
    /** Set the measured delay of the output for managed A/V, or null for automatic pacing. */
    setLatency(seconds: number | null): void;
    /** Offset file audio by up to 200 ms in either direction. */
    setDelay(seconds: number): void;
    /** Replace the managed file soundtrack, aligning each source's own time zero.
     * Null restores embedded audio. AbortSignal cancels selection until committed. */
    setExternal(source: PlaybackSource | null, options?: {
        requests?: RequestOptions;
        signal?: AbortSignal;
    }): Promise<void>;
    /** Remap managed file audio to stereo. Null restores the native layout. */
    setMix(mix: StereoMix | null): void;
    /** Attenuate stereo differences by 0–12 dB, preserving centered sound.
     * Replaces the stereo matrix or spatial scene. Null bypasses the matrix. */
    setDialogueBoost(db: number | null): void;
    /** Linked peak compression on a managed audio track. Changing the curve
     * rebuilds queued sound at the current position. Null disables it. */
    setDynamicRange(settings: DynamicRange | null): void;
    /** Render selected managed file channels as mono objects in a stereo field.
     * Replaces the stereo matrix. Null restores the native layout. */
    setSpatial(scene: SpatialAudio | null): void;
    /** Effective model. Equal-power panning continues while binaural filters load. */
    readonly spatialModel: PanningModelType | undefined;
    /** Set measured gain on a managed audio track. Returns the applied linear gain. */
    setLevel(level: TrackLevel | null): number;
    /** Managed files with one to eight channels. −12…12 semitones from the
     * original recording. Zero, the default, keeps the pitch at every playback
     * speed. Null lets the pitch follow the speed. */
    setPitch(semitones: number | null): void;
    setEqualizer(value: EqualizerPreset | readonly number[]): void;
    /** Listen to the sound that XVP plays, after the volume, to draw a level or a
     * spectrum. It stays silent while the browser plays the sound itself. */
    openAnalyser(options?: AnalyserOptions): SoundAnalyser;
    /** Skip a silent file passage once, leaving 80 ms before the next sound. */
    skipSilence(options?: SilenceOptions): Promise<boolean>;
}
export interface SoundAnalyser {
    readonly node: AnalyserNode;
    /** Disconnect the node from the player. */
    close(): void;
}
/** What the viewer sees. Most of it needs a video file that XVP plays. */
export interface PlayerPicture {
    setStyle(style: VideoStyle): void;
    /** Null restores the original picture. */
    setFilter(filter: VideoFilter | null): void;
    /** Replaces any 2D filter. Null restores the original picture. */
    setShader(options: VideoShader | null): void;
    /** Recover an aligned repeating 2:3 sequence from a managed software file. */
    setInverseTelecine(order: 'top-first' | 'bottom-first' | null): void;
    /** Show every managed picture through the browser's compositor instead of a
     * canvas, where the browser supports it. HDR and wide color always do. Saves
     * GPU work in large videos. The compositor can skip an occasional picture. */
    setDirect(enabled: boolean): void;
    /** Attach one of up to two independent, unfiltered views of a managed video file. */
    attach(canvas: HTMLCanvasElement, fit?: 'contain' | 'cover' | 'fill'): VideoOutput;
    /** Lowest compatible rate offered by the host. Does not change the display. */
    matchDisplayRate(availableHz: readonly number[]): number | undefined;
}
export interface PlayerOutput {
    /** Switch an open or failed browser or cast file to XVP at its current position.
     * Await before using frame, audio processing and embedded track controls.
     * A new source or destruction cancels the switch. */
    useManaged(): Promise<void>;
    /**
     * Hand the current managed MP4 to the browser's own player at the same
     * position, rate, volume and play state. Only the browser can send media to
     * a Cast or AirPlay receiver, or pass Dolby and DTS audio through unchanged.
     * Pass a public HTTPS URL when the receiver needs another copy of the file.
     * If the browser cannot play it, XVP continues where it was and rejects.
     * Call this from a click. Safari pauses a new player that starts without one.
     */
    useBrowser(source?: string | URL): Promise<void>;
    /** Opt in to browser receiver availability events for the current cast file. */
    setCastDiscovery(enabled: boolean): Promise<void>;
    /** Open the system's receiver picker directly from a user action. Observe castState for the result. */
    promptCast(): Promise<void>;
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
    readonly state: State;
    /** Seconds from the start. Assign to seek. */
    currentTime: number;
    /** Seconds. Zero while unknown and for a live stream, see `playback.live`. */
    readonly duration: number;
    /** Locally buffered media, sampled on demand. Gaps remain separate. */
    readonly buffered: readonly BufferedRange[];
    readonly chapters: readonly Chapter[];
    /** What an HLS service says about the whole stream with `EXT-X-SESSION-DATA`. Here before
     * the first picture, and empty until then. */
    readonly sessionData: readonly SessionData[];
    /** The open file, as `probe()` describes it. Some formats leave out the tags and the
     * cover, which only `probe()` always reads. A new object when its tracks or decoders
     * change. Undefined until the header is read, and for most streams. */
    readonly info: FileInfo | undefined;
    /** From 0 to 1. Unaffected by `muted`. */
    volume: number;
    /** Silence the sound and keep `volume`. */
    muted: boolean;
    /** From 0.5 to 2. The pitch stays the same unless `sound.setPitch(null)`. */
    playbackRate: number;
    /** Everything there is to know about playback right now. */
    readonly playback: Playback;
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
    open(source: PlaybackSource | Download | MediaStream | GatewaySource, options?: OpenOptions): Promise<void>;
    /** Start or resume. During `open()` it applies once the source is ready. Browsers
     * allow sound only after the viewer has used the page. Set `muted` first to start
     * without that. The promise resolves once it plays. It rejects with a
     * `NotAllowedError` if the browser does not let it start, with an `AbortError`
     * after `pause()` or another `open()`, and with the error of the source. */
    play(): Promise<void>;
    /** Pause and keep the source open. */
    pause(): void;
    /** Move to a time in seconds and keep playing or stay paused. A seek during
     * `open()` applies once the source is ready. */
    seek(seconds: number): void;
    /** Seek relative to the current time. Negative seconds go back. */
    skip(seconds: number): void;
    /** Pause and move one file picture. A backward step primes a new seek. */
    stepFrame(direction: -1 | 1): boolean;
    /** Traverse a managed video file backward without audio. True at the beginning, false if interrupted. */
    playReverse(): Promise<boolean>;
    /** Repeat a finite interval in seconds. Null cancels repetition. */
    setLoop(range: {
        start: number;
        end: number;
    } | null): void;
    /**
     * Jump near the playable edge without changing play/pause intent.
     * Omit the offset for stream-dependent headroom. False without a replay window.
     */
    goLive(secondsBehind?: number): boolean;
    /** Rewind within local live history, preserving pause. False if the full interval is unavailable. */
    instantReplay(seconds: number): boolean;
    /** Play the breaks an HLS stream announces, such as ads, over the video and
     * return to it. Follows the `com.apple.hls.interstitial` date ranges. Pass a
     * callback to draw your own controls. Applies to every source until stopped. */
    playInterstitials(changed?: (current: InterstitialBreak | null) => void): InterstitialControls;
    /** The qualities, camera angles and languages of the source. */
    readonly tracks: PlayerTracks;
    readonly subtitles: PlayerSubtitles;
    readonly sound: PlayerSound;
    readonly picture: PlayerPicture;
    /** Who plays the file: XVP, the browser, or a receiver such as a television. */
    readonly output: PlayerOutput;
    readonly navigation: PlayerNavigation;
    readonly queue: PlaybackQueue;
    readonly sync: PlaybackSync;
    /** PNG before effects. Optionally fit the longest side within 1–2048 pixels. */
    snapshot(maxSize?: number): Promise<Blob>;
    /** A picture from any moment of a file, HLS or DASH video, apart from playback.
     * Streams use their image grids or key frames, or else their lowest quality.
     * A new request cancels the previous one. */
    thumbnail(seconds: number, maxSize?: number, signal?: AbortSignal): Promise<Blob>;
    /** Whether the open source has pictures for `thumbnail()`. */
    readonly canThumbnail: boolean;
    /** Probe a finite file independently of the current playback session. */
    probe(source: PlaybackSource | Download, signal?: AbortSignal, requests?: RequestOptions): Promise<FileInfo>;
    /** Retained events of ICY, fMP4 and manifests beginning in [start, end), in media seconds. */
    metadataBetween(start: number, end: number): readonly TimedMetadata[];
    /** Local, redacted, per-source snapshot. Undefined before opening a source. */
    qualityReport(): QualityReport | undefined;
    readonly canPictureInPicture: boolean;
    setPictureInPicture(enabled: boolean): Promise<void>;
    setFullscreen(enabled: boolean): Promise<void>;
    /** Claim system controls or pass null to release them. Metadata clears on source change. */
    setMediaSession(metadata: MediaMetadataInit | null): boolean;
    /** Replace the player input bindings. Call the returned function to detach. */
    bindControls(surface: HTMLElement, config: ControlBindings): () => void;
    /** Report a network route change. True when a buffered adaptive resource
     * read was interrupted for retry against its original time and attempt limits. */
    notifyNetworkChange(): boolean;
    /** Call back when something happens. Returns a function that removes the
     * listener. Events start with the next change. */
    on<T extends keyof PlayerEvents>(type: T, listener: (event: PlayerEvents[T]) => void, options?: ListenerOptions): () => void;
    /** Receive the current snapshot and subsequent updates. Returns an unsubscribe function. */
    subscribe(listener: (playback: Playback) => void, options?: SubscribeOptions): () => void;
    /** Release workers, object URLs, audio resources and owned DOM elements.
     * `using player = await createPlayer(stage)` does this at the end of a block. */
    destroy(): void;
    /** Cancel synchronously, then await worker shutdown and browser resource
     * release. `await using` does this at the end of a block. */
    shutdown(): Promise<ShutdownReport>;
}
/** Linear gains in decoded input order, one row per output. */
export type StereoMix = {
    left: readonly number[];
    right: readonly number[];
};
export interface DynamicRange {
    /** Peak threshold in dB relative to full scale, −60 through 0. */
    thresholdDb: number;
    /** Input dB per output dB above threshold, 1 through 20. */
    ratio: number;
    /** Release time constant in milliseconds, 20 through 2000. */
    releaseMs: number;
}
/** Listener at the origin facing −Z. Positions in metres, linear gains sum to at most one. */
export interface SpatialAudio {
    model?: 'equalpower' | 'HRTF';
    objects: readonly {
        channel: number;
        x: number;
        y: number;
        z: number;
        gain: number;
    }[];
}
/** Host measurements for the selected track. Peak is linear full scale. */
export type TrackLevel = {
    peak: number;
} & ({
    gainDb: number;
} | {
    integratedLufs: number;
    targetLufs: number;
});
export type EqualizerPreset = 'flat' | 'voice' | 'bass' | 'treble';
export interface MediaAuthorization {
    /** A replacement absolute URL for the same origin and path. Only the query can change. */
    url?: string;
    /** Added to the source headers for this request only. XVP owns Range and If-Range. */
    headers?: Record<string, string>;
}
export interface RequestOptions {
    /** Browser-managed credentials on the source origin only. Defaults to omit
     * when request settings are present. Credentialed requests reject redirects. */
    credentials?: RequestCredentials;
    /** Route the source origin through a dedicated reverse proxy, preserving
     * paths and queries. Requires HTTPS or loopback. No source credentials. */
    proxyOrigin?: string;
    /** Optional HTTPS mirror of public, query-free HLS and DASH segments.
     * Paths and byte ranges must match. Never used for keys or manifests.
     * Excludes credentials, headers, proxies and authorization callbacks. */
    adaptiveMirrorOrigin?: string;
    /** Called on the host for each initial-origin request and once more on 401/403.
     * Return undefined to keep the initial request or decline a challenge.
     * The original deadline and cancellation cover both calls and both fetches. */
    authorize?: (request: {
        url: string;
        method: 'GET' | 'HEAD';
        status?: 401 | 403;
        signal: AbortSignal;
    }) => MediaAuthorization | undefined | Promise<MediaAuthorization | undefined>;
    /** Custom headers apply only to the initial origin. Redirects are rejected. */
    headers?: Record<string, string>;
    /** Extra origins allowed for subresources. Use [] for same-origin media. */
    allowedOrigins?: readonly string[];
    /** How long a request may wait for a response, in milliseconds from 1 to
     * 60000, and a media segment or download for its next bytes. Defaults to 15000. */
    timeoutMs?: number;
    /** Optional deadline per outstanding ICY or continuous TS body read, in
     * milliseconds from 1 to 60000. Excludes decoder and queue backpressure. */
    broadcastReadTimeoutMs?: number;
}
/** Initial selection and advertised video limits for Rust-managed HLS and DASH. */
export interface AdaptiveOptions {
    maxVideoBitrate?: number;
    audioLanguage?: string;
    /** Within a language tier prefer a described (true) or ordinary (false)
     * mix. Omit to keep the manifest order. This does not mix narration. */
    audioDescription?: boolean;
    /** Follow the edge with up to 5% catch-up at normal playback speed.
     * Choose 1.5 through 60 seconds. A manual rewind disables following until goLive(). */
    liveTargetSeconds?: number;
    /** Local live replay target in whole seconds from 5 to 120. Defaults to 25.
     * Browser eviction, seeks and reconnects can shorten this interval. */
    historySeconds?: number;
    /** Never choose a quality with more pixels than the player covers on screen.
     * Saves data in small players. Off by default. */
    limitToPlayerSize?: boolean;
    /** Send Common Media Client Data (CTA-5004) with every request for playback
     * analytics on the server. Off by default. */
    analytics?: AnalyticsOptions;
}
export interface AnalyticsOptions {
    /** Your identifier for the content, at most 64 printable ASCII characters. */
    contentId?: string;
    /** Your identifier for this playback, with the same limits. A random UUID
     * by default. */
    sessionId?: string;
    /** Send request headers instead of a query parameter. The server must allow
     * them with CORS. */
    headers?: boolean;
}
export interface FileOptions {
    /** Require software-decoded BT.2020 limited-range I420P10 with PQ or HLG.
     * Produce sRGB for SDR presentation on the managed file route. */
    toneMapping?: 'sdr';
    /** One or two equivalent public HLS or DASH manifests. Requires HTTPS
     * or loopback, without query strings, DRM or custom request settings.
     * Each endpoint must serve its own subresources without redirects. The next
     * one takes over from a server that fails, falls silent or stalls. */
    alternateURLs?: readonly (string | URL)[];
    /** Who plays the file. The default uses XVP's decoders and frame controls.
     * `browser` hands it to the browser's own player: a video/mp4 or audio/mp4 Blob,
     * or a public HTTPS MP4 URL, which it can also cast. That excludes embedded track
     * controls, chapters, frame stepping, thumbnails, audio delay and the equalizer.
     * A ready video can still lack audio. */
    output?: 'managed' | 'browser';
    adaptive?: AdaptiveOptions;
    requests?: RequestOptions;
    /** Prefer FFmpeg for both tracks of a finite file. */
    software?: boolean;
}
/** What to store of a stream. A file is stored as it is. */
export interface DownloadOptions {
    /** Your name for it, by which `get()` finds it. By default the whole address. Give one if
     * the address has a token that changes. */
    id?: string;
    /** Store the best quality with at most this many lines, such as 720. */
    maxHeight?: number;
    /** Store the sound in each of these languages that the stream has, such as `en`. By default
     * only the one that a player starts with. */
    audioLanguages?: readonly string[];
    /** Store the subtitles in these languages. */
    subtitleLanguages?: readonly string[];
    /** Prefer a picture in high dynamic range. */
    highDynamicRange?: boolean;
}
export type DownloadState = 'waiting' | 'running' | 'paused' | 'complete' | 'removed' | 'error';
/** A film or a stream that is stored, or on its way. `player.open()` takes it like an address:
 * once it is complete, everything comes from the disk. */
export interface Download {
    readonly id: string;
    /** The address that it was added with. */
    readonly source: string;
    readonly state: DownloadState;
    /** Why it stopped, in the state `error`. `resume()` tries again. */
    readonly error?: XvpError;
    /** How much is on the disk. */
    readonly bytes: number;
    /** How large it will be. Absent at first, and for many streams an estimate until the end. */
    readonly totalBytes?: number;
    /** From 0 to 1. */
    readonly progress: number;
    /** Stop, also after a reload, until `resume()`. What is stored stays. */
    pause(): void;
    resume(): void;
    /** Stop and delete the files. */
    remove(): Promise<void>;
    /** Resolves when it is complete. Rejects with its error, or with an AbortError if it is
     * removed, closed or no longer waited for. */
    finished(options?: {
        signal?: AbortSignal;
    }): Promise<void>;
}
/** The downloads of a page. */
export interface Downloads {
    /** The oldest first. */
    readonly list: readonly Download[];
    get(id: string): Download | undefined;
    /** Store a film or a stream on demand. One that is there already goes on, from the new
     * address. It keeps the options that it began with. */
    add(source: string | URL, options?: DownloadOptions): Download;
    /** Called for each change of a state or of the progress. Returns a function that removes the
     * listener. */
    on(type: 'change', listener: (event: {
        readonly download: Download;
    }) => void, options?: ListenerOptions): () => void;
    /** Stop everything. It goes on when a page opens the downloads again. */
    close(): void;
}
/**
 * Store films and streams, to watch them without a network. Unfinished downloads go on at once.
 * Keep the result for as long as something loads or plays from it.
 *
 * `name` keeps apart what does not belong together, such as the viewers of a shared computer.
 * `requests` applies to all of them. It is not stored, so give it each time.
 */
export declare function openDownloads({ name, requests, }?: {
    name?: string;
    requests?: RequestOptions;
}): Promise<Downloads>;
/**
 * Download and compile the engine and the packet reader before a player
 * exists, for example when a visitor points at a play button. The first
 * source then starts without waiting for either module.
 */
export declare function preload(): Promise<void>;
/**
 * Choose the SoundFont 2 instruments that MIDI files play with, of at most
 * 96 MB. Without one, or after calling this with no argument, a small built-in
 * set plays every part. A file already open keeps the instruments it has.
 */
export declare function setSoundFont(font?: Blob | URL | string): Promise<void>;
/**
 * Turn FFmpeg off for this page with `false`, before the first player opens a
 * source. XVP then never requests one of its files, so an application can leave
 * them out. A source that only FFmpeg reads fails with an `unsupported` error.
 * What plays with FFmpeg already stops at the next seek. `true` allows it again.
 */
export declare function setFFmpeg(enabled: boolean): void;
/** One channel of a playlist. */
export interface PlaylistEntry {
    readonly url: URL;
    readonly label: string;
    /** Absent for a file. */
    readonly protocol?: Exclude<Protocol, 'auto' | 'file' | 'playlist'>;
}
/** Read an M3U channel list without playing it, to let people choose. An HLS
 * playlist gives itself as the only entry. */
export declare function readPlaylist(source: string | URL, { signal, requests }?: {
    signal?: AbortSignal;
    requests?: RequestOptions;
}): Promise<readonly PlaylistEntry[]>;
/** What `auto` makes of a URL, going by the ending of its path. Throws for an
 * address that XVP does not open. Await `preload()` or `createPlayer()` first. */
export declare function detectProtocol(source: string | URL): Exclude<Protocol, 'auto'>;
export interface PlayerOptions {
    /** Play the sound through this context. The player owns it from then on. Safari starts
     * sound only in the seconds after a tap, so a page that loads the SDK because of a tap
     * makes the context and calls `resume()` while it handles that. */
    audioContext?: AudioContext;
}
/**
 * Mount one player. The caller owns the container and controls.
 *
 * @param container An element with a width and a height. The player fills it.
 */
export declare function createPlayer(container: HTMLElement, { audioContext }?: PlayerOptions): Promise<XvpPlayer>;
