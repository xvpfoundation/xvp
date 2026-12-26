// Compile once against the actual 0.1.0 package. Change only the import map
// to run the same application against the candidate and then roll back.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  copyFileSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { chromium, firefox, webkit } from '../../../lab/web/browsers.mjs'
import { serve } from '../../../lab/shared/server.mjs'
import { traceClock } from './trace-clock.mjs'
import { checkCompatibility } from './test-compat.mjs'

const hash = (file) => createHash('sha256').update(readFileSync(file)).digest('hex')
const { version } = JSON.parse(readFileSync('packages/xvp-web/package.json', 'utf8'))
const repeat = Number(process.env.XVP_UPGRADE_TRIALS ?? 1)
assert.ok(Number.isInteger(repeat) && repeat > 0 && repeat <= 100)
const engines = { chrome: chromium, firefox, webkit }
const selected = process.env.XVP_UPGRADE_BROWSER
assert.ok(!selected || Object.hasOwn(engines, selected))
const previous = resolve(process.argv[2] ?? 'artifacts/xvp-web-0.1.0.tgz')
const candidate = resolve(process.env.XVP_PACK_DIR ?? 'artifacts', 'xvp-web-' + version + '.tgz')
assert.notEqual(hash(previous), hash(candidate), 'Set XVP_PACK_DIR to a distinct build')
const root = mkdtempSync(join(tmpdir(), 'xvp-upgrade-'))

function install(name, file, expected) {
  const dir = join(root, name)
  execFileSync(
    'npm',
    ['install', '--prefix', dir, '--offline', '--ignore-scripts', '--no-audit', '--no-fund', file],
    { cwd: root },
  )
  const sdk = join(dir, 'node_modules', 'xvp-web')
  const pkg = JSON.parse(readFileSync(join(sdk, 'package.json'), 'utf8'))
  assert.equal(pkg.version, expected)
  console.log(name, expected, hash(file))
  return ['index.js', ...readdirSync(join(sdk, 'assets')).map((asset) => 'assets/' + asset)].map(
    (path) => ['/bench/' + name + '/' + path, join(sdk, path)],
  )
}

async function trial(browser, base, route, expected) {
  const page = await browser.newPage()
  const errors = []
  page.on('pageerror', (error) => errors.push(error.message))
  try {
    await traceClock(page)
    await page.goto(base + '/bench/' + route + '.html')
    await page.waitForFunction(() => Boolean(window.player), null, { timeout: 10000 })
    assert.equal(await page.evaluate(() => window.currentBuild), route === 'candidate')
    console.log('Testing', route)
    await checkCompatibility(page, base + '/media/mp4-h264-aac.mp4', expected)
    assert.deepEqual(errors, [])
  } finally {
    await page.close()
  }
}

try {
  const extraFiles = [
    ...install('original', previous, '0.1.0'),
    ...install('candidate', candidate, version),
  ]
  const app = join(root, 'original')
  const types = join(app, 'node_modules/xvp-web/index.d.ts')
  assert.equal(hash(types), hash(new URL('./compat/web-0.1.0.d.ts', import.meta.url)))
  copyFileSync(types, join(app, 'web-0.1.0.d.ts'))
  copyFileSync(new URL('./compat/legacy.ts', import.meta.url), join(app, 'legacy.ts'))
  execFileSync(
    'tsc',
    [
      '--ignoreConfig',
      '--strict',
      '--target',
      'es2023',
      '--module',
      'esnext',
      '--moduleResolution',
      'bundler',
      'legacy.ts',
    ],
    { cwd: app, stdio: 'inherit' },
  )
  console.log('Legacy application', hash(join(app, 'legacy.js')))
  extraFiles.push(['/bench/legacy.js', join(app, 'legacy.js')])
  for (const route of ['original', 'candidate']) {
    const file = join(root, route + '.html')
    writeFileSync(
      file,
      `<!doctype html><meta charset="utf-8"><div id="stage" style="width:480px;height:270px"></div>
<button id="play">Play</button>
<script type="importmap">{"imports":{"xvp-web":"./${route}/index.js"}}</script>
<script type="module">
import * as sdk from 'xvp-web'
import {legacy} from './legacy.js'
const app=await legacy(document.querySelector('#stage'),document.querySelector('#play'))
Object.assign(window,{app, player:app.player, version:sdk.sdkVersion ?? '0.1.0',currentBuild:typeof sdk.sdkVersion==='string'})
</script>`,
    )
    extraFiles.push(['/bench/' + route + '.html', file])
  }
  const { base, server } = await serve(0, { mediaOnly: true, extraFiles })
  try {
    let failures = 0
    for (const engine of selected ? [engines[selected]] : Object.values(engines)) {
      for (let iteration = 1; iteration <= repeat; iteration++) {
        const browser = await engine.launch(engine === chromium ? { channel: 'chrome' } : {})
        try {
          console.log(browser.browserType().name(), browser.version())
          for (const route of ['original', 'candidate', 'original']) {
            try {
              await trial(browser, base, route, route === 'original' ? '0.1.0' : version)
            } catch (error) {
              failures++
              console.error('Failed', route, iteration, error)
            }
          }
        } finally {
          await browser.close()
        }
      }
    }
    assert.equal(failures, 0, 'Upgrade or rollback trial failed')
  } finally {
    server.closeAllConnections()
    server.close()
  }
} finally {
  rmSync(root, { recursive: true, force: true })
}
