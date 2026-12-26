import assert from 'node:assert/strict'
import { EPOCH, faultOrigin, noise, SECONDS } from './fault-origin.mjs'

const steer = (order, clones) => ({
  VERSION: 1,
  TTL: 1,
  'PATHWAY-PRIORITY': order,
  ...(clones && { 'PATHWAY-CLONES': clones }),
})

// Thumbnails show the moment they were asked for and leave playback alone.
async function compare(t, stills, path) {
  await t.open(path)
  const { currentTime: before } = await t.read()
  // One row per thumbnail: its difference from the picture at each time.
  const rows = await t.page.evaluate(async (expected) => {
    const small = async (source) => {
      const context = new OffscreenCanvas(16, 9).getContext('2d')
      context.drawImage(await createImageBitmap(source), 0, 0, 16, 9)
      return [...context.getImageData(0, 0, 16, 9).data]
    }
    const pictures = await Promise.all(
      expected.map(async ([, png]) => small(await (await fetch(png)).blob())),
    )
    const found = []
    for (const [seconds] of expected) {
      const thumbnail = await small(await window.player.thumbnail(seconds, 160))
      found.push(
        pictures.map(
          (picture) =>
            thumbnail.reduce((sum, v, i) => sum + Math.abs(v - picture[i]), 0) / picture.length,
        ),
      )
    }
    return found
  }, stills)
  rows.forEach((row, i) => {
    assert.ok(row[i] < 15, 'A thumbnail differs by ' + row[i])
    assert.ok(
      row.every((other, k) => k === i || other > 1.5 * row[i]),
      'Wrong time: ' + row,
    )
  })
  const { currentTime } = await t.read()
  assert.ok(Math.abs(currentTime - before) < 0.001, `Moved from ${before} to ${currentTime}`)
}

async function breakOff(t, damage) {
  let tries = 0
  t.space.weather = (_, file) => {
    if (!/^s_[012]_000\.m4s$/.test(file)) return { rate: 400_000 }
    return tries++ ? { wait: 700, damage } : { rate: 60_000, cut: 0.6 }
  }
  await t.open('ok/master.m3u8')
  await t.page.evaluate(() => {
    const video = document.querySelector('#stage video')
    window.shownAt = []
    const next = (_, { mediaTime }) => {
      window.shownAt.push(mediaTime)
      video.requestVideoFrameCallback(next)
    }
    video.requestVideoFrameCallback(next)
  })
  await t.play()
  await t.until(() => window.player.playback.currentTime > 3, 15000)
  // Firefox can name a later time for a picture and then step back to the right one.
  const shown = await t.page.evaluate(() => window.shownAt.sort((a, b) => a - b))
  const steps = shown.slice(1).map((time, i) => time - shown[i])
  assert.ok(tries > 1, 'It was not asked for again')
  assert.ok(Math.max(...steps) < 0.3, `Left out ${Math.max(...steps)} s: ${shown}`)
}

// Each case gets a page and a server space of its own.
const cases = {
  // Six seconds in, every quality has a segment that no decoder accepts. The
  // film goes on behind it.
  async 'broken segment'(t) {
    t.space.weather = (_, file) => (/^s_[012]_003\.m4s$/.test(file) ? { damage: noise } : undefined)
    await t.open('ok/master.m3u8')
    await t.play()
    await t.page.evaluate(() => window.player.seek(5))
    await t.until(() => {
      const { currentTime, state } = window.player.playback
      return state === 'playing' && currentTime > 9
    }, 20000)
  },
  // Nothing at the beginning can be decoded, in any quality and in the sound.
  async 'broken beginning'(t) {
    t.space.weather = (_, file) => (/^s_\d_000\.m4s$/.test(file) ? { damage: noise } : undefined)
    await t.open('ok/master.m3u8')
    await t.play()
    await t.until(() => {
      const { currentTime, state } = window.player.playback
      return state === 'playing' && currentTime > 3
    }, 30000)
  },
  // The server goes away. What the viewer chose before and meanwhile still counts
  // when it is back, although its list has another order then.
  async 'choices after a reconnect'(t) {
    await t.open('ok/spoken.m3u8')
    await t.play()
    const choose = (kind, name) =>
      t.page.evaluate(
        ([of, called]) => {
          const { player } = window
          const track = player.tracks.list.find((one) => one.kind === of && one.label === called)
          return player.tracks.select(of, track.index)
        },
        [kind, name],
      )
    await t.until(() => window.player.playback.currentTime > 1)
    await choose('audio', 'de')
    t.space.fail.add('ok')
    await t.page.evaluate(() => window.player.seek(33))
    await t.until(() => window.player.playback.state === 'reconnecting', 20000)
    await choose('video', '854x480')
    t.space.fail.clear()
    await t.until(() => window.player.playback.currentTime > 33.5, 20000)
    const chosen = await t.page.evaluate(() =>
      window.player.tracks.list
        .filter((track) => track.pinned && track.selected)
        .map((x) => x.label),
    )
    assert.deepEqual(chosen.sort(), ['854x480', 'de'])
  },
  // The server goes away while the viewer has paused. Once it is back, the next seek shows
  // the picture there, and nothing plays.
  async 'a paused seek after a lost connection'(t) {
    await t.open('ok/master.m3u8')
    await t.play()
    await t.until(() => window.player.playback.currentTime > 1)
    await t.page.evaluate(() => window.player.pause())
    t.space.fail.add('ok')
    await t.page.evaluate(() => window.player.seek(33))
    // The element goes away with the connection.
    await t.until(() => !window.player.buffered.length, 30000)
    t.space.fail.clear()
    await t.page.evaluate(() => window.player.seek(25))
    await t.until(() => window.player.buffered.length > 0, 20000)
    await t.until(() => window.player.playback.state === 'paused', 20000)
    const { currentTime } = await t.page.evaluate(() => window.player.playback)
    assert.ok(Math.abs(currentTime - 25) < 0.2, `It is at ${currentTime}`)
  },
  // The same for a transport stream, which is repackaged first.
  async 'broken transport beginning'(t) {
    t.space.weather = (_, file) => (/^t_\d_000\.ts$/.test(file) ? { damage: noise } : undefined)
    await t.open('ok/long.m3u8')
    await t.play()
    await t.until(() => {
      const { currentTime, state } = window.player.playback
      return state === 'playing' && currentTime > 7
    }, 30000)
  },
  // It was only one download. The next one is whole, and nothing is left out.
  async 'broken download'(t) {
    let broken = 0
    t.space.weather = (_, file) =>
      /^s_[012]_003\.m4s$/.test(file) && !broken++ ? { damage: noise } : undefined
    await t.open('ok/master.m3u8')
    await t.play()
    await t.page.evaluate(() => window.player.seek(5))
    await t.until(() => Math.abs(window.player.playback.currentTime - 6.5) < 0.4, 15000)
    await t.until(() => window.player.playback.currentTime > 9, 10000)
    assert.ok(broken > 1, 'It was not asked for again')
  },
  // Half of the first segment is on the screen when its download breaks off. Every
  // picture of the rest still comes, and not only those from the next segment on.
  'broken off beginning': (t) => breakOff(t),
  // The next answer comes from a server that packs the same pictures in another way.
  'broken off beginning and another copy': (t) =>
    breakOff(t, (body) => Buffer.concat([Buffer.from('\0\0\0\x08free'), body])),
  // The first server fails during playback. Its copy takes over without a
  // pause, a reconnect or a second set of qualities.
  async 'HLS backup'(t) {
    await t.open('a/mirrored.m3u8')
    await t.play()
    await t.until(() => window.player.playback.currentTime > 1)
    const { qualities } = await t.read()
    t.space.fail.add('a')
    await t.stay(9, 150)
    const { retries } = await t.read()
    assert.equal(qualities, 3)
    assert.equal(retries, 0)
    assert.ok(t.space.log.some(({ server, file }) => server === 'b' && file.endsWith('.m4s')))
  },
  async 'DASH backup'(t) {
    await t.open('ok/mirrored.mpd')
    await t.play()
    await t.until(() => window.player.playback.currentTime > 1)
    t.space.fail.add('a')
    await t.stay(9, 150)
    assert.equal((await t.read()).retries, 0)
    assert.ok(t.space.log.some(({ server, file }) => server === 'b' && file.endsWith('.m4s')))
  },
  // The first server accepts every connection and never answers.
  async 'silent server'(t) {
    t.space.silent.add('a')
    await t.open('ok/mirrored.m3u8')
    await t.play()
    await t.until(() => window.player.playback.currentTime > 0.2, 11000)
  },
  // The steering server moves playback to B and then to a copy of B.
  async steering(t) {
    await t.open('ok/steered.m3u8')
    await t.play()
    await t.until(() => window.player.playback.currentTime > 1)
    t.space.steer = steer(['B', 'A'])
    await t.logged(({ server }) => server === 'b')
    const HOST = 'localhost:' + new URL(t.space.url).port
    const replacement = { HOST, PARAMS: { copy: '1' } }
    t.space.steer = steer(['C'], [{ 'BASE-ID': 'B', ID: 'C', 'URI-REPLACEMENT': replacement }])
    await t.logged(({ query, host }) => host === 'localhost' && query.includes('copy=1'))
    assert.equal((await t.read()).retries, 0)
    const [first] = t.space.log.filter(({ server }) => server === 'steer')
    assert.match(first.query, /_HLS_pathway=/)
  },
  // The network gets far too slow in the middle of a large segment.
  async collapse(t) {
    t.space.bytesPerSecond = 900_000
    await t.open('ok/master.m3u8')
    await t.play()
    await t.until(() => window.quality() === '1280x720' && window.player.playback.currentTime > 5)
    t.space.bytesPerSecond = 60_000
    await t.stay(14, 300)
    assert.ok(t.space.log.some(({ file }) => /^s_0_\d+\.m4s$/.test(file)))
  },
  // The link carries the picture, yet not as fast as an empty buffer would
  // like. The segment must arrive in the end instead of starting over.
  async 'seek on a middling link'(t) {
    t.space.bytesPerSecond = 3_000_000
    await t.open('ok/long.m3u8')
    await t.play()
    await t.until(() => window.quality() === '1280x720' && window.player.playback.currentTime > 3)
    t.space.bytesPerSecond = 500_000
    await t.page.evaluate(() => window.player.seek(33))
    await t.until(() => window.player.playback.currentTime > 33.5, 15000)
    const tries = t.space.log.filter(({ file }) => /^t_\d_005\.ts$/.test(file)).length
    assert.ok(tries <= 3, `Loaded one segment ${tries} times`)
  },
  // The playlist of the sound rounds every length down. After a seek the
  // sound must not take its place from there.
  async 'rounded playlist'(t) {
    await t.page.evaluate(() => {
      window.buffers = new Set()
      const { appendBuffer } = SourceBuffer.prototype
      SourceBuffer.prototype.appendBuffer = function (bytes) {
        window.buffers.add(this)
        return appendBuffer.call(this, bytes)
      }
    })
    await t.open('ok/rounded.m3u8')
    for (const seconds of [35, 9]) {
      await t.page.evaluate((time) => window.player.seek(time), seconds)
      const offsets = await t.page.evaluate(() => [...window.buffers].map((b) => b.timestampOffset))
      assert.equal(offsets.length, 2)
      assert.ok(Math.abs(offsets[0] - offsets[1]) < 0.03, 'Sound is off: ' + offsets)
    }
  },
  // Two seconds are missing from the recording. Play on behind them, and seek
  // into them.
  async 'gap in a recording'(t) {
    await t.open('ok/gap.m3u8')
    await t.page.evaluate(() => window.player.seek(11))
    await t.play()
    await t.until(() => window.player.playback.currentTime > 14.5)
    await t.page.evaluate(() => void window.player.seek(12.7))
    await t.until(() => {
      const { currentTime, state } = window.player.playback
      return state === 'playing' && currentTime > 14.2 && currentTime < 17
    })
    assert.equal((await t.read()).retries, 0)
  },
  // A viewer returns to a scene that is still loaded, and goes on from there
  // through a part that is not.
  async 'seek back into loaded media'(t) {
    await t.open('ok/v_0.m3u8')
    const loaded = (from, to) =>
      t.until(
        ([start, end]) => {
          const { buffered } = document.querySelector('#stage video')
          for (let i = 0; i < buffered.length; i++)
            if (buffered.start(i) <= start && buffered.end(i) >= end) return true
        },
        12000,
        [from, to],
      )
    await loaded(0.2, 16)
    await t.page.evaluate(() => window.player.seek(30))
    await loaded(30.2, 39.5)
    const before = new Set(t.space.log.map(({ file }) => file))
    t.space.log.length = 0
    await t.page.evaluate(() => window.player.seek(13))
    await t.play()
    await t.stay(8, 150)
    const files = t.space.log.map(({ file }) => file).filter((file) => file.startsWith('s_'))
    // Not one segment of the two parts loads again. In WebKit the player has a queue
    // of its own for the sound, which holds a single part.
    const again = files.filter((file) => before.has(file))
    if (t.page.context().browser().browserType().name() !== 'webkit') assert.deepEqual(again, [])
  },
  // One quality lacks the rest of the film. The others go on.
  async 'quality with missing segments'(t) {
    await t.open('ok/master.m3u8')
    await t.play()
    await t.until(() => window.quality() === '1280x720' && window.player.playback.currentTime > 1)
    t.space.gone = (file) => file.startsWith('s_2_')
    await t.page.evaluate(() => window.player.seek(30))
    await t.stay(4, 150)
    assert.equal((await t.read()).retries, 0)
  },
  // A live server lists each segment before every machine has it.
  async 'late live segments'(t) {
    const seen = new Set()
    t.space.gone = (file) => file.endsWith('.m4s') && !seen.has(file) && Boolean(seen.add(file))
    await t.open('live/master.m3u8')
    await t.play()
    await t.until(() => window.player.playback.state === 'playing')
    await t.stay(6, 400)
    assert.equal((await t.read()).retries, 0)
  },
  // The key applies to the header of the file too.
  async 'encrypted header'(t) {
    await t.open('ok/secret.m3u8')
    await t.play()
    await t.until(() => window.player.playback.currentTime > 1)
    assert.equal(t.space.log.filter(({ file }) => file === 'key').length, 1)
  },
  // A segment takes longer than the timeout, but the server keeps sending.
  async 'slow and steady server'(t) {
    t.space.bytesPerSecond = 50_000
    await t.open('ok/v_0.m3u8', { requests: { timeoutMs: 700 } })
    await t.play()
    await t.until(() => window.player.playback.currentTime > 4, 20000)
    assert.equal((await t.read()).retries, 0)
    const { bandwidth, playedMs } = await t.page.evaluate(() => window.player.qualityReport())
    assert.ok(bandwidth > 200_000 && bandwidth < 600_000, `Measured ${bandwidth} bit/s`)
    assert.ok(playedMs > 3500 && playedMs < 10000, `Played ${playedMs} ms`)
  },
  // Old media leaves the buffer after the last segment arrived.
  async 'end of a dated recording'(t) {
    await t.open('ok/dated.m3u8')
    await t.page.evaluate(() => (window.player.playbackRate = 2))
    await t.play()
    await t.until(() => window.player.playback.state === 'ended', 30000)
  },
  // Variables, a start offset, program dates and date ranges.
  async directives(t) {
    await t.open('ok/directives.m3u8?copy=ok')
    await t.play()
    await t.until(() => window.player.playback.currentTime > 20.1)
    const { at, date, ranges } = await t.page.evaluate(() => {
      const { playback, metadataBetween } = window.player
      const events = metadataBetween.call(window.player, 0, 60)
      return {
        at: playback.currentTime,
        date: playback.programTime,
        ranges: events
          .filter((e) => e.scheme === 'EXT-X-DATERANGE')
          .map(({ start, duration }) => [start, duration]),
      }
    })
    assert.ok(at < 22, 'Started at ' + at)
    assert.ok(Math.abs(date - (EPOCH + at * 1000)) < 300, 'Program time is off')
    assert.deepEqual(
      ranges.map(([start, duration]) => [Math.round(start), duration]),
      [
        [24, 6],
        [30, 2],
      ],
    )
  },
  async analytics(t) {
    const analytics = { contentId: 'film "1"', sessionId: 's-1' }
    await t.open('ok/master.m3u8', { adaptive: { analytics } })
    await t.logged(({ file }) => file.endsWith('.m4s'))
    const sent = t.space.log.map(({ query }) => new URLSearchParams(query).get('CMCD') ?? '')
    assert.ok(sent.every((data) => data.includes('sid="s-1"')))
    assert.ok(sent.some((data) => /br=\d+,/.test(data) && data.includes('ot=v')))
    for (const data of sent) {
      const names = data.split(',').map((pair) => pair.split('=')[0])
      assert.deepEqual(names, names.toSorted())
    }
    // Neither a header nor the format can carry other alphabets.
    const foreign = { adaptive: { analytics: { headers: true, contentId: 'حلقة' } } }
    await assert.rejects(t.open('ok/master.m3u8', foreign), /ASCII/)
    await t.open('two/master.m3u8', { adaptive: { analytics: { headers: true } } })
    await t.logged(
      ({ server, file, headers }) =>
        server === 'two' && file.endsWith('.m4s') && headers['cmcd-object']?.includes('ot='),
    )
  },
  // A reloaded playlist starts from the address the server saw last.
  async 'analytics on a live stream'(t) {
    const analytics = { contentId: 'channel', sessionId: 's-1' }
    for (const path of ['plain/master.m3u8', 'ok/live.mpd']) {
      t.space.log.length = 0
      await t.open(path, { adaptive: { analytics } })
      await t.play()
      await t.until(() => window.player.playback.state === 'playing')
      await t.stay(7, 200)
      const sent = t.space.log.map(({ query }) => new URLSearchParams(query).getAll('CMCD').length)
      assert.ok(sent.length > 8, path + ' made few requests')
      assert.equal(Math.max(...sent), 1, path)
      // A new address must not look like another stream either.
      const starts = t.space.log.filter(({ file }) => /init/.test(file)).length
      assert.ok(starts <= 6, `${path} loaded ${starts} headers`)
    }
  },
  // Playback stays on a copy the steering server defined when the manifest
  // of a live stream is loaded again.
  async 'steering a live DASH stream'(t) {
    t.space.routes = true
    const HOST = 'localhost:' + new URL(t.space.url).port
    t.space.steer = steer(['c'], [{ 'BASE-ID': 'b', ID: 'c', 'URI-REPLACEMENT': { HOST } }])
    await t.open('ok/live.mpd')
    await t.play()
    await t.logged(({ host, file }) => host === 'localhost' && file.endsWith('.m4s'))
    await t.stay(7, 200)
    const recent = t.space.log.filter(({ file }) => /chunk/.test(file)).slice(-4)
    assert.deepEqual([...new Set(recent.map(({ host }) => host))], ['localhost'])
    // A thumbnail in flight outlives the index it came from.
    const failed = await t.page.evaluate(async () => {
      const errors = []
      for (let i = 0; i < 40; i++) {
        const { start, end } = window.player.playback.liveWindow
        await window.player
          .thumbnail(start + ((end - start) * ((i * 7) % 40)) / 42, 160)
          .catch((error) => errors.push(error.message))
        await new Promise((resolve) => setTimeout(resolve, 100))
      }
      return errors
    })
    assert.deepEqual(failed, [])
  },
  // The index itself has to come from a server that works.
  async 'DASH index backup'(t) {
    t.space.fail.add('a')
    await t.open('ok/whole.mpd')
    await t.play()
    await t.until(() => window.player.playback.currentTime > 1)
    assert.equal((await t.read()).retries, 0)
  },
  async 'size limit'(t) {
    await t.resize(320, 180)
    await t.open('ok/master.m3u8', { adaptive: { limitToPlayerSize: true } })
    await t.play()
    await t.until(() => window.player.playback.currentTime > 5)
    assert.equal(await t.page.evaluate(() => window.quality()), '426x240')
    await t.resize(1280, 720)
    await t.until(() => window.quality() === '1280x720', 14000)
  },
  // A sliding playlist whose server sends only what changed.
  async 'live updates'(t) {
    await t.open('live/master.m3u8')
    await t.play()
    await t.until(() => window.player.playback.state === 'playing')
    await t.stay(9, 150)
    const window = await t.page.evaluate(() => globalThis.player.playback.liveWindow)
    const partial = t.space.log.filter(({ query }) => query.includes('_HLS_skip=YES'))
    assert.ok(partial.length > 2, 'Only ' + partial.length + ' partial updates')
    assert.ok(window.end - window.start > 12)
    assert.equal((await t.read()).retries, 0)
  },
  // A break before the stream, one with two ads, one that fails, and one after.
  async 'ad breaks'(t) {
    await t.page.evaluate(() => {
      const p = window.player
      window.shown = []
      const controls = p.playInterstitials((current) => {
        const name = current ? current.id + current.index : 'stream'
        if (window.shown.at(-1) === name) return
        window.shown.push(name)
        if (current?.id === 'mid') window.skipped = controls.skip()
      })
    })
    await t.open('ok/breaks.m3u8')
    await t.play()
    const finished = () =>
      window.player.playback.state === 'ended' && window.shown.at(-2) === 'post0'
    await t.until(finished, 30000).catch(async (cause) => {
      const { state, currentTime } = await t.read()
      const shown = await t.page.evaluate(() => window.shown.join())
      throw new Error(`Stopped at ${state} ${currentTime} after ${shown}`, { cause })
    })
    assert.deepEqual(await t.page.evaluate(() => [window.shown.join(), window.skipped]), [
      'pre0,stream,mid0,mid1,stream,post0,stream',
      false,
    ])
  },
  // A viewer who goes on in the middle sees the first break, and then the middle.
  async 'ad break before the middle'(t) {
    await t.page.evaluate(() => {
      window.shown = []
      window.player.playInterstitials((current) => {
        const name = current ? current.id : 'stream'
        if (window.shown.at(-1) !== name) window.shown.push(name)
      })
    })
    await t.open('ok/breaks.m3u8')
    await t.page.evaluate(() => window.player.seek(9))
    await t.play()
    await t.until(() => window.shown.at(-1) === 'stream', 20000)
    await t.until(() => window.player.playback.state === 'playing')
    const { currentTime } = await t.read()
    assert.ok(currentTime > 8.7 && currentTime < 10.5, 'Went on at ' + currentTime)
    assert.deepEqual(await t.page.evaluate(() => window.shown), ['pre', 'stream'])
  },
  // WebKit can freeze if a stream starts in the moment it was paused.
  async 'pause and play at once'(t) {
    await t.open('ok/master.m3u8')
    await t.play()
    await t.until(() => window.player.playback.currentTime > 0.5)
    const gaps = await t.page.evaluate(async () => {
      const p = window.player
      const video = document.querySelector('video')
      const wait = (time) => new Promise((resolve) => setTimeout(resolve, time))
      const starts = []
      let paused = 0
      const { pause, play } = video
      video.pause = () => {
        paused = performance.now()
        pause.call(video)
      }
      video.play = () => {
        starts.push(performance.now() - paused)
        return play.call(video)
      }
      for (let i = 0; i < 6; i++) {
        p.pause()
        p.play()
        await wait(300)
        const before = p.playback.currentTime
        await wait(400)
        if (p.playback.currentTime === before) throw Error('Frozen at ' + before)
      }
      // The last press wins.
      p.pause()
      p.play()
      p.pause()
      await wait(200)
      if (p.playback.state !== 'paused' || !video.paused) throw Error('Did not stay paused')
      return starts
    })
    assert.equal(gaps.length, 6)
    assert.ok(Math.min(...gaps) > 15, 'Started after ' + gaps.join())
  },
  // The stream continues after what the break replaced.
  async 'ad break in a live stream'(t) {
    await t.page.evaluate(() => {
      const p = window.player
      p.playInterstitials((current) => {
        if (current) window.left ??= p.playback.currentTime
        else if (window.left !== undefined) window.returned = true
      })
    })
    await t.open('promoted/master.m3u8')
    await t.play()
    await t.until(() => window.returned && window.player.playback.state === 'playing', 20000)
    const [left, back] = await t.page.evaluate(() => [
      window.left,
      window.player.playback.currentTime,
    ])
    assert.ok(back - left > 1.7, `Left at ${left} and came back at ${back}`)
  },
  // A break after one title plays before the queue moves to the next.
  async 'ad break between titles'(t) {
    await t.page.evaluate((url) => {
      const p = window.player
      window.order = []
      const note = (name) => window.order.at(-1) !== name && window.order.push(name)
      p.playInterstitials((current) => current && note(current.id))
      p.subscribe(({ state }) => state === 'playing' && note('title ' + p.queue.index))
      return p.queue.replace(
        ['ok/last.m3u8', 'ok/master.m3u8'].map((path) => ({
          source: new URL(url + path),
          protocol: 'hls',
        })),
      )
    }, t.space.url)
    await t.page.evaluate(() => {
      window.player.seek(10)
      window.player.play()
    })
    await t.until(() => window.order.at(-1) === 'title 1', 20000)
    assert.deepEqual(await t.page.evaluate(() => window.order), ['title 0', 'post', 'title 1'])
  },
  // The controls act on a break after the stream, and a seek goes back to the stream.
  async 'ad break after the end'(t) {
    const begin = async () => {
      await t.page.evaluate(() => {
        window.current = null
        window.player.playInterstitials((current) => (window.current = current))
      })
      await t.open('ok/last.m3u8')
      await t.page.evaluate(() => {
        window.player.seek(10)
        window.player.play()
      })
      await t.until(() => window.current?.playing, 20000)
    }
    await begin()
    for (const playing of [false, true]) {
      await t.page.evaluate(() => window.player.play())
      await t.until((wanted) => window.current?.playing === wanted, 12000, playing)
      const { currentTime } = await t.read()
      assert.ok(currentTime > 11.5, 'The stream is at ' + currentTime)
    }
    await t.until(() => !window.current && window.player.playback.state === 'ended')
    await begin()
    await t.page.evaluate(() => window.player.seek(3))
    await t.until(() => !window.current && window.player.playback.state === 'playing')
    const { currentTime } = await t.read()
    assert.ok(currentTime > 2.5 && currentTime < 6, 'The stream is at ' + currentTime)
  },
  // A break ends with whatever it interrupted.
  async 'leaving an ad break'(t) {
    const layers = () =>
      [...document.querySelectorAll('div')].filter(
        // The next one gets ready out of sight.
        ({ style }) =>
          style.position === 'absolute' &&
          style.background === 'rgb(0, 0, 0)' &&
          style.visibility !== 'hidden',
      ).length
    const begin = async () => {
      await t.page.evaluate(() => {
        window.current = null
        window.controls = window.player.playInterstitials((current) => (window.current = current))
      })
      await t.open('ok/breaks.m3u8')
      await t.page.evaluate(() => window.player.play())
      await t.until(() => window.current?.playing)
      assert.equal(await t.page.evaluate(layers), 1)
    }
    await begin()
    await t.page.evaluate(() => window.controls.stop())
    assert.deepEqual([await t.page.evaluate(layers), (await t.read()).state], [0, 'paused'])
    // Another title replaces the break, and has a break of the same name.
    await begin()
    await t.open('two/breaks.m3u8')
    assert.equal(await t.page.evaluate(layers), 0)
    assert.equal(await t.page.evaluate(() => window.current), null)
    await t.page.evaluate(() => window.player.play())
    await t.until(() => window.current?.id === 'pre' && window.current.playing)
    await t.page.evaluate(() => window.player.destroy())
    assert.equal(await t.page.evaluate(layers), 0)
  },
  async thumbnails(t, stills) {
    for (const path of ['ok/master.m3u8', 'ok/clip.ism/Manifest']) await compare(t, stills, path)
  },
  async 'Smooth Streaming'(t) {
    await t.open('ok/clip.ism/Manifest')
    await t.play()
    await t.until(() => window.player.playback.currentTime > 1)
    const { duration, qualities } = await t.read()
    assert.ok(Math.abs(duration - SECONDS) < 0.5)
    assert.equal(qualities, 3)
    await t.page.evaluate(() => window.player.seek(25))
    await t.until(() => {
      const { currentTime, state } = window.player.playback
      return state === 'playing' && currentTime > 25.3 && currentTime < 30
    })
  },
}

// What runs in one browser. Short, because headless Chrome can close during a
// long one.
const groups = [
  'backup|silent|steering$|directives|analytics$|Smooth',
  'collapse|size|live updates|thumbnails',
  'link|dated|leaving|at once|paused',
  'a live|titles|breaks|the middle|the end',
  'rounded|gap|encrypted|broken',
  'missing|late|steady|into loaded|choices',
]

export async function resilienceSuite() {
  const origin = await faultOrigin()
  let runs = 0
  async function run(browser, address, name, test) {
    const page = await browser.newPage()
    const errors = []
    page.on('pageerror', (error) => errors.push(error.message))
    const space = origin.space('s' + ++runs)
    try {
      await page.goto(address)
      await page.waitForFunction(() => Boolean(window.player), null, { timeout: 10000 })
      await page.evaluate(() => {
        window.player.volume = 0.1
        const videos = () => window.player.tracks.list.filter((track) => track.kind === 'video')
        window.quality = () => videos().find((track) => track.selected)?.label
        window.qualities = () => videos().length
      })
      const until = (check, timeout = 12000, value = null) =>
        page.waitForFunction(check, value, { timeout })
      await test(
        {
          page,
          space,
          until,
          open: (path, options = {}) =>
            page.evaluate(
              ([url, settings]) => window.player.open(url, settings),
              [space.url + path, options],
            ),
          play: () => page.click('#play'),
          read: () =>
            page.evaluate(() => {
              const { currentTime, duration, retries, state } = window.player.playback
              return { currentTime, duration, retries, state, qualities: window.qualities() }
            }),
          resize: (width, height) =>
            page.evaluate(
              ([w, h]) => {
                const { style } = document.getElementById('stage')
                style.width = w + 'px'
                style.height = h + 'px'
              },
              [width, height],
            ),
          // Play on for some seconds and lose at most `most` milliseconds. The
          // sound device takes a moment to start, which is not a stall.
          async stay(seconds, most) {
            const started = (from) => window.player.playback.currentTime > from + 0.25
            await page.waitForFunction(started, (await this.read()).currentTime)
            const lost = await page.evaluate(async (length) => {
              const p = window.player
              const [start, from] = [performance.now(), p.playback.currentTime]
              await new Promise((resolve) => setTimeout(resolve, length * 1000))
              return performance.now() - start - (p.playback.currentTime - from) * 1000
            }, seconds)
            assert.ok(lost < most, 'Lost ' + Math.round(lost) + ' ms')
          },
          async logged(match) {
            const end = Date.now() + 12000
            while (!space.log.some(match)) {
              assert.ok(Date.now() < end, 'Missing request')
              await new Promise((resolve) => setTimeout(resolve, 50))
            }
          },
        },
        origin.stills,
      )
      assert.deepEqual(errors, [])
    } catch (error) {
      const { server, file } = space.log.at(-1) ?? {}
      throw new Error(`${name}: ${error.message.split('\n')[0]} (last request ${server}/${file})`, {
        cause: error,
      })
    } finally {
      await page.close()
    }
  }
  for (const name of Object.keys(cases)) {
    const count = groups.filter((group) => new RegExp(group).test(name)).length
    assert.equal(count, 1, `${count} groups run "${name}"`)
  }
  return {
    groups,
    close: () => origin.close(),
    async check(page, only = '') {
      const picked = new RegExp(process.env.XVP_TEST_CASE ?? '')
      const queue = Object.entries(cases).filter(
        ([name]) => new RegExp(only).test(name) && picked.test(name),
      )
      const names = queue.map(([name]) => name)
      const failures = []
      // A few at a time, so that no case competes for the processor.
      const worker = async () => {
        for (let next = queue.shift(); next; next = queue.shift())
          await run(page.context().browser(), page.url(), ...next).catch((error) =>
            failures.push(error),
          )
      }
      await Promise.all([worker(), worker(), worker()])
      if (failures.length) throw new AggregateError(failures, failures.map(String).join('\n'))
      console.log('Passed ' + names.join(', '))
    },
  }
}
