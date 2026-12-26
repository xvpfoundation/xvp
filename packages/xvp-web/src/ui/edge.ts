type Range = { readonly start: number; readonly end: number }

/** How far behind live someone may watch until that counts as late, in seconds. */
const LATE = 4
/** By how much a step may come late without a meaning. */
const SLACK = 1
/** A stream that keeps less of its past needs no timeline. */
const SHORT = 20

/** Where live is. A stream arrives in steps of some seconds and plays at a distance to its end,
 * so neither its end nor that distance says whether a viewer is late. */
export class Edge {
  /** Where someone is who never stopped, and when that was so. */
  private place = -Infinity
  private since = 0
  /** The distance to the end after a step: the smallest one, and the last. */
  private usual = Infinity
  private last = 0
  private window?: Range
  /** Whether the stream forgets its past, and whether it keeps enough of it for a timeline. */
  private slides = false
  private deep = false

  /** Follow the stream. */
  note(position: number, window?: Range, now = Date.now()) {
    const before = this.window
    let place = this.place + (now - this.since) / 1000
    this.window = window
    this.since = now
    if (!window) return
    const arrived = window.end > (before?.end ?? -Infinity)
    if (arrived) {
      // The network can fall behind the stream, but nobody is later than the stream itself.
      this.usual = Math.min(this.usual, window.end - position)
      const latest = window.end - this.usual
      if (place > latest + SLACK) place = latest
    }
    const jumped = position - place > 1
    this.place = Math.max(position, place)
    if (arrived || jumped) {
      this.last = window.end - this.place
      this.deep ||= this.place - window.start >= SHORT
    }
    this.slides ||= Boolean(before) && window.start > before!.start
  }

  private at(now: number) {
    return Math.min(this.window?.end ?? Infinity, this.place + (now - this.since) / 1000)
  }
  /** Whether a place is in the past of the stream. */
  late(position: number, now = Date.now()) {
    return Boolean(this.window) && this.at(now) - position > LATE
  }
  /** Where the viewer can go. It moves evenly, also between two steps. */
  range(now = Date.now()): Range | undefined {
    const { window, deep, slides, last } = this
    if (!window || !deep) return undefined
    const end = this.at(now)
    const passed = slides ? Math.max(0, last - (window.end - end)) : 0
    return { start: Math.min(end, window.start + passed), end }
  }
}
