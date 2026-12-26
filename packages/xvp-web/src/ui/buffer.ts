// The live seek window can start well after zero. Keep holes transparent
// when a seek or a discontinuity leaves multiple islands of playable media.
export function bufferTrack(
  ranges: readonly { start: number; end: number }[],
  minimum: number,
  maximum: number,
): string {
  const span = maximum - minimum
  if (!(span > 0) || !Number.isFinite(span)) return 'none'
  const percent = (time: number) => +(((time - minimum) / span) * 100).toFixed(1) + '%'
  const stops: string[] = []
  for (const range of ranges) {
    const start = Math.max(minimum, range.start)
    const end = Math.min(maximum, range.end)
    if (!(end > start)) continue
    const a = percent(start)
    const b = percent(end)
    stops.push(`transparent ${a}, var(--buffer-color) ${a} ${b}, transparent ${b}`)
  }
  return stops.length ? `linear-gradient(to right, ${stops.join(', ')})` : 'none'
}
