# Network, downloads and protection

Requests of your own, playback without a network, and streams that need a license. `player` comes from [`createPlayer`](../README.md#the-engine-alone).

## Network access

Pass request settings to `open` or `probe` for media hosted behind access controls.

```ts
const requests = {
  headers: { Authorization: 'Bearer ' + token },
  allowedOrigins: ['https://cdn.example.org'],
  timeoutMs: 8000,
}
await player.open(url, { requests })
```

Headers apply only to the initial origin, including range readers, seeks and retries.
The initial origin is always permitted. An empty `allowedOrigins` list restricts all
requests to it. Omitting the list allows other origins without the supplied headers.
Custom headers or an explicit origin list [reject redirects](https://developer.mozilla.org/en-US/docs/Web/API/Response/redirected#disallowing_redirects).
Provide final URLs and configure CORS for any required preflight requests.
Request settings omit cookies by default. XVP reserves Range and If-Range. License callbacks
manage their own requests. Native HLS cannot enforce this policy and fails closed.

For browser-managed sessions, set `requests.credentials` to `'same-origin'`
or `'include'`. XVP applies this only to the initial origin and rejects
redirects. Other origins always get `'omit'`. The browser stores cookies
according to its [Fetch credentials policy](https://developer.mozilla.org/en-US/docs/Web/API/RequestInit#credentials).
Cross-origin servers must allow credentials and the specific app origin
under [CORS](https://developer.mozilla.org/en-US/docs/Web/HTTP/Guides/CORS).
Browser privacy settings still apply. XVP cannot inspect HttpOnly cookies
or provide an isolated cookie jar.

To route public files or streams through your own reverse proxy, use a
dedicated HTTPS origin mapped to one upstream. Loopback HTTP is allowed
for development.

```ts
await player.open('https://media.example.org/show/index.m3u8', {
  protocol: 'hls',
  requests: { proxyOrigin: 'https://mirror.example.org' },
})
```

The proxy receives the original path and query, including on range reads.
Use trusted proxies only and keep secrets out of the URLs. Relative manifest
links resolve against the source. Other origins are denied unless you list
them in `allowedOrigins`, which allows direct requests to those origins.
Redirects, credential inclusion, source headers and authorization callbacks
are disabled in proxy mode. Open the proxy URL directly to authenticate to
it. The host supplies the reverse proxy and controls upstream access.
This option leaves the system HTTP and SOCKS settings untouched.

For short-lived access, supply an `authorize` callback. This example uses a
host token service. The service should cache valid tokens and coalesce
concurrent refreshes from independent audio and video readers.

```ts
await player.open(url, {
  requests: {
    allowedOrigins: [],
    async authorize({ url, status, signal }) {
      const token = await session.token({ refresh: status !== undefined, signal })
      signal.throwIfAborted()
      return { headers: { Authorization: 'Bearer ' + token } }
    },
  },
})
```

XVP calls the host before each request to the source origin, including
worker range reads, playlist loads and managed stream requests. The callback
receives the original absolute `url`, `method`, `signal` and an optional
`status`. Use the URL to restrict which resources can receive a token.
Return `{ url: signedURL }` to replace the query on that same origin and
path, or provide request-specific headers. A returned header overrides a
static header of the same name. Avoid putting credentials in logged URLs.

On HTTP 401 or 403, XVP allows one challenge per read within the original
deadline, unless the response exposes `Retry-After`. Return the complete
replacement settings. Returning `undefined` before a request keeps the base
settings and returning it on a challenge declines the retry. Provider
errors abort the read. Honor the signal to stop pending work on cancellation.
XVP discards late results. The callback disables redirects and never runs
for an additional origin. License requests have their own callback.

For files served in ranges, expose a strong `ETag` on the probe and all
partial responses. XVP checks it across tracks and seeks and stops if the
file changes. A read retries up to five times over six seconds after a
network interruption or transient HTTP error, within its original timeout. A
visible `Retry-After` disables these retries. Without a strong tag, XVP checks
the available range and size headers but cannot detect same-size replacements.

When a read still fails after the first picture, playback continues from
queued media and XVP opens new readers at the playhead. During a reader
outage, each seek replaces the target without bypassing the wait. The
player stays paused if it was paused. `playback.retries` counts started
replacements, excluding cancelled timers and individual range retries.
XVP waits 1, 2, 4, 8
and 15 seconds between attempts and allows five in ten minutes. Playback that lasts
for a minute gives all five back. Unresolved HTTP 401, 403,
404 and 410 end playback at once. On-demand HLS and DASH reconnect under the
same budget and resume where they stopped. Before that, playback goes on to the
end of the loaded media while XVP asks every few seconds for what is missing. A
paused player asks again with the next play or seek. A segment that is missing (404 or 410) first gets another chance: a live stream asks again up to three times,
because an encoder can list a segment just before it is ready. Then XVP
continues in another quality that has it. A DASH manifest with numbered segments
lets the clock alone tell which of them exist. If that clock is wrong, XVP learns
from the first missing segments how much later to ask for all others.

Timeouts cover individual requests from 1 through 60,000 ms. The default is
15,000 ms. For media segments and downloads the time starts again
whenever data arrives, so a slow but steady connection never times out. For a
continuous TS or ICY response, `timeoutMs` covers the
handshake, including authorization. To also bound time spent waiting for
the next chunk, supply `broadcastReadTimeoutMs` (1 through 60,000 ms).
This second deadline is off by default. It runs only while a read is
pending, so time spent consuming buffered data does not count. A timeout
cancels the body and follows normal stream failure and reconnect rules.
Independent startup and stall watchdogs still apply.
Use `player.probe(url, signal, requests)` for a file.
The entire probe has a separate 15-second deadline even with a longer read timeout.

### Network changes during adaptive playback

When your host detects a network change, call
`player.notifyNetworkChange()`. For example, listen for a return to
connectivity while the player is mounted. Remove the listener at teardown.

```ts
const connectionEvents = new AbortController()
window.addEventListener('online', () => player.notifyNetworkChange(), {
  signal: connectionEvents.signal,
})
// Before destroying the player
connectionEvents.abort()
```

A true return means XVP interrupted a pending HLS or DASH media read.
It keeps the buffered ranges and decoder, discards the incomplete response
and retries the same resource with the ordinary delay and original
deadline. The notification spends the existing retry budget. Additional
notifications cannot restart that read again. It cannot select the physical
interface or guarantee the next request will succeed. Network changes can
also occur while a browser stays online.

This applies to a ready Media Source presentation with buffered data,
without DRM, custom headers, authorization callbacks or cookies. Key,
manifest, text, incremental DASH and browser-managed requests keep their
own behavior. Replacing the source cancels any pending retry.

### Alternate CDN for public segments

```ts
await player.open('https://primary.example.org/channel/master.m3u8', {
  protocol: 'hls',
  requests: { adaptiveMirrorOrigin: 'https://mirror.example.org' },
})
console.log(player.playback.mirroredResources)
```

Choose a trusted HTTPS mirror with byte-identical public resources at
the same paths. Use loopback HTTP only for development. The browser
must be able to read both origins through CORS. This option shares paths
with the mirror. Do not use it for private content or paths containing
tokens. It rejects custom headers, credentials, proxy settings and
authorization callbacks. If you also supply `allowedOrigins`, include
the mirror there. Without that list, the only additional destination
enabled is the mirror for failover. Redirects are rejected.

XVP distinguishes segments, initialization
data and indexes from manifests and key requests. Only resources from
the initial origin with no query are eligible. Each resource starts at
the primary. A network failure or HTTP 408, 500, 502, 503 or 504 can
move the request to the mirror after the first backoff. The original
deadline, cancellation, byte range and retry budget still apply.
Expose `Retry-After` through CORS to suppress retries on that response.
A response hidden by CORS looks like a network error. Files, text tracks
loaded separately, manifests and key requests do not use this recovery.
`mirroredResources` counts complete mirror responses for this source.
`retries` still counts full connection replacements.

## Watch without a network

Store films and streams on demand, and open them like any other source:

```ts
import { openDownloads } from 'xvp-web'

const downloads = await openDownloads()

const film = downloads.add('https://media.example.org/film/master.m3u8', {
  maxHeight: 720,
  audioLanguages: ['en', 'fr'],
  subtitleLanguages: ['en'],
})
await film.finished()
await player.open(film)
```

It takes files, HLS, DASH and Smooth Streaming, clear or with AES-128 keys. Of a stream it stores
one quality: the best that the browser plays up to `maxHeight`, with the sound and the subtitles
you ask for. A download that is complete plays from the disk alone, and without the
[ad breaks](streams.md#program-dates-date-ranges-and-ad-breaks) of its stream. Before that, a player plays it
from its server.

Show how far each one is:

```ts
downloads.on('change', ({ download }) => {
  const { id, state, progress, bytes, totalBytes, error } = download
  row(id).update(state, progress, error?.message)
})
```

| State      | Meaning                                                                     |
| ---------- | --------------------------------------------------------------------------- |
| `waiting`  | It starts after the ones before it, or when there is a network again        |
| `running`  | It loads. `progress` goes from 0 to 1                                       |
| `paused`   | Somebody called `pause()`. It stays so after a reload, until `resume()`     |
| `complete` | It plays without a network                                                  |
| `error`    | It stopped because of `error`. `resume()` goes on from there                |
| `removed`  | `remove()` was called, here or in another page. It is no longer in the list |

Beside the [codes of a player](../README.md#handle-errors), `error.code` can be `live` for a live stream and
`space` if the disk is full. A stream that needs a license gives `drm`, and a file whose server does
not answer ranges gives `unsupported`.

**After a reload.** Downloads live in the page, so they stop with it. The next `openDownloads()`
finds all of them and goes on with those that were not paused. What is stored stays, and at most
the files on their way are loaded again.

**Several pages.** If several pages open the same downloads, one of them loads. A pause, a new
address and a removal count for all of them. A page lists what was there when it opened the
downloads, and what it added itself.

**Addresses that expire.** A download is known by its whole address. If that has a token, give the
download a name of your own, and add it again with the new address. It goes on with the files it
has:

```ts
downloads.add(await signedAddress('film-7'), { id: 'film-7' })
```

**Requests.** `openDownloads({ requests })` takes the same [settings](#network-access) as a
player, including `authorize`. They are not stored, so give them each time. A download sends no
cookies unless `requests.credentials` says so.

**Accounts.** `openDownloads({ name })` keeps the downloads of one name apart from all others. It
is not a protection: every script of your site can read them. Remove them when somebody signs out.

**Room.** The files are in the
[private file system](https://developer.mozilla.org/docs/Web/API/File_System_API/Origin_private_file_system)
of your origin, which needs HTTPS or localhost and is missing in private windows of some browsers.
There `openDownloads()` rejects with `unsupported`. With the first `add()`, XVP asks the browser to
keep them. Without that, a browser can delete all data of a site when it needs room, and Safari
does after seven days of use without a visit.

**Your own files.** Without a network, the page has to come from somewhere too. Keep it and the
files of the SDK with a service worker. `requests`, `alternateURLs`, `response`, `drm` and
`output: 'browser'` do not apply when you open a download.

`close()` stops everything until the downloads are opened again. A player still needs them, so keep
them open while one of them plays.

## Protected streams

For protected DASH and sample-encrypted fMP4 HLS, name a license service for each key
system that you have one for. XVP uses the first one that the browser has:

```ts
await player.open(url, {
  drm: {
    systems: {
      'com.widevine.alpha': { license: 'https://licenses.example.org/widevine' },
      'com.microsoft.playready': { license: 'https://licenses.example.org/playready' },
      'com.apple.fps': {
        license: 'https://licenses.example.org/fairplay',
        serverCertificate: 'https://licenses.example.org/fairplay.cer',
      },
    },
  },
})
```

XVP sends the challenge of the key system as the body of a POST request without cookies, and
takes the license from the body of the answer. For headers of your own, make `license` an
object with a `url` and `headers`. Serve the app in a secure context. Supply `configurations`
for the title's codec and robustness requirements. The default capabilities request AVC and
AAC. A provider can also supply `initData` when initialization data is absent from the media.

An HLS master playlist can name its keys with `EXT-X-SESSION-KEY`. XVP then asks for the license
while the other playlists load, if there is only one key for the key system. It asks a second
time if the `pssh` box in the media is not the same, or if the first license was refused. Only a
license that the media needs can fail playback. An AES-128 key loads early in the same way, up to
two of them.

Many services want something else around the challenge. Then make the exchange yourself, in a
function. With a single key system, its name can stand beside it:

```ts
await player.open(url, {
  protocol: 'dash',
  drm: {
    keySystem: provider.keySystem,
    async license(challenge, signal, messageType) {
      const endpoint = messageType === 'license-renewal' ? '/renew' : '/license'
      const response = await fetch(endpoint, {
        method: 'POST',
        body: new Uint8Array(challenge),
        signal,
      })
      if (!response.ok) throw new Error('License rejected')
      return new Uint8Array(await response.arrayBuffer())
    },
  },
})
```

The application controls the license endpoint and provider-specific message
format. By default sessions are temporary. Replacing the source closes them. The player
supports up to 32 distinct initialization records per connection.
License callbacks receive the CDM's [message type](https://www.w3.org/TR/encrypted-media-2/#dom-mediakeymessagetype)
as their third argument. Handle every type required by the chosen provider.
Messages run in order per session, including renewal during playback.
The connection permits 32 outstanding challenges and up to 1 MiB per
initialization record, challenge or response. The default 15-second
deadline covers each callback and CDM update once processing starts.
Set `licenseTimeoutMs` to an integer from 1 to 120000 to override it.
Opening and playback stall deadlines can end the connection earlier.
Pass the supplied signal to the license service. An overdue exchange
retires the connection. Late responses cannot update a replacement session.

For a service requiring a particular output policy, set `minHdcpVersion`
to a [registered version](https://www.w3.org/TR/eme-hdcp-version-registry/#registry)
such as `'2.2'`. The player requests the selected CDM's
[policy status](https://www.w3.org/TR/encrypted-media-2/#dom-mediakeys-getstatusforpolicy)
before fetching the adaptive presentation. Without this option, the manifest and the first
segments load while the browser prepares the keys. An unavailable API, rejection
or status other than `usable` fails the protected open. A reported output
restriction ends playback. With this option, downscaling also ends playback.
A successful query is a capability hint. Keep provider-required robustness
in every configuration and enforce the output policy in the license.
Physical link protection and secure decode require independent verification.

An `XvpError` with the code `drm` says in its `message` what failed: the key system, its
certificate, the license request, its deadline or the output protection. `status` holds the
answer of the license service, and `cause` what your function threw.

The installed SDK played encrypted DASH and HLS using Clear Key in Chrome
and Playwright Firefox. In Playwright WebKit, MediaSource supplied `sinf`
initialization data for the same fixture. Its Clear Key module accepted
`cenc` and `keyids` but rejected `sinf`, so the test reports that playback
check as skipped. Safari and commercial CDMs require separate testing: Widevine, PlayReady
and FairPlay have only been tried with stand-ins so far.

### Stored licenses

Use a provider that authorizes persistent playback and supports the
[browser's stored license flow](https://www.w3.org/TR/encrypted-media-2/#example-stored-license).
Obtain the user's consent first. The browser may require permission or
reject persistent storage. The host supplies the service, authorization,
the title's initialization data, and a private index scoped to the current
origin, account, key system and title. Keep all identifiers out of logs.

```ts
import { manageOfflineLicense } from 'xvp-web'

// An explicit download action. provider.drm includes the license callback.
await manageOfflineLicense(
  { ...provider.drm, initData: provider.initData },
  {
    action: 'acquire',
    async saveId(id, signal) {
      await account.recordPending(title, id, signal)
    },
  },
  signal,
)
await account.confirm(title)

// On a later open, use only the saved licenses for this title.
const ids = await account.sessionIds(title)
await player.open(url, {
  protocol: 'dash',
  drm: { ...provider.drm, storedSessionIds: ids },
})

// On an explicit removal action, close every player using the title first.
await player.shutdown()
for (const sessionId of ids) {
  await manageOfflineLicense(provider.drm, { action: 'release', sessionId }, signal)
  await account.forget(title, sessionId)
}
```

Acquisition handles one license request per operation. Save the opaque
ID durably before returning from `saveId`. A failed write prevents the
license update. Keep pending IDs if an operation is interrupted, including
during a CDM update. Release them before retrying acquisition. Release
accepts an absent record and forwards the CDM's release message for
provider acknowledgement when present. Retain the ID if that fails.
A release may require connectivity. The SDK limits these operations to
four at once per module. The entire operation shares `licenseTimeoutMs`,
including ID storage and provider calls. No individualization exchanges
are supported during acquisition or release.

For playback, pass 1–32 distinct, nonempty IDs of at most 512 characters
and omit `initData`. The browser retains the keys. The SDK requires every
session to load before requesting media. It never acquires new licenses
in this mode. The supplied license callback still handles renewals.
Closing the player preserves stored licenses. Clearing site data, expiry,
or eviction can make a title unavailable. The app must separately provide
the adaptive manifest and segments for disconnected use, for example via
a same-origin service worker. [Downloads](#watch-without-a-network) refuse streams
that need a license.
