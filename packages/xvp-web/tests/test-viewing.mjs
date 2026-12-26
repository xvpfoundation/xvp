import assert from 'node:assert/strict'

export async function checkViewing(page, base) {
  const title = base + '/movie.mp4?token=SECRET'
  const open = () => page.evaluate((url) => window.player.open(url, { protocol: 'file' }), title)
  const settled = (time) =>
    page.waitForFunction(
      (t) => {
        const { state, currentTime } = window.player.playback
        return state === 'paused' && Math.abs(currentTime - t) < 0.02
      },
      time,
      { timeout: 5000 },
    )
  const picture = () => page.evaluate(() => document.querySelector('canvas').toDataURL())
  await open()
  await page.evaluate(async () => {
    const p = window.player,
      n = p.navigation
    const intro = { kind: 'intro', start: 0, end: 1.25 }
    const credits = { kind: 'credits', start: 3, end: 4 }
    n.setMarkers([intro, credits])
    intro.end = 9
    for (const invalid of [
      [intro, credits],
      [credits, credits],
      [{ ...intro, kind: 'ad' }],
      Array(33).fill(credits),
    ]) {
      try {
        n.setMarkers(invalid)
      } catch {
        continue
      }
      throw Error('Invalid marker accepted')
    }
    const blocked = await n.save('viewer', 'https://invalid/?token=SECRET').then(
      () => false,
      (e) => e.name === 'TypeError',
    )
    if (!blocked) throw Error('URL accepted as a storage key')
    if (p.playback.activeMarker?.kind !== 'intro' || !n.skipMarker()) throw Error('Missing intro')
  })
  await settled(1.25)
  const first = await picture()
  await page.evaluate(() => {
    const n = window.player.navigation
    if (n.skipMarker()) throw Error('Interval covered its end')
    n.bookmark('First')
    n.bookmark('第一')
    window.player.seek(3.25)
  })
  await settled(3.25)
  const second = await picture()
  assert.ok(first !== second)
  await page.evaluate(async () => {
    const p = window.player,
      n = p.navigation
    n.bookmark('Credits')
    await n.save('viewer', 'movie-v1')
    if (p.playback.activeMarker?.kind !== 'credits' || !n.skipMarker())
      throw Error('Missing credits')
  })
  await settled(4)
  await page.reload()
  await page.waitForFunction(() => Boolean(window.player), null, { timeout: 7000 })
  await open()
  await page.evaluate(async () => {
    const n = window.player.navigation
    if (n.bookmarks.length || (await n.restore('other', 'movie-v1')))
      throw Error('Cross-profile leak')
    if (!(await n.restore('viewer', 'movie-v1'))) throw Error('Missing progress')
  })
  await settled(3.25)
  assert.ok((await picture()) === second, 'Wrong restored frame')
  assert.deepEqual(await page.evaluate(() => window.player.navigation.bookmarks), [
    { position: 1.25, label: '第一' },
    { position: 3.25, label: 'Credits' },
  ])
  await page.evaluate(() => window.player.navigation.goToBookmark(0))
  await settled(1.25)
  assert.ok((await picture()) === first, 'Wrong bookmarked frame')
  const aborted = await page.evaluate(async () => {
    const p = window.player,
      n = p.navigation
    n.removeBookmark(0)
    const result = n.restore('viewer', 'movie-v1').then(
      () => false,
      (e) => e.name === 'AbortError',
    )
    p.seek(2)
    return (await result) && n.bookmarks.length === 1
  })
  assert.ok(aborted)
  await settled(2)
  const hold = Promise.withResolvers()
  await page.route('**/chunk-stream0-00003.m4s', async (route) => {
    await hold.promise
    await route.continue()
  })
  try {
    await page.evaluate(async (url) => {
      const p = window.player,
        n = p.navigation
      const result = n.restore('viewer', 'movie-v1').then(
        () => false,
        (e) => e.name === 'AbortError',
      )
      await p.open(url + '/vod.mpd', { protocol: 'dash' })
      if (!(await result) || n.bookmarks.length || p.playback.activeMarker)
        throw Error('Stale progress')
      if (await n.restore('viewer', 'movie-v1')) throw Error('Wrong edition')
      await n.save('other', 'movie-v1')
      console.log('during append', p.playback.duration)
    }, base)
  } finally {
    hold.resolve()
  }
  await page.waitForFunction(
    () =>
      document.querySelector('video').readyState >= 2 &&
      window.player.buffered.some((r) => r.end >= 5.95),
    null,
    { timeout: 5000 },
  )
  await page.evaluate(async (url) => {
    const p = window.player,
      n = p.navigation
    console.log('after append', p.playback.duration)
    if (!(await n.restore('other', 'movie-v1'))) throw Error('Padded media lost the resume point')
    await window.clearViewingHistory('viewer')
    await p.open(url + '/movie.mp4', { protocol: 'file' })
    if (await n.restore('viewer', 'movie-v1')) throw Error('Profile not deleted')
    await p.open(url + '/vod.mpd', { protocol: 'dash' })
    if (!(await n.restore('other', 'movie-v1'))) throw Error('Deleted another profile')
    await window.clearViewingHistory('other', 'movie-v1')
  }, base)
  await open()
  await page.evaluate(async () => {
    const p = window.player
    const n = p.navigation
    n.bookmark('Original')
    await n.save('one', 'title')
    const db = await new Promise((resolve, reject) => {
      const database = indexedDB.open('xvp-viewing-history')
      database.onsuccess = () => resolve(database.result)
      database.onerror = () => reject(database.error)
    })
    try {
      await new Promise((resolve, reject) => {
        const tx = db.transaction('positions', 'readwrite')
        const store = tx.objectStore('positions')
        const request = store.get(['one', 'title'])
        request.onsuccess = () => {
          const saved = request.result
          if (JSON.stringify(saved).includes('SECRET')) return reject(Error('Stored URL'))
          for (let i = 0; i < 254; i++) store.put(saved, ['bulk', String(i)])
          store.put(
            { ...saved, bookmarks: [...saved.bookmarks, { position: Infinity, label: 'invalid' }] },
            ['bulk', 'bad'],
          )
        }
        tx.oncomplete = resolve
        tx.onabort = () => reject(tx.error)
      })
    } finally {
      db.close()
    }
    const rejected = async (promise) =>
      promise.then(
        () => false,
        () => true,
      )
    if (!(await rejected(n.restore('bulk', 'bad'))) || n.bookmarks[0]?.label !== 'Original')
      throw Error('Invalid bookmark replaced state')
    if (!(await rejected(n.save('one', 'more')))) throw Error('Exceeded history limit')
    await n.save('one', 'title')
    await window.clearViewingHistory('bulk')
    await n.save('one', 'more')
    await window.clearViewingHistory('one')
    p.volume = 0
    n.setMarkers([{ kind: 'intro', start: 0, end: 3 }])
  })
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 0.15, null, {
    timeout: 4000,
  })
  assert.ok(await page.evaluate(() => window.player.navigation.skipMarker()))
  await page.waitForFunction(
    () => window.player.playback.currentTime > 3.25 && window.player.playback.state === 'playing',
    null,
    { timeout: 4000 },
  )
  await page.evaluate(() => window.player.pause())
  console.log(
    'Passed marker boundaries, bookmark pictures, reload, cancellation and profile isolation',
  )
}

export async function checkAutoSave(page, base) {
  const title = base + '/movie.mp4?token=SECRET'
  const open = async () => {
    await page.evaluate((url) => window.player.open(url, { protocol: 'file' }), title)
  }
  const paused = (position) =>
    page.waitForFunction(
      (at) => {
        const { state, currentTime } = window.player.playback
        return state === 'paused' && Math.abs(currentTime - at) < 0.001
      },
      position,
      { timeout: 5000 },
    )
  const playPause = async () => {
    await page.click('#play')
    await page.waitForFunction(() => window.player.playback.currentTime > 0.45, null, {
      timeout: 5000,
    })
    await page.evaluate(() => window.player.pause())
    await page.waitForFunction(() => window.player.playback.state === 'paused', null, {
      timeout: 5000,
    })
  }
  const stored = async (position) =>
    page.waitForFunction(
      async (at) => {
        const request = indexedDB.open('xvp-viewing-history', 1)
        return new Promise((resolve, reject) => {
          request.onerror = () => reject(request.error)
          request.onsuccess = () => {
            const db = request.result
            const read = db
              .transaction('positions')
              .objectStore('positions')
              .get(['autosave', 'edition'])
            read.onsuccess = () => resolve(read.result?.position === at)
            read.onerror = () => reject(read.error)
            db.close()
          }
        })
      },
      position,
      { timeout: 5000, polling: 50 },
    )
  await open()
  await page.evaluate(async () => {
    await window.clearViewingHistory('autosave')
    window.failures = []
    const n = window.player.navigation
    const onError = (e) => window.failures.push(e.name)
    const stop = n.autoSave('autosave', 'discard', onError)
    n.autoSave('autosave', 'edition', onError)
    stop()
    for (const args of [
      ['autosave', '?token=SECRET', onError],
      ['', 'edition', onError],
      ['autosave', 'edition', null],
    ]) {
      try {
        n.autoSave(...args)
      } catch (e) {
        if (e.name === 'TypeError') continue
        throw e
      }
      throw Error('Invalid automatic save accepted')
    }
    if (
      await n.restore('other', 'edition').then(
        () => true,
        () => false,
      )
    )
      throw Error('Profile changed during automatic saving')
    n.bookmark('Start')
  })
  await playPause()
  const at = await page.evaluate(() => window.player.playback.currentTime)
  await stored(at)
  await page.evaluate(() => window.player.seek(3.375))
  await paused(3.375)
  await stored(3.375)
  const picture = () => page.evaluate(() => document.querySelector('canvas').toDataURL())
  const expected = await picture()
  assert.deepEqual(await page.evaluate(() => window.failures), [])
  await page.reload()
  await page.waitForFunction(() => !!window.player, null, { timeout: 7000 })
  await open()
  await page.evaluate(async () => {
    const n = window.player.navigation
    if ((await n.restore('other', 'edition')) || (await n.restore('autosave', 'discard')))
      throw Error('Leaked progress')
    if (!(await n.restore('autosave', 'edition'))) throw Error('Missing checkpoint')
  })
  await paused(3.375)
  assert.ok(expected === (await picture()), 'Different restored frame')
  assert.deepEqual(await page.evaluate(() => window.player.navigation.bookmarks), [
    { position: 0, label: 'Start' },
  ])
  await page.evaluate(async () => {
    const n = window.player.navigation
    window.failures = []
    const onError = (e) => window.failures.push(e.name)
    const stop = n.autoSave('autosave', 'stopped', onError)
    stop()
    stop()
    window.player.seek(0)
  })
  await paused(0)
  await playPause()
  await page.evaluate(() => {
    const n = window.player.navigation
    n.autoSave('autosave', 'denied', (e) => window.failures.push(e.name))
    window.realOpen = IDBFactory.prototype.open
    IDBFactory.prototype.open = () => {
      throw new DOMException('Denied', 'SecurityError')
    }
    window.player.play()
  })
  await page.waitForFunction(() => window.player.playback.currentTime > 1, null, { timeout: 5000 })
  await page.evaluate(() => window.player.pause())
  await page.waitForFunction(() => !!window.failures.length, null, { timeout: 3000 })
  assert.deepEqual(
    await page.evaluate(() => {
      IDBFactory.prototype.open = window.realOpen
      return window.failures
    }),
    ['SecurityError'],
  )
  await open()
  await playPause()
  await page.evaluate(async () => {
    const n = window.player.navigation
    if ((await n.restore('autosave', 'denied')) || (await n.restore('autosave', 'stopped')))
      throw Error('Retired checkpoint wrote a record')
    await window.clearViewingHistory('autosave')
  })
  console.log(
    'Passed automatic progress, pause, restored frame, profile isolation, cancellation, denied storage and replacement',
  )
}
