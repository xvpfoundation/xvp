// Judge the whole uninterrupted interval after the existing motion, audio,
// pause and replay assertions. Keep a passing continuity observation distinct
// from a clean delivery run, including drops hidden by a counter reset.
export function strictSoak(result, seconds) {
  if (result.status !== 'pass') return result
  const samples = result.samples
  const fail = (reason) => ({ ...result, status: 'fail', reason })
  if (
    !samples?.length ||
    !Number.isFinite(result.observedMs) ||
    !(result.observedMs >= seconds * 1000) ||
    samples.at(-1)?.observedMs !== result.observedMs
  )
    return fail('Incomplete soak observation')
  if (result.firstDrop?.length)
    return fail('Native video reported a drop at ' + result.firstDrop.at(-1).elapsedMs + ' ms')
  const counters = ['drops', 'retries']
  if ('bufferingEvents' in result || samples.some((s) => 'playheadMs' in s))
    counters.push('bufferingEvents', 'elementReplacements')
  for (const sample of samples) {
    for (const name of counters) {
      if (sample[name] !== 0)
        return fail('Uninterrupted soak requires zero ' + name + ' at ' + sample.observedMs + ' ms')
    }
  }
  for (const name of counters) {
    if ((name !== 'retries' || name in result) && result[name] !== 0)
      return fail('Uninterrupted soak requires zero final ' + name)
  }
  return result
}
