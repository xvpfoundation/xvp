import assert from 'node:assert/strict'

/** Properties, events, errors and options that applications build upon. */
export async function checkInterface(page, media, playlist) {
  const missing = ['/gone.mp4', '/gone.m3u8', '/gone.mpd']
  for (const path of missing) media.routes.set(path, (_, res) => res.writeHead(404).end())
  const seen = await page.evaluate(
    async ({ origin, stream: address, absent }) => {
      const p = window.player
      const events = []
      const stop = new AbortController()
      const { signal } = stop
      let times = 0
      p.on('statechange', ({ state, previous }) => events.push(previous + '>' + state), { signal })
      p.on('timeupdate', () => times++, { signal })
      p.on('volumechange', ({ volume, muted }) => events.push(volume + ' ' + muted), { signal })
      p.on('ratechange', ({ playbackRate }) => events.push('×' + playbackRate), { signal })
      p.on('error', ({ code, status }) => events.push(code + ' ' + status), { signal })
      let rare = 0
      p.subscribe(() => rare++, { interval: 400, signal })
      if (rare !== 1) throw Error('A subscriber needs the current state')

      await p.open(origin + '/movie.mp4', { startTime: 2, protocol: 'file' })
      const file = p.currentTime
      p.volume = 0.5
      p.muted = true
      p.muted = true
      p.playbackRate = 1.25
      const silent = [p.volume, p.muted, p.playbackRate, p.duration === p.playback.duration]
      times = rare = 0
      p.play()
      await new Promise((resolve) => setTimeout(resolve, 1200))
      p.pause()
      const counts = [times, rare]
      p.currentTime = 1
      const sought = p.currentTime
      const invalid = [
        () => (p.volume = 2),
        () => (p.playbackRate = 9),
        () => (p.currentTime = NaN),
        () => p.on('ended'),
      ].map((run) => {
        try {
          run()
        } catch (error) {
          return error.name
        }
      })

      await p.open(address, { startTime: 4 })
      const stream = p.currentTime

      const failures = []
      for (const path of absent)
        await p.open(origin + path).catch(({ name, code, status }) => {
          failures.push([name, code, status].join(' '))
        })
      failures.push(p.playback.error?.code)
      const cancel = new AbortController()
      const opening = p.open(origin + '/hang', { protocol: 'hls', signal: cancel.signal })
      setTimeout(() => cancel.abort())
      failures.push(await opening.catch((error) => error.name + ' ' + p.state))
      failures.push(await p.open(origin, { signal: cancel.signal }).catch((error) => error.name))
      stop.abort()
      const before = events.length
      p.muted = false
      p.volume = 1
      if (events.length !== before) throw Error('A listener outlived its signal')
      return { file, silent, counts, sought, invalid, stream, failures, events }
    },
    { origin: media.url, stream: playlist, absent: missing },
  )
  assert.ok(Math.abs(seen.file - 2) < 0.1 && Math.abs(seen.stream - 4) < 0.1, JSON.stringify(seen))
  assert.deepEqual(seen.silent, [0.5, true, 1.25, true])
  assert.ok(seen.counts[0] >= 3 && seen.counts[0] <= 7, 'time updates ' + seen.counts)
  assert.ok(seen.counts[1] >= 2 && seen.counts[1] <= 6, 'spaced snapshots ' + seen.counts)
  assert.ok(Math.abs(seen.sought - 1) < 0.1)
  assert.deepEqual(seen.invalid, ['RangeError', 'RangeError', 'RangeError', 'TypeError'])
  assert.deepEqual(seen.failures, [
    'XvpError http 404',
    'XvpError http 404',
    'XvpError http 404',
    'http',
    'AbortError idle',
    'AbortError',
  ])
  const { events } = seen
  for (const event of ['idle>loading', 'loading>paused', '0.5 false', '0.5 true', '×1.25'])
    assert.ok(events.includes(event), event + ' of ' + events)
  assert.equal(events.filter((event) => event === '0.5 true').length, 1)
  assert.equal(events.filter((event) => event === 'http 404').length, 3)
  console.log('Passed properties, events, error codes, start time and cancellation')
}
