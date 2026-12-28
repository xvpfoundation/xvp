import type { AdaptiveOptions, PlaylistEntry, Protocol } from 'xvp-web'

/** The protocols of a stream, without those of files and lists. */
export type StreamProtocol = Exclude<Protocol, 'auto' | 'file' | 'playlist'>

/** Something to play, and how to open it. */
export interface Choice {
  source: File | URL
  subtitles?: File[]
  /** A name to show instead of the source's own. */
  title?: string
  /** Without one it is a file. */
  protocol?: StreamProtocol
  adaptive?: AdaptiveOptions
  /** The list that it comes from. */
  entries?: readonly PlaylistEntry[]
  /** Whether it starts with its English subtitles. */
  english?: boolean
}
