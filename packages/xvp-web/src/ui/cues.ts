/** One entry of a WebVTT file. */
export interface Cue {
  readonly start: number
  readonly end: number
  readonly text: string
}

const TIMES = /^((?:\d+:)?\d\d:\d\d\.\d{3})[ \t]+-->[ \t]+((?:\d+:)?\d\d:\d\d\.\d{3})/

const seconds = (time: string) =>
  time.split(':').reduce((total, part) => total * 60 + Number(part), 0)

/** Read chapters and timeline pictures. The engine reads subtitles, which can do much more. */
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
