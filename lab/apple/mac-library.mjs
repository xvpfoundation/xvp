// Exercise a local package as a public client over a private loopback origin.
import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { once } from 'node:events'
import { cpSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { range } from '../shared/range.mjs'
import { appleSimulator } from './apple-simulator.mjs'

const args = process.argv.slice(2)
const television = args[0] === '--tvos'
if (television) args.shift()
const [pkg = 'packages/xvp-apple', clip = '.lab/ios-frames/bframes.mp4'] = args
const target = television ? appleSimulator('tvOS') : undefined
// Automatic MP4 selection retries with the reader when AVPlayer reports
// a missing audio or video track. Keep the numbered AVC bitstream intact.
const dir = mkdtempSync(join(tmpdir(), 'xvp-library-'))
const input = join(dir, 'av.mp4')
try {
  execFileSync(
    'ffmpeg',
    [
      '-v',
      'error',
      '-i',
      clip,
      '-f',
      'lavfi',
      '-i',
      'anullsrc=r=48000:cl=stereo',
      '-t',
      '5',
      '-c:v',
      'copy',
      '-c:a',
      'aac',
      '-fflags',
      '+bitexact',
      '-movflags',
      'faststart',
      input,
    ],
    { timeout: 30000 },
  )
  const movie = readFileSync(input)
  const silent = readFileSync(clip)
  for (const media of [movie, silent])
    console.log('XVP LIBRARY SHA256', createHash('sha256').update(media).digest('hex'))
  let phase = 'initial'
  let refused = 0
  const reads = new Set()
  const server = createServer((req, res) => {
    if (
      req.headers.host !== '127.0.0.1:' + server.address().port ||
      req.headers.origin ||
      req.headers.cookie ||
      req.headers.authorization ||
      !['GET', 'HEAD'].includes(req.method)
    ) {
      refused++
      return res.writeHead(403).end()
    }
    const match = /^\/(native|reader)\/(initial|replacement|relaunch|silent)\.mp4$/.exec(req.url)
    if (
      !match ||
      (phase === 'relaunch') !== ['relaunch', 'silent'].includes(match[2]) ||
      (match[2] === 'silent' && match[1] !== 'native') ||
      (match[2] === 'initial' && reads.has('/' + match[1] + '/replacement.mp4'))
    ) {
      refused++
      return res.writeHead(404).end()
    }
    const media = match[2] === 'silent' ? silent : movie
    const size = media.length,
      header = req.headers.range
    const span = header == null ? { start: 0, end: size - 1 } : range(header, size)
    if (!span) return res.writeHead(416, { 'Content-Range': 'bytes */' + size }).end()
    const { start, end } = span
    res.setHeader('Accept-Ranges', 'bytes')
    res.setHeader('Cache-Control', 'no-store')
    res.setHeader('Content-Type', 'video/mp4')
    res.setHeader('Content-Length', end - start + 1)
    if (header != null) res.setHeader('Content-Range', 'bytes ' + start + '-' + end + '/' + size)
    res.writeHead(header == null ? 200 : 206)
    if (req.method === 'GET') reads.add(req.url)
    res.end(req.method === 'HEAD' ? undefined : media.subarray(start, end + 1))
  })
  try {
    for (const path of [
      'Package.swift',
      'Sources',
      'Tests/XVPTests/Fixtures',
      'XVPBridge.xcframework',
    ])
      cpSync(join(pkg, path), join(dir, path), { recursive: true, dereference: true })
    cpSync(
      'packages/xvp-apple/Tests/XVPTests/FrameMarker.swift',
      join(dir, 'Tests/XVPTests/FrameMarker.swift'),
    )
    cpSync(
      'lab/apple/ios-client/LibraryTests.swift',
      join(dir, 'Tests/XVPTests/LibraryTests.swift'),
    )
    server.listen(0, '127.0.0.1')
    await once(server, 'listening')
    for (phase of ['initial', 'relaunch']) {
      const prefix = television ? 'TEST_RUNNER_' : ''
      const test = spawn(
        'xcrun',
        television
          ? [
              'xcodebuild',
              '-scheme',
              'XVP',
              '-destination',
              target.destination,
              '-derivedDataPath',
              join(dir, 'derived'),
              '-jobs',
              '3',
              '-parallel-testing-enabled',
              'NO',
              'SWIFT_TREAT_WARNINGS_AS_ERRORS=YES',
              '-only-testing:XVPTests/LibraryTests',
              phase === 'initial' ? 'test' : 'test-without-building',
            ]
          : [
              'swift',
              'test',
              ...(phase === 'relaunch' ? ['--skip-build'] : []),
              '--jobs',
              '3',
              '--no-parallel',
              '-Xswiftc',
              '-warnings-as-errors',
              '--filter',
              'LibraryTests',
            ],
        {
          cwd: dir,
          env: {
            ...process.env,
            [prefix + 'XVP_LIBRARY_DATA']: dir,
            [prefix + 'XVP_LIBRARY_PHASE']: phase,
            [prefix + 'XVP_LIBRARY']: 'http://127.0.0.1:' + server.address().port,
          },
          stdio: ['ignore', 'pipe', 'pipe'],
          timeout: 180000,
        },
      )
      let report = ''
      for (const stream of [test.stdout, test.stderr]) {
        stream.setEncoding('utf8')
        stream.on('data', (text) => {
          process.stdout.write(text)
          report += text
        })
      }
      const [code] = await once(test, 'close')
      assert.equal(code, 0)
      const message = phase === 'initial' ? 'finished' : 'relaunched'
      for (const route of ['reader', 'native'])
        assert.equal(report.split('XVP LIBRARY ' + message + ' ' + route).length, 2)
      if (phase === 'relaunch') assert.match(report, /XVP LIBRARY fallback frame=78/)
      assert.equal(reads.size, phase === 'initial' ? 4 : 7)
    }
    assert.equal(refused, 0, 'Unexpected request for a stale source')
    console.log('XVP LIBRARY paths checked', reads.size)
  } finally {
    server.closeAllConnections()
    server.close()
  }
} finally {
  rmSync(dir, { recursive: true, force: true })
}
