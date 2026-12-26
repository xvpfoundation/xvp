// Independent blank-page control for unexplained browser exits. Each process
// uses a fresh temporary profile. Keep the parent process alive for the full
// trial without loading the SDK, a media element or the lab server.
import { chromium } from 'playwright'
import { mkdirSync, writeFileSync } from 'node:fs'
import { execFileSync } from 'node:child_process'
import { pathToFileURL } from 'node:url'
import { setTimeout as delay } from 'node:timers/promises'
import assert from 'node:assert/strict'

export function watchLifetime(browser, record) {
  const started = performance.now()
  let closing = false
  record.lifecycle = []
  const event = (name) => {
    record.lifecycle.push({
      name,
      elapsedMs: Math.round(performance.now() - started),
      wallMs: Date.now(),
      closing,
    })
  }
  event('connected')
  browser.once('disconnected', () => event('disconnected'))
  return {
    page(page) {
      page.once('close', () => event('page-close'))
      page.once('crash', () => event('page-crash'))
    },
    close() {
      closing = true
      event('harness-close')
    },
  }
}

async function blank(channel, args, seconds, file) {
  const record = { channel, args, seconds, started: new Date().toISOString(), errors: [] }
  let browser, watch
  try {
    browser = await chromium.launch({ channel: channel === 'chrome' ? channel : undefined, args })
    record.version = browser.version()
    watch = watchLifetime(browser, record)
    const page = await browser.newPage()
    watch.page(page)
    const session = await browser.newBrowserCDPSession()
    const { processInfo } = await session.send('SystemInfo.getProcessInfo')
    record.pid = processInfo.find((p) => p.type === 'browser')?.id
    assert.equal(page.url(), 'about:blank')
    const start = performance.now()
    const timer = new AbortController()
    try {
      await Promise.race([
        delay(seconds * 1000, undefined, { signal: timer.signal }),
        new Promise((_, reject) => {
          browser.once('disconnected', () => reject(Error('Browser disconnected')))
          page.once('close', () => reject(Error('Blank page closed')))
          page.once('crash', () => reject(Error('Blank page crashed')))
        }),
      ])
    } finally {
      timer.abort()
      record.elapsedMs = Math.round(performance.now() - start)
    }
    assert.equal(await page.evaluate(() => location.href), 'about:blank')
    assert.ok(record.elapsedMs >= seconds * 1000 - 1)
  } catch (e) {
    record.errors.push(e.message.split('\n')[0].slice(0, 200))
  } finally {
    watch?.close()
    await browser?.close().catch(() => record.errors.push('Browser cleanup failed'))
    record.finished = new Date().toISOString()
    writeFileSync(file, JSON.stringify(record, null, 2))
    console.log(channel, args, record.version, record.elapsedMs, record.errors)
    if (record.errors.length) process.exitCode = 1
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [label, duration = '150', ...extra] = process.argv.slice(2)
  assert.match(label ?? '', /^[a-z0-9-]{1,60}$/)
  assert.deepEqual(extra, [])
  const seconds = Number(duration)
  assert.ok(Number.isInteger(seconds) && seconds >= 45 && seconds <= 600)
  const root = '.lab/lifetime-' + label
  mkdirSync(root)
  writeFileSync(root + '/revision.txt', execFileSync('git', ['rev-parse', 'HEAD']))
  const trials = [
    ['chrome', ['--mute-audio']],
    ['chromium', ['--mute-audio']],
    ['chromium', ['--enable-gpu', '--mute-audio']],
    ['chrome', ['--enable-gpu', '--mute-audio']],
  ]
  for (const [i, [channel, args]] of trials.entries())
    await blank(channel, args, seconds, root + '/' + i + '-' + channel + '.json')
}
