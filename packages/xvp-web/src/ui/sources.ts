import type { OpenOptions, Protocol } from '../sdk'
import type { PlayerChoice, PlayerItem } from './player'

/** Streams whose address may not tell what they are. */
const TYPES: Record<string, Protocol> = {
  'application/vnd.apple.mpegurl': 'hls',
  'application/x-mpegurl': 'hls',
  'audio/mpegurl': 'hls',
  'application/dash+xml': 'dash',
  'video/mp2t': 'ts',
}

/** The title that the attributes and the children of the element describe. */
export function describe(host: HTMLElement): PlayerItem | undefined {
  const text = (name: string) => host.getAttribute(name) || undefined
  const all = <K extends 'source' | 'track'>(name: K) =>
    [...host.children].filter(
      (child): child is HTMLElementTagNameMap[K] => child.localName === name,
    )
  const choices = all('source')
    .filter(({ src }) => src)
    .map(({ src, type, height }): PlayerChoice => {
      const protocol = TYPES[type.split(';')[0]!.trim().toLowerCase()]
      return { source: src, height: height || undefined, options: protocol && { protocol } }
    })
  const source = text('src') ?? choices
  if (!source.length) return undefined
  const options: OpenOptions = {}
  const protocol = text('protocol')
  if (protocol) options.protocol = protocol as Protocol
  const start = Number(text('start'))
  if (start > 0) options.startTime = start
  const tracks = all('track').filter(({ src }) => src)
  return {
    source,
    options,
    title: text('heading'),
    poster: text('poster'),
    subtitles: tracks
      .filter(({ kind }) => kind === 'subtitles' || kind === 'captions')
      .map((track) => ({
        source: track.src,
        label: track.label || undefined,
        language: track.srclang || undefined,
        default: track.default,
      })),
    chapters: tracks.find(({ kind }) => kind === 'chapters')?.src,
    thumbnails: tracks.find(({ kind, label }) => kind === 'metadata' && label === 'thumbnails')
      ?.src,
  }
}
