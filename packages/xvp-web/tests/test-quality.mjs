import assert from 'node:assert/strict'

export async function checkQuality(page, url) {
  const sample = await page.evaluate(async (origin) => {
    const p = window.player
    p.volume = 0
    const cancelled = p.open(origin + '/hang?token=private').catch((e) => e.name)
    await p.open(origin + '/movie.mp4?token=private')
    if ((await cancelled) !== 'AbortError') throw Error('Missing cancellation')
    p.subtitles.load('WEBVTT\n\n00:00.000 --> 00:01.000\nprivate\n')
    p.play()
    const deadline = performance.now() + 5000
    while (p.playback.currentTime < 0.15) {
      if (performance.now() > deadline) throw Error('No playback')
      await new Promise(requestAnimationFrame)
    }
    p.pause()
    const played = p.qualityReport()
    if (![played, played.events, ...played.events].every(Object.isFrozen))
      throw Error('Mutable event report')
    p.seek(1)
    const sought = p.qualityReport()
    const bad = await p.open(origin + '/missing?token=private', { protocol: 'playlist' }).then(
      () => false,
      () => true,
    )
    if (!bad) throw Error('Accepted missing playlist')
    const failed = p.qualityReport()

    const bytes = await (await fetch(origin + '/movie.mp4')).blob()
    await p.open(new File([bytes], 'private.mp4', { type: 'video/mp4' }), {
      protocol: 'file',
      output: 'browser',
    })
    const initial = p.qualityReport()
    for (let i = 0; i < 150; i++) p.seek(i % 2)
    const storm = p.qualityReport()
    await p.output.useManaged()
    const switched = p.qualityReport()
    await p.shutdown()
    const closed = p.qualityReport()
    return { played, sought, failed, initial, storm, switched, closed }
  }, url)
  assert.doesNotMatch(JSON.stringify(sample), /private|movie|missing|token|blob:|http|127\.0\.0\.1/)
  const { played, sought, failed, initial, storm, switched, closed } = sample
  for (const report of Object.values(sample)) {
    assert.ok(report.events.length <= 128)
    let last = 0
    for (const event of report.events) {
      assert.deepEqual(Object.keys(event).sort(), ['atMs', 'kind'])
      assert.ok(Number.isFinite(event.atMs) && event.atMs >= last)
      last = event.atMs
    }
  }
  const kinds = (report) => report.events.map((e) => e.kind)
  assert.deepEqual(kinds(played).slice(0, 4), ['open', 'ready', 'paused', 'play'])
  assert.ok(kinds(played).includes('playing'))
  assert.equal(kinds(played).at(-1), 'paused')
  assert.equal(played.seeks, 0)
  assert.ok(played.startupMs >= 0 && played.readyMs > 0)
  assert.ok(played.playedMs > 0 && played.droppedFrames >= 0)
  assert.equal(played.bandwidth, undefined)
  assert.equal(sought.playedMs, played.playedMs)
  assert.equal(sought.seeks, 1)
  assert.equal(kinds(sought).at(-1), 'seek')
  assert.deepEqual(kinds(failed), ['open', 'error'])
  assert.equal(failed.readyMs, undefined)
  assert.equal(initial.seeks, 0)
  assert.equal(storm.seeks, 150)
  assert.equal(storm.stalls, 0)
  assert.equal(storm.events.length, 128)
  assert.equal(storm.discardedEvents, 150 + initial.events.length - 128)
  assert.ok(kinds(storm).every((kind) => kind === 'seek'))
  assert.ok(kinds(switched).includes('switch'))
  assert.equal(switched.readyMs, initial.readyMs)
  assert.equal(kinds(closed).at(-1), 'closed')
  assert.equal(closed.seeks, 150)
  console.log('Passed frozen quality reports, source replacement, trace bounds and redaction')
}
