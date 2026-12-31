/** One entry of a WebVTT file. */
export interface Cue {
  readonly start: number
  readonly end: number
  readonly text: string
}

const TIMES = /^((?:\d+:)?\d\d:\d\d\.\d{3})[ \t]+-->[ \t]+((?:\d+:)?\d\d:\d\d\.\d{3})/

const seconds = (time: string) =>
  time.split(':').reduce((total, part) => total * 60 + Number(part), 0)

/** Read chapters and timeline pictures. The engine reads subtitles, which can do much more.
 * The text stays as it is, because that of a picture is an address. */
export function readCues(file: string): Cue[] {
  const cues: Cue[] = []
  for (const block of file.replace(/\r\n?/g, '\n').split(/\n{2,}/)) {
    const lines = block.split('\n')
    const at = lines.findIndex((line) => TIMES.test(line))
    const [, start, end] = TIMES.exec(lines[at] ?? '') ?? []
    const text = lines
      .slice(at + 1)
      .join('\n')
      .trim()
    if (start && end && text) cues.push({ start: seconds(start), end: seconds(end), text })
  }
  return cues
}

const ESCAPES: Record<string, string> = {
  amp: '&',
  lt: '<',
  gt: '>',
  nbsp: '\u00a0',
  lrm: '\u200e',
  rlm: '\u200f',
  quot: '"',
  apos: "'",
}
// A name, the end of an element, or a time such as <00:01.500>, as in subtitles. Or an escape.
// A tag ends before the next one, or a file of open tags would take seconds.
const MARKUP = /<(?:[/a-zA-Z][^<>]*|\d+:[\d:.]+)>|&(amp|lt|gt|nbsp|lrm|rlm|quot|apos);/g

/** Read chapters. Their names have no tags, and `&amp;` is an ampersand. */
export function readChapters(file: string) {
  return readCues(file)
    .map(({ start, text }) => ({
      start,
      title: text.replace(MARKUP, (_, name?: string) => (name ? ESCAPES[name]! : '')).trim(),
    }))
    .filter(({ title }) => title)
}
