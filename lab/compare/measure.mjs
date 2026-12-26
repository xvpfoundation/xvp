// Turns the pictures that a session showed into its results. The rules are in METHOD.md
// under "What is measured".
import { SECONDS } from '../../packages/xvp-web/tests/fault-origin.mjs'

/** Milliseconds that a picture of the film lasts. */
export const PICTURE = 1000 / 25
export const PICTURES = (SECONDS * 1000) / PICTURE
/** When a session ends in any case. */
export const LIMIT = 100_000
/** The longest time without a new picture that is not yet waiting. */
const GAP = 250

/** `pictures` holds one entry for each picture that the browser showed: when, the time
 * that the video element gave it, its number or null, and its height. */
export function measure({ pictures, ready, ended, error }) {
  const seen = pictures.filter(([, , number]) => number !== null)
  if (!seen.length)
    return {
      waiting: LIMIT,
      seen: 0,
      finished: 0,
      height: 0,
      wrong: 0,
      error: error ?? 'No picture',
    }
  const numbers = [...new Set(seen.map(([, , number]) => number))].sort((a, b) => a - b)
  // An element can also report its end early.
  const complete = ended !== undefined && (PICTURES - 1 - numbers.at(-1)) * PICTURE <= GAP
  const shown = new Set()
  let waiting = 0
  let last = seen[0][0]
  for (const [at, , number] of seen) {
    // A picture that comes again is nothing new to the viewer.
    if (shown.has(number)) continue
    shown.add(number)
    if (at - last > GAP) waiting += at - last
    last = at
  }
  const end = complete ? ended : LIMIT
  if (end - last > GAP) waiting += end - last
  const covered = numbers.reduce((sum, number, i) => {
    const step = i ? number - numbers[i - 1] : 1
    return sum + (step * PICTURE <= GAP ? step : 1)
  }, 0)
  const stopped = ended === undefined ? 'Not finished in time' : 'Ended before the end of the film'
  return {
    first: seen[0][0],
    open: seen[0][0] - ready,
    waiting,
    seen: covered,
    finished: Number(complete),
    height: seen.reduce((sum, [, , , height]) => sum + height, 0) / seen.length,
    // Pictures that were not the ones for their time.
    wrong: seen.filter(([, time, number]) => Math.abs(number * PICTURE - time * 1000) > 100).length,
    error: complete ? '' : (error ?? stopped),
  }
}
