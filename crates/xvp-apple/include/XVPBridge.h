#pragma once
#include <stdint.h>

typedef struct {
    double a, b, c, d, x, y;
} XVPViewport;
XVPViewport xvp_apple_v1_viewport(int32_t turns, int32_t mirror, double zoom, double x, double y);

// Enlarge around a point, and move by a distance after that. Both are shares of the viewport
// from its middle, and down is positive. Width and height are the share that the whole picture
// covers without zoom, so that it does not move into the bars beside it.
typedef struct {
    double zoom, x, y;
} XVPFraming;
typedef struct {
    double zoom, point_x, point_y, by_x, by_y, width, height;
} XVPFramingChange;
XVPFraming xvp_apple_v1_reframe(XVPFraming old, XVPFramingChange change);

// Which of several tracks suits a viewer best. A question is JSON with one of the keys first
// and best, and with an offer. Returns a place in that offer, or -1 if none suits.
int32_t xvp_apple_v1_pick_track(const uint8_t *question, uintptr_t size);

// Update the first two fields of each box in place. Direction is
// -1 for leftward columns, 0 for horizontal or 1 for rightward columns.
typedef struct {
    double x, y, width, height;
    int32_t direction;
} XVPCaptionBox;
int32_t xvp_apple_v1_place_captions(double width, double height, XVPCaptionBox *boxes,
                                    uintptr_t count);

// Finite audio assembly. Both planes are writable for exactly count frames.
// The callback is synchronous and must return count or fail. Only a nonzero
// result publishes byte length and valid output offsets. Retain no pointers.
typedef struct {
    uint32_t frames, offset;
} XVPAudioInterval;
typedef uint32_t (*XVPReadAudio)(void *context, uint32_t clip, uint32_t count, float *left,
                                 float *right);
uintptr_t xvp_apple_v1_audio_sequence(uint32_t rate, uint32_t channels, double fade,
                                      XVPAudioInterval *clips, uintptr_t count, uint8_t *output,
                                      uintptr_t capacity, void *context, XVPReadAudio read);
// Each object is five doubles (channel, x, y, z, gain). Write a 56-byte
// stereo float WAVE header only when the scene and output size are valid.
int32_t xvp_apple_v1_audio_scene(uint32_t rate, uint32_t channels, uint32_t frames,
                                 const double *objects, uintptr_t count, uint8_t *header);

typedef enum __attribute__((enum_extensibility(closed))) XVPAction : uint32_t {
    XVPActionNone = 0,
    XVPActionPlay = 1,
    XVPActionPause = 2,
    XVPActionDisconnect = 3,
    XVPActionWait = 4,
    XVPActionOpen = 5,
    XVPActionFail = 6,
    XVPActionExhausted = 7,
    XVPActionResetOutput = 8
} XVPAction;

typedef struct {
    uint32_t state;
    XVPAction action;
    uint32_t delay_ms, timeout_ms, attempts, requested, live;
} XVPTransition;

typedef enum __attribute__((enum_extensibility(closed))) XVPEvent : uint32_t {
    XVPEventSnapshot = 0,
    XVPEventReady = 1,
    XVPEventLive = 2,
    // Send Play for user intent, including AVKit controls. Playing only reports progress.
    XVPEventPlay = 3,
    XVPEventPause = 4,
    XVPEventPlaying = 5,
    XVPEventWaiting = 6,
    XVPEventEnded = 7,
    XVPEventFailed = 8,
    XVPEventRetry = 9,
    XVPEventTick = 10,
    XVPEventRepositioned = 11,
    XVPEventOutputTick = 12,
    XVPEventOutputFailed = 13,
    XVPEventFallback = 14,
    XVPEventRejected = 15,
    // The active event playlist acquired a final duration.
    XVPEventBroadcastFinished = 16,
    // The live source has no window. After a longer pause, the next Play opens it again.
    XVPEventBroadcastJoined = 17,
    // The device has no network at all, or has one again.
    XVPEventNetworkLost = 18,
    XVPEventNetworkBack = 19
} XVPEvent;

typedef enum __attribute__((enum_extensibility(closed))) XVPObservation : uint32_t {
    XVPObservationOpen = 0,
    XVPObservationReady = 1,
    XVPObservationPlay = 2,
    XVPObservationPlaying = 3,
    XVPObservationPaused = 4,
    XVPObservationSeek = 5,
    XVPObservationOutputChange = 6,
    XVPObservationBuffering = 7,
    XVPObservationReconnecting = 8,
    XVPObservationEnded = 9,
    XVPObservationError = 10
} XVPObservation;
void xvp_apple_v1_observe(uint64_t id, uint64_t elapsed_ms, XVPObservation event);
// Release the UTF-8 snapshot with xvp_apple_v1_free_link.
char *xvp_apple_v1_report(uint64_t id, uint64_t elapsed_ms);

typedef enum __attribute__((enum_extensibility(closed))) XVPSeekKind : uint32_t {
    XVPSeekKindTime = 0,
    XVPSeekKindOffset = 1,
    XVPSeekKindFraction = 2
} XVPSeekKind;

// Returns a presentation timestamp, or NaN for invalid input.
double xvp_apple_v1_target(XVPSeekKind kind, double value, double position, double start,
                           double end);
uint32_t xvp_apple_v1_buffering(double video, double audio, uint32_t held);
double xvp_apple_v1_live_reserve(uint32_t outstanding, uint64_t bytes, double duration);
uint32_t xvp_apple_v1_picture_reserve(uint32_t count, uint64_t used, uint32_t outstanding,
                                      uint64_t held, uint64_t bytes, double duration, double lead);
uint32_t xvp_apple_v1_handoff_wait(uint32_t backoff_ms, uint64_t elapsed_ms, uint32_t unavailable);
typedef struct {
    double drift, target;
    uint32_t accepted, playing;
} XVPSyncDecision;
double xvp_apple_v1_live_rate(uint64_t id, uint64_t now_ms, uint64_t target_ms, uint64_t behind_ms,
                              uint64_t buffered_ms);
void xvp_apple_v1_follow(uint64_t id);
XVPSyncDecision xvp_apple_v1_sync(uint64_t id, uint32_t sequence, double length, double remote,
                                  double rate, uint32_t playing, double age, double duration,
                                  double position, double now);
uint64_t xvp_apple_v1_create(void);
uint64_t xvp_apple_v1_create_with_backups(uint8_t backups);
uint8_t xvp_apple_v1_endpoint(uint64_t id);
void xvp_apple_v1_release(uint64_t id);
XVPTransition xvp_apple_v1_step(uint64_t id, XVPEvent event, uint64_t now_ms, uint64_t position_ms,
                                uint16_t http_status);
// Milliseconds into a finite item where the connection for XVPActionOpen starts. Zero when live.
uint64_t xvp_apple_v1_resume(uint64_t id);
// XVPEventFailed for a lost transport or an HTTP status, XVPEventRejected for anything else.
XVPEvent xvp_apple_v1_failure(int32_t code);

// A poll never blocks on I/O. Video/audio transfer one retained CMSampleBuffer.
// Native, metadata and caption events transfer a UTF-8 string that must be returned to free_link.
typedef enum __attribute__((enum_extensibility(closed))) XVPOutputKind : int32_t {
    XVPOutputKindPending,
    XVPOutputKindVideo,
    XVPOutputKindAudio,
    XVPOutputKindNative,
    XVPOutputKindEnded,
    XVPOutputKindError,
    // Code 0 carries the inventory. With ICY enabled, code 1 carries a
    // JSON title string and timestamp in presentation seconds. Code 2
    // is an opted-in snapshot of the retained DASH event timeline.
    XVPOutputKindMetadata,
    XVPOutputKindCaption,
    XVPOutputKindSilence // timestamp is a seek target in seconds, or -1 to stay put.
} XVPOutputKind;

typedef struct {
    void *sample;
    char *link;
    double length, timestamp;
    XVPOutputKind kind;
    int32_t code, live;
} XVPOutput;

// Transfers the context even if startup fails. Both callbacks must be non-null.
typedef struct {
    void *context;
    uint64_t length;
    int32_t (*read)(void *, uint64_t, uint8_t *, int32_t);
    void (*release)(void *);
} XVPCustomSource;
// UTF-8 bytes borrowed only during start. Delay is in seconds.
typedef struct {
    const uint8_t *data;
    uintptr_t size;
    double delay;
} XVPTextSource;

// Changes each request before the reader sends it, on whichever thread does. The request
// and the answer are JSON with a url and headers. Returns the size of the answer, or -1 to
// send nothing. All null if the application changes none. Transfers the context even if
// startup fails.
typedef struct {
    void *context;
    int32_t (*prepare)(void *, const char *request, uint8_t *answer, int32_t capacity);
    void (*release)(void *);
} XVPPreparation;

// Start returns an opaque worker ID or zero on failure. Addresses and JSON
// are borrowed NUL-terminated strings. A null configuration selects defaults.
uint64_t xvp_apple_v1_decode(const char *address, double target);
uint64_t xvp_apple_v1_start(const char *address, double target, const char *options_json);
uint64_t xvp_apple_v1_custom_text(XVPCustomSource source, double target, const char *options_json,
                                  XVPTextSource text);
uint64_t xvp_apple_v1_start_text(const char *address, double target, const char *options_json,
                                 XVPTextSource text, XVPPreparation preparation);
void xvp_apple_v1_delay(uint64_t id, double seconds);
// The output clock was stopped because nothing is queued (1), or runs again (0).
void xvp_apple_v1_ran_dry(uint64_t id, int32_t dry);
int32_t xvp_apple_v1_equalizer(uint64_t id, const int8_t *gains, uintptr_t size);
int32_t xvp_apple_v1_audio_delay(uint64_t id, double seconds);
// Position is in seconds. Return the next submitted video timestamp in microseconds, or -1.
int64_t xvp_apple_v1_next_frame(uint64_t id, double position, uint64_t submitted);
// Monotonic deadline in seconds. -1 for an invalid picture or speed.
double xvp_apple_v1_reverse_deadline(double last, double at, double position, double speed);
// Previous distinct measured picture in microseconds. -1 at zero, -2 if unknown.
int64_t xvp_apple_v1_previous_frame(uint64_t id, double position, uint64_t submitted);
// Source frames per second from submitted video PTS since open or seek.
// Zero when busy or when fewer than 24 timestamps support a unique rate.
float xvp_apple_v1_display_rate(uint64_t worker, uint64_t submitted);
// Copy complete AVC/AAC transport groups on a background thread. Zero if unavailable.
uintptr_t xvp_apple_v1_replay(uint64_t id, uint8_t *output, uintptr_t capacity);
int32_t xvp_apple_v1_seek(uint64_t id, double target);
// Optional hint after enqueueing the first sample. The process-lifetime
// callback must return immediately on the worker thread. It can race a new
// seek or shutdown, so use an opaque generation number, never an address.
int32_t xvp_apple_v1_seek_notifying(uint64_t id, double target, uint64_t generation,
                                    void (*notify)(uint64_t));
// A paused picture only. Seek normally to refill audio before resuming.
int32_t xvp_apple_v1_reverse_picture(uint64_t id, double target);
// Synchronous custom read callbacks only. Other threads report cancelled.
int32_t xvp_apple_v1_read_cancelled(void);
// Stop requests cancellation. Finished reports when the worker has released its resources.
int32_t xvp_apple_v1_finished(uint64_t id);
XVPOutput xvp_apple_v1_poll(uint64_t id);
// For an opted-in reader, pending with code 401 requests one answer. A null
// pointer declines. The worker borrows these bytes only during the call.
int32_t xvp_apple_v1_renew_bearer(uint64_t id, const uint8_t *token, uintptr_t size);
void xvp_apple_v1_stop(uint64_t id);
char *xvp_apple_v1_captions(const uint8_t *data, uintptr_t size);
char *xvp_apple_v1_captions_for_media(const uint8_t *data, uintptr_t size, double end);
typedef struct XVPEvents XVPEvents;
XVPEvents *xvp_apple_v1_events_open(const uint8_t *data, uintptr_t size);
char *xvp_apple_v1_events_sample(const XVPEvents *events, uintptr_t index, double seconds);
void xvp_apple_v1_events_close(XVPEvents *events);
int32_t xvp_apple_v1_offline_retain(uint64_t budget, uintptr_t capacity, uint64_t incoming,
                                    const uint32_t *sizes, uintptr_t count);
intptr_t xvp_apple_v1_queue_destination(intptr_t count, intptr_t current, int32_t direction,
                                        int32_t mode);
int32_t xvp_apple_v1_valid_mix(const uint8_t *data, uintptr_t size);
double xvp_apple_v1_saved_position(double duration, double saved, double position);
// JSON input is borrowed. Release the sorted result with xvp_apple_v1_free_link.
char *xvp_apple_v1_bookmarks(double duration, const uint8_t *data, uintptr_t size);
// Borrow count triples of start, end and kind. -1 outside an interval, -2 for invalid input.
int32_t xvp_apple_v1_marker(double duration, double position, const double *data, uintptr_t count);
// What files are and which of them belong together, by their names. A question is JSON with
// one of the keys order, neighbors, subtitles and language. The answer lists places in the
// names that were sent, or one language or null. Release it with xvp_apple_v1_free_link.
char *xvp_apple_v1_library(const uint8_t *question, uintptr_t size);
// 1 video, 2 audio, 3 subtitles, 4 playlist, or 0 for anything else.
int32_t xvp_apple_v1_file_kind(const uint8_t *name, uintptr_t size);
// 1 if people keep the subtitles of a film in a folder with this name.
int32_t xvp_apple_v1_holds_subtitles(const uint8_t *folder, uintptr_t size);
// 1 if the second file is a later episode of the same series.
int32_t xvp_apple_v1_file_follows(const uint8_t *file, uintptr_t file_size, const uint8_t *next,
                                  uintptr_t next_size);
// Release the name with xvp_apple_v1_free_link.
char *xvp_apple_v1_codec_name(const uint8_t *code, uintptr_t size);
// Seconds, or -1 for a text that is no position.
double xvp_apple_v1_typed_position(const uint8_t *text, uintptr_t size);
// Sound alone is 1. It has to be longer than a film.
int32_t xvp_apple_v1_worth_resuming(double duration, double position, int32_t is_sound);
void xvp_apple_v1_free_link(char *link);
int32_t xvp_apple_v1_prefers_software(const char *address);
// Whether the name says that this is a broadcast, which only the reader plays.
int32_t xvp_apple_v1_is_broadcast(const char *address);
// A title for a decoded path that shows no secrets, or null if the server is a better one.
// Return it to free_link.
char *xvp_apple_v1_title(const char *path, int32_t is_local);

// ---- The player that runs on the shared engine ----
//
// Rust takes every decision and does no input or output. The host downloads, gives
// samples to Apple's renderers and sets their clock. All calls for one player come one at a
// time. After each, the host carries out orders until there are none, and comes back at the
// deadline.
//
// A time counts 705,600,000 units a second, which CMTime holds without loss. `now` counts
// nanoseconds on a clock that never goes back and does not stop while the device sleeps.
// `position` is the time of the renderers' clock.
#define XVP_TIMESCALE 705600000
// Stands for a time that is not there.
#define XVP_NO_TIME INT64_MIN

typedef struct XVPPlayerCore XVPPlayerCore;

// UTF-8 that belongs to whoever hands it over. Valid during the call, or until the next
// call for the same player.
typedef struct {
    const char *bytes;
    uintptr_t size;
} XVPText;

typedef enum __attribute__((enum_extensibility(closed))) XVPLane : uint32_t {
    XVPLanePicture = 0,
    XVPLaneSound = 1
} XVPLane;

typedef struct {
    uint64_t now;
    int64_t position;
} XVPMoment;

typedef struct {
    XVPText address;
    XVPText backups;     // One address in each line.
    int64_t start;       // XVP_NO_TIME for where the source wants its viewers to start.
    int64_t date;        // Since 1970.
    uint32_t kind;       // 0 if nobody knows, 1 for a stream, 2 for a file.
    uint32_t nearby;     // 1 if the bytes are on this device.
    XVPText content;     // Names the content for a delivery network, or is empty.
    XVPText session;     // Names this session for it. Without one it is told nothing.
    uint32_t in_headers; // 1 to tell it in headers instead of the address.
    uint32_t breaks;     // 1 to play the breaks of a stream, in a second player of the host.
} XVPPlayerSource;

typedef struct {
    uint64_t max_bitrate; // 0 for no limit.
    int64_t distance;     // XVP_NO_TIME for what the service wants.
    XVPText language;
    int32_t description; // -1 for no wish, or 0 or 1.
    uint32_t high_dynamic_range;
    uint32_t width, height; // Pixels that the picture covers. 0 for no limit.
    uint32_t overload;      // 0, or a height that makes the device drop frames.
    uint32_t history;       // Seconds of a live stream to keep. UINT32_MAX for the default.
} XVPPlayerPreferences;

// Get the system ready for the usual codecs, on a thread of its own. Only the first call counts.
void xvp_apple_v1_prepare(void);

// Returns null for an address or a number that makes no sense.
XVPPlayerCore *xvp_apple_v1_player_open(const XVPPlayerSource *source,
                                        const XVPPlayerPreferences *preferences);
void xvp_apple_v1_player_close(XVPPlayerCore *player);

void xvp_apple_v1_player_play(XVPPlayerCore *player, XVPMoment moment, uint32_t wanted);
void xvp_apple_v1_player_seek(XVPPlayerCore *player, XVPMoment moment, int64_t to);
void xvp_apple_v1_player_rate(XVPPlayerCore *player, XVPMoment moment, double rate);
void xvp_apple_v1_player_equalizer(XVPPlayerCore *player, const int8_t *gains, uintptr_t size);
// How much later the sound comes than the pictures, or earlier for a negative time.
void xvp_apple_v1_player_delay(XVPPlayerCore *player, XVPMoment moment, int64_t delay);
// A choice of -1 leaves it to the player.
void xvp_apple_v1_player_select(XVPPlayerCore *player, XVPMoment moment, XVPLane lane,
                                int32_t choice);
// A choice of -1 turns subtitles off.
void xvp_apple_v1_player_subtitle(XVPPlayerCore *player, XVPMoment moment, int32_t choice,
                                  int64_t delay);
void xvp_apple_v1_player_second_subtitle(XVPPlayerCore *player, XVPMoment moment, int32_t choice,
                                         int64_t delay);
void xvp_apple_v1_player_preview(XVPPlayerCore *player, XVPMoment moment, int64_t at);
void xvp_apple_v1_player_prefer(XVPPlayerCore *player, XVPMoment moment,
                                const XVPPlayerPreferences *preferences);

// What happens in the second player, which shows the breaks of a stream such as ads. The
// news tell it what to do.
typedef enum __attribute__((enum_extensibility(closed))) XVPSecond : uint32_t {
    XVPSecondReady = 0,
    XVPSecondAt = 1,    // How far it is. Say so several times a second.
    XVPSecondEnded = 2, // With its length.
    XVPSecondFailed = 3
} XVPSecond;
void xvp_apple_v1_player_second(XVPPlayerCore *player, XVPMoment moment, uint32_t number,
                                XVPSecond event, int64_t at);
// The viewer wants to leave the break that plays.
void xvp_apple_v1_player_skip(XVPPlayerCore *player, XVPMoment moment);

// What a server said before the first byte. Texts that it did not send are empty.
typedef struct {
    int64_t length;  // -1 if unknown.
    int64_t wait_ms; // Retry-After, or -1.
    XVPText range, version, date, address;
    uint32_t status; // A disk answers as a server would.
    uint32_t nearby; // It comes from this device (1), so its speed is not that of the network.
} XVPResponse;
typedef enum __attribute__((enum_extensibility(closed))) XVPCause : uint32_t {
    XVPCauseLost = 0,
    XVPCauseTimeout = 1,
    XVPCauseRefused = 2
} XVPCause;
void xvp_apple_v1_player_responded(XVPPlayerCore *player, XVPMoment moment, uint32_t id,
                                   const XVPResponse *response);
// A radio station can put the title of a song after every interval of sound bytes.
void xvp_apple_v1_player_radio_response(XVPPlayerCore *player, XVPMoment moment, uint32_t id,
                                        const XVPResponse *response, XVPText station,
                                        uint32_t interval);
void xvp_apple_v1_player_received(XVPPlayerCore *player, XVPMoment moment, uint32_t id,
                                  const uint8_t *bytes, uintptr_t size);
void xvp_apple_v1_player_finished(XVPPlayerCore *player, XVPMoment moment, uint32_t id);
void xvp_apple_v1_player_broke(XVPPlayerCore *player, XVPMoment moment, uint32_t id,
                               XVPCause cause);

// An output dropped what it was given, as the system makes it do in the background.
void xvp_apple_v1_player_lost(XVPPlayerCore *player, XVPMoment moment, XVPLane lane);
// An output cannot decode what it was given last.
void xvp_apple_v1_player_refused(XVPPlayerCore *player, XVPMoment moment, XVPLane lane);
// The first picture, or that of the last seek, is on the screen.
void xvp_apple_v1_player_landed(XVPPlayerCore *player, XVPMoment moment);
// The device has no network at all (1), or has one again (0).
void xvp_apple_v1_player_network(XVPPlayerCore *player, XVPMoment moment, uint32_t away);
// The system runs short of memory (1), or no longer does (0). Until then this source gets by
// with little.
void xvp_apple_v1_player_scarce(XVPPlayerCore *player, XVPMoment moment, uint32_t is_scarce);
void xvp_apple_v1_player_tick(XVPPlayerCore *player, XVPMoment moment);

typedef enum __attribute__((enum_extensibility(closed))) XVPReason : uint32_t {
    XVPReasonManifest = 0,
    XVPReasonMedia = 1,
    XVPReasonKey = 2,
    XVPReasonText = 3,
    XVPReasonPreview = 4,
    XVPReasonService = 5
} XVPReason;
typedef struct {
    XVPText address;
    int64_t first, last; // The bytes to ask for, or -1 for all.
    int64_t patience_ms; // Report a timeout after a silence this long. -1 for no limit.
    uint32_t id;
    XVPReason reason;
    uint32_t header, fresh, anonymous;
    XVPText headers; // One to add in each line: a name, a colon and a value.
} XVPFetch;
typedef struct {
    double rate;
    int64_t at; // XVP_NO_TIME for where it is.
} XVPClock;
typedef enum __attribute__((enum_extensibility(closed))) XVPStatus : uint32_t {
    XVPStatusLoading = 0,
    XVPStatusPaused = 1,
    XVPStatusPlaying = 2,
    XVPStatusBuffering = 3,
    XVPStatusReconnecting = 4,
    XVPStatusEnded = 5,
    XVPStatusFailed = 6
} XVPStatus;
typedef struct {
    int64_t start, end, distance;
    uint32_t live;
} XVPWindow;
typedef enum __attribute__((enum_extensibility(closed))) XVPOrderKind : uint32_t {
    XVPOrderNone = 0,
    XVPOrderFetch = 1,
    XVPOrderCancel = 2, // number
    XVPOrderSupply = 3, // lane
    XVPOrderFlush = 4,  // lane
    XVPOrderClock = 5,
    XVPOrderStatus = 6, // status, and the attempt in number
    XVPOrderWindow = 7,
    XVPOrderNews = 8,    // text: JSON with one key that names what it is
    XVPOrderCover = 9,   // data: an image
    XVPOrderPreview = 10 // data and text for a cell of an image, or number of frames and text
} XVPOrderKind;
typedef struct {
    XVPOrderKind kind;
    XVPLane lane;
    XVPStatus status;
    uint32_t number;
    XVPFetch fetch;
    XVPClock clock;
    XVPWindow window;
    XVPText text;
    XVPText data;
} XVPOrder;
// The next order. Kind none if there is nothing more to do now.
XVPOrder xvp_apple_v1_player_order(XVPPlayerCore *player);
// The next sample for a renderer, with a reference that the caller owns. Null if every
// sample was taken, or if the renderer has enough pictures for now. An order to supply comes
// when there are more, and when it needs more. Pictures are encoded, but
// those that a camera took on its side come decoded and upright. Ask for the deadline after
// the last one: a picture can wait for its decoder or for room on the screen.
void *xvp_apple_v1_player_sample(XVPPlayerCore *player, XVPLane lane);

// An indexed Blu-ray subtitle file. The caller owns it until sup_close.
typedef struct XVPSup XVPSup;
XVPSup *xvp_apple_v1_sup_open(const uint8_t *bytes, uintptr_t size);
XVPSup *xvp_apple_v1_sup_pair(const XVPSup *first, const XVPSup *second, double delay);
int32_t xvp_apple_v1_sup_visible(const XVPSup *track, double seconds);
void xvp_apple_v1_sup_close(XVPSup *track);

// The callback lends the subtitle file and one byte of text coverage
// per pixel, in rows from the top, until the call for this picture returns.
typedef struct {
    const uint8_t *pixels;
    uint32_t width, height, ink, background;
    const XVPSup *pictures;
    double seconds;
} XVPCaptionMask;
typedef XVPCaptionMask (*XVPCaptionDraw)(void *owner, double seconds, XVPText text);
void *xvp_apple_v1_player_captioned_picture(XVPPlayerCore *player, void *owner,
                                            XVPCaptionDraw draw);
// A decoder may need a picture again. Give the reader an owned copy with text.
typedef struct XVPCaptionPool XVPCaptionPool;
XVPCaptionPool *xvp_apple_v1_window_open(void);
void *xvp_apple_v1_window_picture(XVPCaptionPool *pool, const void *pixels, double at,
                                  double duration, XVPCaptionMask mask);
void *xvp_apple_v1_window_positioned_picture(XVPCaptionPool *pool, const void *pixels, double at,
                                             double duration, XVPCaptionMask mask, int32_t above);
// Each language has its own mask. Only the bottom mask carries picture subtitles.
typedef struct {
    XVPCaptionMask bottom, top;
    // Optional edge coverage, with the dimensions and lifetime of the matching text mask.
    const uint8_t *bottomEdge, *topEdge;
} XVPCaptionPair;
// Cue text and triples of UTF-16 start, end and decoration flags, borrowed during draw.
typedef struct {
    XVPText text;
    const uint16_t *decorations;
    uintptr_t count;
} XVPCaptionLine;
typedef XVPCaptionPair (*XVPDrawPair)(void *owner, double seconds, XVPCaptionLine first,
                                      XVPCaptionLine second);
void *xvp_apple_v1_player_caption_pair(XVPPlayerCore *player, void *owner, XVPDrawPair draw);
void *xvp_apple_v1_window_caption_pair(XVPCaptionPool *pool, const void *pixels, double at,
                                       double duration, XVPCaptionPair pair);
void xvp_apple_v1_window_close(XVPCaptionPool *pool);
// The next picture of the last preview, in decoding order. It is always encoded. The text of
// the order says how to hold it: flip it left to right if it is mirrored, and then turn it
// clockwise by so many quarters.
void *xvp_apple_v1_player_preview_sample(XVPPlayerCore *player);
// When to call tick, on the clock of `now`. UINT64_MAX if nothing is due.
uint64_t xvp_apple_v1_player_deadline(XVPPlayerCore *player);

// Go to the next picture, or to the one before if forward is 0. Returns its time, or
// XVP_NO_TIME if there is none. If ready is 1, the renderer has the picture and only needs
// the clock. Otherwise samples follow, as after a seek. Carry out the orders afterwards.
int64_t xvp_apple_v1_player_step(XVPPlayerCore *player, XVPMoment moment, uint32_t forward,
                                 uint32_t *ready);

// One source can follow another without a gap. Each has a player, and both share the
// renderers and their clock. Once the first one is ending (1), open the second one, and leave
// it paused. If the first has an exit and the second an entrance, put the second where they
// meet, at the exit minus the entrance, and tell the first that it leads. Then give the samples
// of the second to a renderer once the first is through with it. The second takes over when the
// clock is at the exit.
uint32_t xvp_apple_v1_player_ending(XVPPlayerCore *player);
// What the one before knows about the connection. Call this before anything else.
void xvp_apple_v1_player_expect(XVPPlayerCore *player, XVPPlayerCore *before);
// On the clock of the renderers. XVP_NO_TIME if nothing can follow now.
int64_t xvp_apple_v1_player_exit(XVPPlayerCore *player);
// On the timeline of the source. XVP_NO_TIME if it is not ready to follow.
int64_t xvp_apple_v1_player_entrance(XVPPlayerCore *player);
// Whether another one follows at the exit (1). Then this one is not over there.
void xvp_apple_v1_player_lead(XVPPlayerCore *player, uint32_t leads);
// Whether a renderer has all samples of this source (1).
uint32_t xvp_apple_v1_player_through(XVPPlayerCore *player, XVPLane lane);
// Where the timeline of this source is zero on the clock. All times of its samples, its
// orders and its moments are on the clock. As long as it follows (1), another one plays.
void xvp_apple_v1_player_place(XVPPlayerCore *player, int64_t at, uint32_t follows);

typedef struct {
    int64_t buffered; // How far the media reaches without a gap.
    double speed;     // Bits per second, or 0.
    uint64_t received, kept;
    uint64_t waited_ms;
    uint32_t stalls;
} XVPHealth;
XVPHealth xvp_apple_v1_player_health(XVPPlayerCore *player);
// Write up to capacity pairs of start and end. Returns how many there are.
uintptr_t xvp_apple_v1_player_buffered(XVPPlayerCore *player, int64_t *pairs, uintptr_t capacity);

// ---- Downloads ----
//
// Rust says what belongs to a film or a stream. The host loads it into a folder that belongs
// to this one download. All calls for one download come one at a time. After each, the host
// asks for the next step until there is none, and comes back when it is due.

typedef struct XVPDownload XVPDownload;

typedef struct {
    uint32_t max_height; // 0 for no limit.
    uint32_t high_dynamic_range;
    XVPText audio, subtitles; // One language in each line.
} XVPDownloadChoice;
// Returns null without an address. A player opens this address later, with any query.
XVPDownload *xvp_apple_v1_download_new(XVPText address, const XVPDownloadChoice *choice);
// The file that holds the state.
#define XVP_DOWNLOAD_STATE "download.xvp"
// Go on from that file. Returns null if it is damaged. Then start anew, and nothing is lost.
XVPDownload *xvp_apple_v1_download_read(const uint8_t *state, uintptr_t size);
void xvp_apple_v1_download_close(XVPDownload *download);
// Tell of every other file in the folder before the first step.
void xvp_apple_v1_download_found(XVPDownload *download, XVPText name, uint64_t bytes);
// The system still loads this file for a process that has ended. Tell before the first step.
void xvp_apple_v1_download_expect(XVPDownload *download, XVPText name);
// Load from another address from now on, such as one with a new token.
void xvp_apple_v1_download_renew(XVPDownload *download, XVPText address);

typedef enum __attribute__((enum_extensibility(closed))) XVPDownloadStepKind : uint32_t {
    XVPDownloadStepNone = 0,
    // Load this into memory, at most XVP_DOWNLOAD_READ bytes, and call received.
    XVPDownloadStepRead = 1,
    // Load this into a file. Give it its name once all of it is there, and call stored. A name
    // with an underscore belongs to no file of a download.
    XVPDownloadStepStore = 2,
    XVPDownloadStepWrite = 3,  // Write data into a file in the same way.
    XVPDownloadStepDelete = 4, // Nothing needs this file.
    // data: JSON with a code, a message and perhaps a status. Stop what is on its way, and say
    // nothing about it. The next step tries again.
    XVPDownloadStepFailed = 5,
    XVPDownloadStepDone = 6
} XVPDownloadStepKind;
#define XVP_DOWNLOAD_READ 8388608
typedef struct {
    XVPDownloadStepKind kind;
    XVPReason reason;
    XVPText name, address;
    int64_t first, last; // The bytes to ask for, or -1 for all.
    XVPText data;
} XVPDownloadStep;
XVPDownloadStep xvp_apple_v1_download_next(XVPDownload *download, uint64_t now);
// When there is something to do again, on the clock of `now`. UINT64_MAX if nothing is due.
uint64_t xvp_apple_v1_download_due(XVPDownload *download);

typedef struct {
    uint32_t good;
    int64_t total; // The length of the whole resource, or -1.
} XVPDownloadVerdict;
// Whether this is what was asked for, with so many bytes behind the answer. A file (1) needs
// all of it.
XVPDownloadVerdict xvp_apple_v1_download_judge(const XVPResponse *response, int64_t first,
                                               int64_t last, uint64_t bytes, uint32_t is_file);
void xvp_apple_v1_download_received(XVPDownload *download, XVPText name, const uint8_t *bytes,
                                    uintptr_t size, XVPText address, int64_t total);
void xvp_apple_v1_download_stored(XVPDownload *download, XVPText name, uint64_t bytes,
                                  int64_t total);
// The answer was not good.
void xvp_apple_v1_download_refused(XVPDownload *download, uint64_t now, XVPText name,
                                   const XVPResponse *response);
void xvp_apple_v1_download_broke(XVPDownload *download, uint64_t now, XVPText name, XVPCause cause);

typedef struct {
    uint64_t bytes;
    int64_t total;   // Of everything, or -1.
    uint32_t exact;  // 0 if the total is a guess. It gets better.
    double fraction; // From 0 to 1. It never goes back.
} XVPDownloadProgress;
// With the bytes that have arrived of files that are not complete.
XVPDownloadProgress xvp_apple_v1_download_progress(XVPDownload *download, uint64_t arriving);
// Whether the rest has room on a disk with so many free bytes. What is arriving takes room
// already.
uint32_t xvp_apple_v1_download_fits(XVPDownload *download, uint64_t arriving, uint64_t free);

// A complete download, for a player. Any number of threads can ask it.
typedef struct XVPOffline XVPOffline;
// Opens the file that holds the state. Returns null if something is missing.
XVPOffline *xvp_apple_v1_offline_open(const uint8_t *state, uintptr_t size);
void xvp_apple_v1_offline_close(XVPOffline *offline);
// 1 for a stream, or 0 if this is one file.
uint32_t xvp_apple_v1_offline_is_stream(const XVPOffline *offline);
#define XVP_DOWNLOAD_NAME 64
typedef struct {
    uint32_t known; // 0 if the address does not belong to this download.
    uint32_t name;  // The length of the name.
    uint64_t total; // The length of the whole resource.
    uint64_t first; // Where the bytes begin in the file.
    uint64_t count; // How many follow each other there. 0 behind the end.
} XVPDownloadPlace;
// Find these bytes of an address. Ask again for those that are not in the first file. There is
// room for XVP_DOWNLOAD_NAME bytes at `name`.
XVPDownloadPlace xvp_apple_v1_offline_find(const XVPOffline *offline, XVPText address,
                                           uint64_t first, uint64_t last, char *name);
