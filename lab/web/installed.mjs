// Run the real player in a browser installed on the test device. Only this
// opt-in server accepts results. The browser never supplies a filesystem path.
import { randomUUID } from 'node:crypto'
import { readFileSync, renameSync, writeFileSync } from 'node:fs'
import { parseArgs } from 'node:util'
import { serve } from '../shared/server.mjs'
import { selectMatrix } from '../shared/codec-matrix.mjs'

const { values } = parseArgs({
  options: {
    port: { type: 'string', default: '0' },
    case: { type: 'string', multiple: true },
    repeat: { type: 'string', default: '1' },
    software: { type: 'boolean' },
    'codec-matrix': { type: 'boolean' },
  },
})
selectMatrix(values)
const repeat = Number(values.repeat)
if (!Number.isInteger(repeat) || repeat < 1 || repeat > 100) throw Error('Use 1–100 repeats')
if (values.case && new Set(values.case).size !== values.case.length)
  throw Error('Choose unique IDs and use --repeat to repeat cases')
let shutdown
function closeLab() {
  clearTimeout(shutdown)
  lab.server.close()
  lab.server.closeAllConnections()
}

// Navigate away from the test player before closing its origin. Even a
// paused player can prefetch ranges after its first sample becomes visible.
function complete() {
  const { total, failed } = next()
  const controls = report.results.filter((r) => r.status === 'control').length
  const passes = total - controls - failed
  return `<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Playback checks complete · XVP</title><link rel="icon" href="data:,">
<style>
:root{color-scheme:light dark;background:light-dark(#fff,#0b0b0e);color:light-dark(#111114,#faf9fc)}
body{margin:0;display:grid;place-items:center;min-height:100vh;font:1.0625rem/1.55 'Mona Sans',system-ui,sans-serif}
main{max-width:42rem;padding:2rem}h1{font-size:clamp(1.875rem,1.4rem + 2vw,3.125rem);line-height:1.1;letter-spacing:-.03em}
p,code{color:light-dark(#54525f,#b9b8c4);overflow-wrap:anywhere}
</style><main><strong>XVP test lab</strong>
<h1>${total} / ${total} completed · ${failed} failed</h1>
<p>${passes} passed · ${controls} expected faults detected</p>
<p>Report saved to <code>${path}</code></p></main></html>`
}

const installed = async (req, res) => {
  if (req.method === 'GET' && report.finished) {
    res.once('finish', closeLab)
    return res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' }).end(complete())
  }
  if (req.method === 'GET')
    return res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' }).end(page())
  if (req.method !== 'POST') return res.writeHead(405).end()
  if (req.headers['x-xvp-run'] !== token) return res.writeHead(403).end()
  try {
    let payload = ''
    req.setEncoding('utf8')
    for await (const chunk of req) {
      payload += chunk
      if (payload.length > 8192) return res.writeHead(413).end()
    }
    const { index, result } = JSON.parse(payload)
    const ua = req.headers['user-agent']
    if (report.agent && report.agent !== ua) return res.writeHead(409).end()
    if (index !== report.results.length || !chosen[index] || !result?.status)
      return res.writeHead(409).end()
    const { id, expect, iteration } = chosen[index]
    const success = ['freeze', 'mute', 'reject'].includes(expect) ? 'control' : 'pass'
    if (
      ![success, 'fail', 'partial', 'unsupported'].includes(result.status) ||
      typeof result.reason !== 'string'
    )
      return res.writeHead(400).end()
    if (!index) {
      const match = ua.match(/(Firefox|Chrome|Version)\/([\d.]+)/)
      report.browser =
        match?.[1] === 'Version' && ua.includes('Safari/')
          ? 'safari'
          : (match?.[1]?.toLowerCase() ?? 'other')
      report.version = match?.[2] ?? 'unknown'
      report.agent = ua
      console.log(ua)
    }
    report.results.push({ ...result, id, iteration, expect })
    console.log(report.results.length + '/' + report.total, id, result.status, result.reason)
    if (report.results.length === report.total) report.finished = new Date().toISOString()
    writeFileSync(path + '.tmp', JSON.stringify(report, null, 2))
    renameSync(path + '.tmp', path)
    if (report.finished) {
      console.log(path)
      if (report.results.some((row) => !['pass', 'control'].includes(row.status)))
        process.exitCode = 1
      // The user may close the tab before requesting the completion page.
      shutdown = setTimeout(closeLab, 5000)
    }
    res.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify(next()))
  } catch {
    res.writeHead(400).end()
  }
}
const token = randomUUID()
const lab = await serve(Number(values.port), { installed })
const items = values.case
  ? values.case.map((id) => {
      const item = lab.cases.find((c) => c.id === id)
      if (!item) throw Error('Unknown case ' + id)
      return item
    })
  : lab.cases
const chosen = Array.from({ length: repeat }, (_, i) =>
  items.map((item) => ({ ...item, iteration: i + 1 })),
).flat()
const report = {
  key: lab.key,
  build: lab.build,
  mode: values.case ? 'selection' : 'full',
  jobs: 1,
  repeat,
  software: Boolean(values.software),
  installed: true,
  started: new Date().toISOString(),
  total: chosen.length,
  results: [],
}
const path = lab.report.replace(/\.json$/, '-installed-' + Date.now() + '.json')
const next = () => ({
  index: report.results.length,
  item: chosen[report.results.length],
  total: report.total,
  software: report.software,
  failed: report.results.filter((r) => !['pass', 'control'].includes(r.status)).length,
})
// Use an inline module before the app so the audio observation is installed
// before the first AudioContext. CLI case IDs only select known local fixtures.
const page = () =>
  readFileSync('dist/index.html', 'utf8').replace(
    '<head>',
    () =>
      '<head><script type="module">const token=' +
      JSON.stringify(token) +
      ';let current=' +
      JSON.stringify(next()).replaceAll('<', '\\u003c') +
      ';' +
      readFileSync('lab/web/installed.js', 'utf8') +
      '</script>',
  )
console.log('Open', lab.base + '/installed', 'and press Start checks.', path)
