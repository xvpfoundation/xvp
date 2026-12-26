// Runs the catalogue in a browser and writes a report. The options are in lab/README.md.
import { chromium, firefox, webkit } from './browsers.mjs'
import { parseArgs } from 'node:util'
import { renameSync, writeFileSync } from 'node:fs'
import { serve } from '../shared/server.mjs'
import { instrument, probe } from './probe.mjs'
import { strictSoak } from './soak.mjs'
import { selectMatrix } from '../shared/codec-matrix.mjs'

const { values: options } = parseArgs({
  options: {
    software: { type: 'boolean' },
    'codec-matrix': { type: 'boolean' },
    full: { type: 'boolean' },
    cadence: { type: 'boolean' },
    strict: { type: 'boolean' },
    case: { type: 'string', multiple: true },
    repeat: { type: 'string', default: '1' },
    soak: { type: 'string' },
    jobs: { type: 'string' },
    browser: { type: 'string', default: 'chrome' },
  },
})
selectMatrix(options)
if (options.cadence) {
  if (options.full || options.soak || (options.jobs && options.jobs !== '1'))
    throw Error('Run --cadence separately with one worker')
  options.case ??= ['1080p60']
}
const jobs = options.cadence ? 1 : Number(options.jobs ?? 2)
const repeat = Number(options.repeat)
const seconds = Number(options.soak ?? 0)
if (options.soak != null && (!Number.isInteger(seconds) || seconds < 5 || seconds > 86400))
  throw Error('Use 5–86400 seconds for a live soak')
if (
  !Number.isInteger(jobs) ||
  jobs < 1 ||
  jobs > 4 ||
  !Number.isInteger(repeat) ||
  repeat < 1 ||
  repeat > 100
)
  throw Error('Use 1–4 jobs and 1–100 repeats')
const engines = new Map([
  ['chrome', chromium],
  ['chromium', chromium],
  ['firefox', firefox],
  ['webkit', webkit],
])
const engine = engines.get(options.browser)
if (!engine) throw Error('Choose chrome, chromium, firefox or webkit')

function reportMode() {
  if (options.cadence) return 'cadence'
  if (seconds) return 'soak'
  if (options.case) return 'selection'
  return options.full ? 'full' : 'smoke'
}

async function measure(browser, base, item) {
  if (item.expect === 'manual') return { status: 'manual', reason: 'Player integration pending' }
  let page
  const errors = []
  const samples = []
  const transfers = []

  let phase = 'Browser startup'
  let timer
  try {
    page = await browser.newPage()
    page.on('pageerror', (e) => errors.push(e.message))
    const run = async () => {
      if (seconds) {
        // Local fixture requests only. Keep neither addresses nor response bodies.
        const record = (request, status) => {
          if (!request.url().startsWith(base + '/')) return
          transfers.push({ wallMs: Date.now(), type: request.resourceType(), status })
          if (transfers.length > 64) transfers.shift()
        }
        page.on('request', (request) => record(request, 'start'))
        page.on('requestfailed', (request) => record(request, 'failed'))
        page.on('response', (response) => record(response.request(), response.status()))
        const session = engine === chromium ? await page.context().newCDPSession(page) : undefined
        await page.exposeFunction('recordPlaybackSample', async (sample) => {
          sample.workers = page.workers().length
          if (session) {
            const { usedSize, backingStorageSize } = await session.send('Runtime.getHeapUsage')
            const { nodes, jsEventListeners } = await session.send('Memory.getDOMCounters')
            sample.heapKiB = Math.round(usedSize / 1024)
            sample.buffersKiB = Math.round(backingStorageSize / 1024)
            sample.nodes = nodes
            sample.listeners = jsEventListeners
          }
          samples.push(sample)
          console.log(item.id, JSON.stringify(sample))
        })
      }
      await page.addInitScript(instrument)
      phase = 'Player navigation'
      await page.goto(base + '/player')
      // The control is visible before the player finishes WASM startup.
      // Wait until it can actually open the panel used by the probe.
      phase = 'Sample startup'
      await page.waitForFunction(
        () => document.querySelector('#state').textContent === 'paused',
        null,
        { timeout: 8000 },
      )
      phase = 'Playback statistics'
      await page.locator('#stats').click()
      phase = 'Case playback'
      return page.evaluate(probe, {
        ...item,
        software: options.software,
        soakMs: seconds * 1000,
        cadence: options.cadence,
      })
    }
    let result = await Promise.race([
      run(),
      new Promise((_, reject) => {
        timer = setTimeout(
          () => reject(Error('Browser watchdog expired')),
          item.live ? 45000 + seconds * 1000 : 32000,
        )
      }),
    ])
    if (seconds) {
      result.samples = samples
      if (options.strict) result = strictSoak(result, seconds)
      if (result.status === 'fail') result.transfers = transfers
    }
    if (errors.length)
      return { ...result, status: 'fail', reason: errors.join(' • ').slice(0, 300) }
    return result
  } catch (error) {
    return {
      status: 'fail',
      reason: [phase + ': ' + error.message, ...errors].join(' • ').slice(0, 300),
      samples: seconds ? samples : undefined,
    }
  } finally {
    clearTimeout(timer)
    await page?.close().catch(() => {})
  }
}

const { base, server, cases, key, build, report } = await serve()
const launch = () =>
  engine.launch({
    channel: options.browser === 'chrome' ? 'chrome' : undefined,
    args: engine === chromium ? ['--mute-audio'] : [],
  })
try {
  const chosen = cases.filter((item) =>
    options.case
      ? options.case.includes(item.id)
      : options.full || !['probe', 'manual'].includes(item.expect),
  )
  if (!chosen.length || options.case?.some((id) => !chosen.some((item) => item.id === id)))
    throw Error('Unknown case ID')
  if (options.cadence && chosen.some((item) => !item.cadenceFps))
    throw Error('Cadence requires --case 1080p60 or --case uhd')
  if (seconds && (!options.case || chosen.some((item) => !item.live || item.expect !== 'play')))
    throw Error('Select uninterrupted live channels with --case for a soak')

  const results = []
  const mode = reportMode()
  const output = {
    key,
    build,
    mode,
    browser: options.browser,
    version: undefined,
    jobs,
    software: options.software,
    soakSeconds: seconds || undefined,
    repeat,
    started: new Date().toISOString(),
    total: chosen.length * repeat,
    results,
  }
  // Only a full Chrome run feeds the default dashboard. Preserve evidence
  // from the same build when comparing several browser engines.
  const selection = options['codec-matrix']
    ? '-matrix'
    : options.cadence && options.case.includes('uhd')
      ? '-' + chosen.map((item) => item.id).join('-')
      : ''
  const path =
    mode === 'full' && options.browser === 'chrome' && !options.software
      ? report
      : report.replace(
          '.json',
          `-${mode}${selection}-${options.browser}${options.software ? '-wasm' : ''}.json`,
        )
  function save() {
    const temp = path + '.' + process.pid
    writeFileSync(temp, JSON.stringify(output, null, 2))
    renameSync(temp, path)
  }
  let index = 0
  async function worker() {
    let browser
    let count = 0
    let retireAt = Infinity
    try {
      while (index < output.total) {
        const i = index++
        const item = chosen[i % chosen.length]
        // Long-lived headless Chrome processes have exited mid-probe on macOS.
        // Under load even a small batch can run long. Retire only between
        // cases so a slow run or a failed check always keeps its real result.
        const isolated = options.cadence || item.expect === 'recover'
        if (!browser?.isConnected() || count === 10 || performance.now() >= retireAt || isolated) {
          await browser?.close()
          browser = await launch()
          if (options.browser === 'chrome' && process.platform === 'darwin')
            retireAt = performance.now() + 15_000
          output.version = browser.version()
          count = 0
        }
        count++
        const result = await measure(browser, base, item)
        results.push({
          id: item.id,
          iteration: 1 + Math.floor(i / chosen.length),
          expect: item.expect,
          ...result,
        })
        console.log(results.length + '/' + output.total, item.id, result.status, result.reason)
        save()
      }
    } finally {
      await browser?.close()
    }
  }
  await Promise.all(Array.from({ length: jobs }, worker))
  output.finished = new Date().toISOString()
  save()
  console.log(
    path,
    Object.fromEntries(
      Object.entries(Object.groupBy(results, (x) => x.status)).map(([status, rows]) => [
        status,
        rows.length,
      ]),
    ),
  )
  if (
    results.some(
      (r) =>
        r.status === 'fail' ||
        (['unsupported', 'partial'].includes(r.status) && (r.expect !== 'probe' || options.strict)),
    )
  )
    process.exitCode = 1
} finally {
  server.close()
  server.closeAllConnections()
}
