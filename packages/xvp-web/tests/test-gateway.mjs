import assert from 'node:assert/strict'

export async function checkGateway(page, base) {
  const checks = await page.evaluate(async (origin) => {
    const p = window.player
    p.volume = 0
    const feed = { id: 'studio-1', transport: 'srt' }
    const route = { url: origin + '/low.m3u8', protocol: 'hls' }
    const rejection = (pending) =>
      pending.then(
        () => 'unexpected success',
        (error) => {
          if (error.message.includes('PRIVATE')) throw Error('Gateway disclosed a secret')
          return error.name === 'XvpError' ? error.code : error.name
        },
      )
    const results = []
    let calls = 0
    const invalid = () => {
      calls++
      return route
    }
    for (const id of ['', 'rtsp://PRIVATE', 'a'.repeat(129)]) {
      results.push(await rejection(p.open({ feed: { ...feed, id }, gateway: invalid })))
    }
    results.push(
      await rejection(p.open({ feed: { ...feed, transport: 'file' }, gateway: invalid })),
    )
    results.push(await rejection(p.open({ feed: feed, gateway: invalid, timeoutMs: 60001 })))
    if (calls) throw Error('Invalid inputs reached the gateway')
    let released = 0
    const watch = (signal) => signal.addEventListener('abort', () => released++, { once: true })
    for (const bad of [
      () => {
        throw Error('PRIVATE')
      },
      () => Promise.reject(Error('PRIVATE')),
      () => ({ ...route, url: 'https://PRIVATE@localhost/example.m3u8' }),
      () => ({ ...route, url: 'http://example.invalid/PRIVATE' }),
      () => ({ ...route, protocol: 'file' }),
    ]) {
      results.push(
        await rejection(
          p.open({
            feed: feed,
            gateway: (_, signal) => {
              watch(signal)
              return bad()
            },
          }),
        ),
      )
    }
    results.push(
      await rejection(
        p.open({
          feed: feed,
          gateway: (_, signal) => {
            watch(signal)
            return new Promise(() => {})
          },
          timeoutMs: 20,
        }),
      ),
    )
    let resume
    const pending = rejection(
      p.open({
        feed: feed,
        gateway: (_, signal) => {
          watch(signal)
          return new Promise((resolve) => (resume = resolve))
        },
      }),
    )
    await p.open({
      feed: feed,
      gateway: (received, signal) => {
        if (received.id !== feed.id || received.transport !== feed.transport) throw Error()
        watch(signal)
        return route
      },
    })
    results.push(await pending)
    resume({ ...route, url: 'https://example.invalid/PRIVATE' })
    if (released !== 7 || p.playback.state !== 'paused') throw Error('Unexpected lease state')
    window.releases = () => released
    p.play()
    return results
  }, base)
  assert.deepEqual(checks, [
    'TypeError',
    'TypeError',
    'TypeError',
    'TypeError',
    'RangeError',
    'network',
    'network',
    'network',
    'network',
    'network',
    'timeout',
    'AbortError',
  ])
  await page.waitForFunction(() => window.player.playback.currentTime > 0.3, null, {
    timeout: 5000,
  })
  assert.equal(
    await page.evaluate(async (origin) => {
      const p = window.player
      if (window.releases() !== 7) throw Error('Released an active feed')
      await p.open(origin + '/movie.mp4')
      return window.releases()
    }, base),
    8,
  )
  console.log(
    'Passed gateway validation, redaction, timeout, late resolution, HLS playback and replacement',
  )
}
