// The page under test. It plays, and notes every picture that it shows.
import { createPlayer } from '../../../packages/xvp-web/src/sdk'
import { readNumber } from '../../../packages/xvp-web/tests/picture-number.mjs'

const player = await createPlayer(document.getElementById('stage'))
const context = new OffscreenCanvas(64, 3).getContext('2d', { willReadFrequently: true })
const watched = new WeakSet()
// [milliseconds, position, picture number, date of the start of the timeline], and
// [milliseconds, position, state, buffered seconds ahead, rate].
const pictures = []
const moments = []
const errors = []

player.on('error', (error) => errors.push(`${error.code}: ${error.message}`))

function note(video, meta) {
  const number = readNumber(video, context)
  const { currentTime, programTime } = player.playback
  // When the timeline of the player began, if the stream tells.
  const zero = programTime === undefined ? null : programTime - currentTime * 1000
  pictures.push([performance.now(), meta.mediaTime, number, zero])
}

function watch() {
  for (const video of document.querySelectorAll('#stage video')) {
    if (watched.has(video)) continue
    watched.add(video)
    const next = (_, meta) => {
      note(video, meta)
      video.requestVideoFrameCallback(next)
    }
    video.requestVideoFrameCallback(next)
  }
  const { currentTime, state } = player.playback
  const here = player.buffered.find(
    ({ start, end }) => start <= currentTime + 0.05 && currentTime < end,
  )
  const ahead = here ? here.end - currentTime : 0
  moments.push([performance.now(), currentTime, state, ahead, player.playbackRate])
}
setInterval(watch, 50)

document.getElementById('play').onclick = () => player.play()
const shown = () => readNumber(document.querySelector('#stage video'), context)
Object.assign(window, { player, pictures, moments, errors, shown })
