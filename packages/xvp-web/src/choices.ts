import type { Rendition, TrackKind } from './sdk'

/** The qualities and languages that a viewer chose of a stream. A new connection
 * can number them differently, so this goes by what they are. */
export class Choices {
  private readonly chosen = new Map<TrackKind, Rendition>()
  private known: readonly Rendition[] = []

  /** Everything to choose from. While a connection has yet to tell, that is what
   * the last one had. */
  offer(tracks: readonly Rendition[]) {
    if (tracks.length) this.known = tracks
    else
      this.known = this.known.map((track) => ({
        ...track,
        pinned: this.chosen.get(track.kind)?.index === track.index,
      }))
    return this.known
  }

  /** Remember a choice, or that there is none. */
  choose(kind: TrackKind, index: number | null) {
    if (index === null) return void this.chosen.delete(kind)
    const track = this.known.find((one) => one.kind === kind && one.index === index)
    if (!track) throw new RangeError('Unknown adaptive track.')
    this.chosen.set(kind, track)
  }

  /** Where the choice is in the list of a connection. */
  find(kind: TrackKind, list: readonly Rendition[]) {
    const choice = this.chosen.get(kind)
    if (!choice) return
    const name = (track: Rendition) =>
      JSON.stringify([
        track.label,
        track.language,
        Boolean(track.description),
        track.machineGenerated,
        track.translation,
        track.videoRange,
      ])
    const far = ({ bandwidth }: Rendition) => Math.abs(bandwidth - choice.bandwidth)
    return list
      .filter((track) => name(track) === name(choice))
      .toSorted((a, b) => far(a) - far(b))[0]?.index
  }
}
