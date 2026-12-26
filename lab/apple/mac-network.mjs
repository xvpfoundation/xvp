// Run the Apple network fixtures on ephemeral loopback ports. Every named
// method must produce a passing Swift Testing result, including after a retry.
import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { once } from 'node:events'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { stripVTControlCharacters } from 'node:util'
import { appleSimulator } from './apple-simulator.mjs'

const groups = {
  reports: [
    '',
    'hostileReport redactedPlaybackReport reportRetainsCountsAcrossTraceEviction cancellationAndRecoveryAfterFailure rejectedHLSWithPlaylistSuffixDoesNotCycleBetweenReaders',
  ],
  session: [
    'SESSION REVERSE CONNECT DENY',
    'isolatedMediaSession mediaSessionLimits renewedMediaFile mediaRenewalLimits',
  ],
  boundary: ['BOUNDARY', 'markedCodecBoundaries'],
  events: ['EVENTS', 'dashEventWindow dashEventSeek nativeTimedTitles'],
  radio: ['RADIO', 'radioTitles'],
  offline: [
    'OFFLINE',
    'offlineEviction offlineRejection offlinePurgeAndCorruptIndex offlineRemovalDuringTransfer',
  ],
  mirror: ['PRIMARY MIRROR', 'mirrorOutage cancelMirror mirrorRefusals'],
  chunks: [
    'CHUNK',
    'headlessDASH interruptHeadlessDASH rejectUnsafeDASHSamples reportHeldDASH replaceEarlyDASH earlyDASHStarvation replacePublishedDASH cancelBlockedDASH truncatedEarlyDASH earlyDASHPlayback',
  ],
  broadcasts: [
    'BROADCAST',
    'transportReplay transportReplayLimits alternateStarts alternateStall alternatePathWait alternateIsolation gatewayRejectsRedirect',
  ],
  gateway: ['GATEWAY', 'gatewayPlayback gatewayRejectsUnsafeRoutes gatewayLateOutput'],
}

const children = new Set()
let temporary
function stop() {
  for (const child of children) child.kill()
  if (temporary) {
    rmSync(temporary, { recursive: true, force: true })
    temporary = undefined
  }
}

async function fixture(name, env) {
  if (name === 'reports') {
    temporary = mkdtempSync(resolve(tmpdir(), 'xvp-export-'))
    env.XVP_PRIVATE_MOVIE = resolve(temporary, 'XVP-private #العربية.mp4')
    execFileSync('ffmpeg', [
      '-v',
      'error',
      '-nostdin',
      '-n',
      '-i',
      'testdata/Clip.mp4',
      '-map',
      '0',
      '-c',
      'copy',
      '-metadata',
      'title=XVP-private العربية "seeks":999,"stalls":994',
      '-metadata',
      'artist=XVP-private-name',
      '-metadata:s:a:0',
      'handler_name=XVP-private-voice',
      env.XVP_PRIVATE_MOVIE,
    ])
    return
  }
  const keys = groups[name][0].split(' ').map((key) => 'XVP_' + key + '_PORT')
  const args = ['lab/apple/ios-' + name + '.mjs']
  if (name === 'session') args.push('--one-line')
  const server = spawn(process.execPath, args, {
    stdio: ['ignore', 'pipe', 'inherit'],
  })
  children.add(server)
  const timer = setTimeout(() => server.kill(), 30000)
  const lines = createInterface({ input: server.stdout })
  try {
    const [line] = await Promise.race([
      once(lines, 'line'),
      once(server, 'exit').then(() => {
        throw Error('Failed to start ' + name)
      }),
    ])
    const values = line.split(' ')
    assert.equal(values.length, keys.length)
    for (const [i, key] of keys.entries()) {
      const match = /^TEST_RUNNER_(XVP_[A-Z]+_PORT)=(\d+)$/.exec(values[i])
      assert.ok(match && match[1] === key && +match[2] > 0 && +match[2] <= 65535, line)
      env[key] = match[2]
    }
    lines.on('line', (message) => console.error(name, message))
  } finally {
    clearTimeout(timer)
  }
}

// xcodebuild needs the complete Swift Testing identifier, including
// parameter labels. The exact pass set below catches missing selectors.
function selector(test) {
  const params = {
    hostileReport: '_',
    gatewayPlayback: '_',
    renewedMediaFile: '_',
    headlessDASH: 'hardware',
    replacePublishedDASH: 'starved',
    truncatedEarlyDASH: 'last',
    redactedPlaybackReport: 'path',
    isolatedMediaSession: 'proxy',
    offlineEviction: 'byBytes',
  }
  const suite = groups.reports[1].split(' ').slice(1).includes(test) ? 'PlayerTests' : 'CodecTests'
  const label = Object.hasOwn(params, test) ? params[test] + ':' : ''
  return `-only-testing:XVPTests/${suite}/${test}(${label})`
}

async function main() {
  const args = process.argv.slice(2)
  const television = args[0] === '--tvos'
  if (television) args.shift()
  const [pkg = 'packages/xvp-apple', ...selection] = args
  const target = television ? appleSimulator('tvOS') : undefined
  const names = selection.length ? selection : Object.keys(groups)
  assert.equal(new Set(names).size, names.length)
  if (names.includes('gateway')) {
    const executable = process.env.XVP_GATEWAY_FFMPEG ?? 'ffmpeg'
    const list = execFileSync(executable, ['-hide_banner', '-protocols'], {
      encoding: 'utf8',
      timeout: 10000,
    })
    const [input, output] = list.split(/^Output:\s*$/m)
    for (const protocol of ['srt', 'rist']) {
      assert.ok(
        [input, output].every((side) => side?.split(/\s+/).includes(protocol)),
        `Set XVP_GATEWAY_FFMPEG to a build with ${protocol} input and output. Checked ${executable}`,
      )
    }
  }
  const fixtures = {}
  for (const name of names) {
    assert.ok(Object.hasOwn(groups, name), 'Unknown network fixture ' + name)
    await fixture(name, fixtures)
  }
  const tests = names.flatMap((name) => groups[name][1].split(' '))
  if (process.env.XVP_CONNECT_CONTROL === '1') {
    assert.ok(names.includes('session'), 'The CONNECT control requires the session fixture')
    fixtures.XVP_CONNECT_CONTROL = '1'
    tests.push('loopbackConnectControl')
  }
  const env = { ...process.env }
  for (const [key, value] of Object.entries(fixtures))
    env[(television ? 'TEST_RUNNER_' : '') + key] = value
  const swift = spawn(
    'xcrun',
    television
      ? [
          'xcodebuild',
          '-scheme',
          'XVP',
          '-destination',
          target.destination,
          '-derivedDataPath',
          resolve(pkg, '.build/tvos-network'),
          '-jobs',
          '4',
          '-parallel-testing-enabled',
          'NO',
          'SWIFT_TREAT_WARNINGS_AS_ERRORS=YES',
          ...tests.map(selector),
          'test',
        ]
      : [
          'swift',
          'test',
          '--package-path',
          resolve(pkg),
          '--no-parallel',
          '--jobs',
          '4',
          '-Xswiftc',
          '-warnings-as-errors',
          '--filter',
          tests.join('|'),
        ],
    { cwd: television ? resolve(pkg) : undefined, env, stdio: ['ignore', 'pipe', 'inherit'] },
  )
  children.add(swift)
  const passed = new Set()
  const lines = createInterface({ input: swift.stdout })
  lines.on('line', (line) => {
    console.log(line)
    const result = /Test (\w+)\(.*?\)(?: with \d+ test cases?)? passed after/.exec(
      stripVTControlCharacters(line),
    )
    if (result) passed.add(result[1])
  })
  const [code] = await once(swift, 'close')
  children.delete(swift)
  assert.equal(code, 0, 'Swift tests failed')
  assert.deepEqual(passed, new Set(tests), 'Missing, skipped or unexpected Swift test')
  for (const server of children)
    assert.ok(server.exitCode === null && server.signalCode === null, 'Fixture stopped early')
}
process.once('SIGINT', () => process.exit(130))
process.once('SIGTERM', () => process.exit(143))
process.on('exit', stop)
try {
  await main()
} finally {
  stop()
}
