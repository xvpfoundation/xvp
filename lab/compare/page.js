// Runs one player in an empty page and notes every picture that it shows. What each
// player does here is in METHOD.md. All of them get the same treatment.
import { readNumber } from './picture-number.mjs'

const mount = document.getElementById('stage')
const { clientWidth: width, clientHeight: height } = mount
const context = new OffscreenCanvas(64, 3).getContext('2d', { willReadFrequently: true })
// [milliseconds, media time, picture number, height]
const pictures = []
const watched = new WeakSet()
const result = { ready: undefined, ended: undefined, error: undefined }
let began

function watch() {
  for (const video of mount.querySelectorAll('video')) {
    if (video.ended) result.ended ??= performance.now() - began
    if (watched.has(video)) continue
    watched.add(video)
    const next = (now, { mediaTime }) => {
      const number = readNumber(video, context)
      pictures.push([performance.now() - began, mediaTime, number, video.videoHeight])
      video.requestVideoFrameCallback(next)
    }
    video.requestVideoFrameCallback(next)
  }
}

const script = (src) =>
  new Promise((resolve, reject) => {
    const tag = Object.assign(document.createElement('script'), { src })
    tag.onload = resolve
    tag.onerror = () => reject(Error('The code of the player did not load'))
    document.head.append(tag)
  })

// A muted element may start on its own in every browser.
function element() {
  const video = document.createElement('video')
  video.muted = video.autoplay = true
  video.style.cssText = 'width:100%;height:100%'
  mount.append(video)
  return video
}

const failed = (error) => (result.error ??= String(error?.message ?? error).slice(0, 200))

// Load the code, create the player and return how to open a manifest.
const players = {
  async XVP(code) {
    const { createPlayer } = await import(code + 'index.js')
    const player = await createPlayer(mount)
    player.muted = true
    player.on('error', failed)
    return async (url) => {
      await player.open(url)
      player.play()
    }
  },
  async 'hls.js'(code) {
    await script(code + 'hls.js')
    const { Hls } = window
    const player = new Hls()
    let recovered = -Infinity
    player.on(Hls.Events.ERROR, (_, { fatal, type, details }) => {
      if (!fatal) return
      failed(details)
      if (type === Hls.ErrorTypes.NETWORK_ERROR) setTimeout(() => player.startLoad(), 1000)
      else if (type !== Hls.ErrorTypes.MEDIA_ERROR) player.destroy()
      else if (performance.now() - recovered > 5000) {
        // Its documentation does this at most once in five seconds.
        recovered = performance.now()
        player.recoverMediaError()
      }
    })
    player.attachMedia(element())
    return async (url) => player.loadSource(url)
  },
  async 'dash.js'(code) {
    await script(code + 'dash.js')
    const player = window.dashjs.MediaPlayer().create()
    player.on('error', ({ error }) => failed(error?.message))
    const video = element()
    return async (url) => player.initialize(video, url, true)
  },
  async 'Shaka Player'(code) {
    await script(code + 'shaka.js')
    const { shaka } = window
    shaka.polyfill.installAll()
    const player = new shaka.Player()
    player.addEventListener('error', ({ detail }) => {
      if (detail.severity !== shaka.util.Error.Severity.CRITICAL) return
      failed(`Shaka error ${detail.code}`)
      if (detail.category === shaka.util.Error.Category.NETWORK)
        setTimeout(() => player.retryStreaming(), 1000)
    })
    await player.attach(element())
    return (url) => player.load(url)
  },
  async 'Video.js'(code) {
    await script(code + 'video.js')
    const video = element()
    video.className = 'video-js'
    // Without a size it takes 300 by 150 pixels and limits the quality to that.
    const options = { autoplay: true, muted: true, controls: false, preload: 'auto', width, height }
    const player = window.videojs(video, options)
    player.on('error', () => failed(player.error()?.message))
    await new Promise((resolve) => player.ready(resolve))
    const types = { hls: 'application/x-mpegURL', dash: 'application/dash+xml' }
    return async (src, format) => player.src({ src, type: types[format] })
  },
}

/** Everything counts from here: the code of the player as well. */
window.run = async (name, code, url, format) => {
  began = performance.now()
  setInterval(watch, 20)
  try {
    const open = await players[name](code)
    result.ready = performance.now() - began
    await open(url, format)
  } catch (error) {
    // A picture that comes later shows that this was not the end.
    failed(error)
  }
}
/** What happened so far, with the pictures after the first `known` ones. */
window.look = (known) => ({ ...result, pictures: pictures.slice(known) })
/** What a player says about its version. */
window.versions = async (code) => {
  for (const name of ['hls.js', 'dash.js', 'shaka.js', 'video.js']) await script(code + name)
  const { Hls, dashjs, shaka, videojs } = window
  return {
    'hls.js': Hls.version,
    'dash.js': dashjs.Version ?? dashjs.MediaPlayer().create().getVersion(),
    'Shaka Player': shaka.Player.version,
    'Video.js': videojs.VERSION,
  }
}
