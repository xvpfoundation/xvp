const pad = (value: number) => String(value).padStart(2, '0')

/** Elapsed time, such as 1:02:03. */
export function clock(seconds: number) {
  // A paused video stops one thousandth before its end. That is the end to a viewer.
  const whole = Number.isFinite(seconds) ? Math.max(0, Math.floor(seconds + 0.002)) : 0
  const minutes = Math.floor(whole / 60)
  const hours = Math.floor(minutes / 60)
  return (hours ? hours + ':' + pad(minutes % 60) : minutes) + ':' + pad(whole % 60)
}
