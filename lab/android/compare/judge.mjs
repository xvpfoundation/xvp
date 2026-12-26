// What the lines of the test app and the times of the display mean.
import { QUALITIES, RATE } from './films.mjs'

const pictures = (nanoseconds) => (nanoseconds / 1e9) * RATE

/** The answers of a scene in the lines of the app. */
export function answers(scene, seen) {
  const sights = seen.filter(({ step }) => step === 'see')
  if (scene.startsWith('start')) {
    const [first] = sights
    const { ms: moves } = seen.find(({ step }) => step === 'moves')
    return { first: first.ms, under: first.under, moves, height: QUALITIES[first.quality]?.height }
  }
  if (scene.startsWith('seek')) {
    const [, near, far, back] = sights
    return { near: near.ms, far: far.ms, back: back.ms }
  }
  if (scene === 'queue') return { gap: sights[1].since, next: sights[2].ms }
  if (scene === 'play') {
    const last = seen.findLast(({ step }) => step === 'look')
    const should = pictures(last.at - sights[0].at)
    return { speed: Math.round((100 * (last.number - sights[0].number)) / should) }
  }
  return {}
}

/**
 * What was wrong with a run, if anything. The film has to move on, or to stand still in a pause. How well it moves is
 * another question: the sound device of a busy emulator is slow, and every player waits for that one.
 */
export function problem(scene, seen, hasSound) {
  const looks = seen.filter(({ step }) => step === 'look')
  if (!looks.length) return 'Nobody looked at the end'
  if (scene === 'pause') {
    const [before, after] = looks
    if (before.number < RATE) return `It had only played ${before.number} pictures before the pause`
    if (after.number !== before.number)
      return `It went from ${before.number} to ${after.number} in the pause`
  } else {
    const last = looks.at(-1)
    const before = seen.findLast(({ step }) => step === 'see')
    const should = Math.round(pictures(last.at - before.at))
    const did = last.number - before.number
    if (last.film !== before.film)
      return `It was in film ${last.film} at the end and not in ${before.film}`
    if (did < should / 2 || did > should + RATE)
      return `It played ${did} pictures at the end and not ${should}`
  }
  if (!hasSound) return 'No sound'
}

/** How many pictures were on the display between two moments, and how even their rhythm was. Times are in ns. */
export function rhythm(times, begin, end) {
  const inside = [...times].filter((it) => it >= begin && it < end).sort((a, b) => a - b)
  const step = 1e9 / RATE
  const gaps = inside.slice(1).map((it, i) => it - inside[i])
  const off = gaps.reduce((sum, it) => sum + Math.abs(it - step), 0) / (gaps.length || 1)
  return {
    shown: inside.length,
    missing: Math.max(0, Math.round(pictures(end - begin)) - inside.length),
    uneven: Math.round(off / 1e4) / 100,
    late: gaps.filter((it) => it > 1.5 * step).length,
  }
}
