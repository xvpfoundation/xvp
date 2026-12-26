// Opt-in local decoder fixtures. Keep both originals and clips out of releases.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  copyFileSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
} from 'node:fs'
import { open } from 'node:fs/promises'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'

const origins = new Set(['https://fate-suite.ffmpeg.org', 'https://samples.ffmpeg.org'])
const containers = new Set('avi flv loas mkv mov mp4 ogv oma ra rcv rm thd wav wma wmv'.split(' '))
const lab = fileURLToPath(new URL('../../.lab/', import.meta.url))
const cache = join(lab, 'conformance', 'originals')
const MiB = 1024 * 1024

function fields(object, allowed) {
  assert.ok(object && typeof object === 'object' && !Array.isArray(object))
  for (const key of Object.keys(object)) assert.ok(allowed.includes(key), 'Unknown field ' + key)
}

function validate(rows) {
  assert.ok(Array.isArray(rows) && rows.length > 0 && rows.length <= 64)
  const files = new Map()
  let total = 0
  for (const item of rows) {
    fields(item, ['codec', 'variant', 'kind', 'container', 'remux', 'source', 'sha256', 'bytes'])
    const { codec, variant, kind, container, remux, bytes } = item
    assert.match(codec, /^[a-z0-9_]{1,32}$/)
    if (variant !== undefined) assert.match(variant, /^[a-z0-9]{1,24}$/)
    assert.ok(kind === 'audio' || kind === 'video')
    assert.ok(containers.has(container))
    assert.equal(typeof item.source, 'string')
    const url = new URL(item.source)
    assert.ok(
      url.protocol === 'https:' && origins.has(url.origin) && !url.username && !url.password,
      'Invalid source origin',
    )
    assert.match(item.sha256, /^[0-9a-f]{64}$/)
    assert.ok(Number.isSafeInteger(bytes) && bytes > 0 && bytes <= 16 * MiB)
    total += bytes
    assert.ok(total <= 128 * MiB, 'Conformance originals exceed the download budget')
    if (remux !== undefined) {
      fields(remux, ['start', 'duration', 'fps'])
      const { start, duration, fps } = remux
      if (start !== undefined) assert.ok(Number.isFinite(start) && start >= 0 && start <= 120)
      if (duration !== undefined)
        assert.ok(Number.isFinite(duration) && duration > 0 && duration <= 120)
      if (fps !== undefined) assert.ok((codec === 'rv40' || codec === 'vc1') && fps === 25)
    }
    const name = codec + (variant ? '-' + variant : '') + '.' + container
    assert.ok(!files.has(name), 'Duplicate clip ' + name)
    files.set(name, item)
  }
  return files
}

async function original(item, scratch, download) {
  const file = join(cache, item.sha256)
  const stat = lstatSync(file, { throwIfNoEntry: false })
  if (stat?.isFile() && stat.size === item.bytes) {
    const digest = createHash('sha256').update(readFileSync(file)).digest('hex')
    if (digest === item.sha256) return file
  }
  if (!download)
    throw Error('Missing or corrupt cached original for ' + item.codec + '. Use --download.')

  const response = await fetch(item.source, {
    redirect: 'error',
    signal: AbortSignal.timeout(45000),
    headers: { 'Accept-Encoding': 'identity' },
  })
  const size = response.headers.get('content-length')
  if (response.status !== 200 || !response.body || (size !== null && Number(size) !== item.bytes)) {
    await response.body?.cancel()
    throw Error('Unexpected response for ' + item.source + ' (HTTP ' + response.status + ')')
  }
  // Enforce the bound even for a chunked body, before writing each chunk.
  const temporary = join(scratch, item.sha256)
  const hash = createHash('sha256')
  let received = 0
  const output = await open(temporary, 'wx')
  try {
    for await (const chunk of response.body) {
      received += chunk.length
      if (received > item.bytes) throw Error('Oversized download for ' + item.source)
      hash.update(chunk)
      await output.writeFile(chunk)
    }
  } finally {
    await output.close()
  }
  assert.equal(received, item.bytes, 'Incomplete download for ' + item.source)
  assert.equal(hash.digest('hex'), item.sha256, 'Checksum mismatch for ' + item.source)
  renameSync(temporary, file)
  return file
}

function streamCopy(input, output, audio, options) {
  const args = [
    '-v',
    'error',
    '-nostdin',
    '-threads',
    '1',
    '-protocol_whitelist',
    'file',
    '-i',
    input,
    '-map',
    audio ? '0:a:0' : '0:v:0',
    '-c',
    'copy',
    ...options,
    output,
  ]
  execFileSync('ffmpeg', args, { timeout: 30000 })
  assert.ok(lstatSync(output).size > 0, 'Empty clip ' + output)
}

function prepare(item, input, output) {
  if (!item.remux) return copyFileSync(input, output)
  const { start, duration, fps } = item.remux
  const audio = item.kind === 'audio'
  const args = []
  if (audio) args.push('-map_metadata', '-1')
  if (start !== undefined) args.push('-ss', String(start), '-avoid_negative_ts', 'make_zero')
  if (duration !== undefined) args.push('-t', String(duration))
  if (item.container === 'loas') args.push('-f', 'data')
  // The elementary VC-1 sample contains only I/P frames without timestamps.
  // RV40 already has timestamps, but its source advertises the wrong rate.
  if (fps && item.codec === 'vc1') args.push('-bsf:v', 'setts=ts=N/(25*TB)')
  if (fps && item.codec === 'rv40') args.push('-r:v', '25')
  streamCopy(input, output, audio, args)
}

async function stage(group, files, render) {
  const directory = join(lab, group)
  const clips = join(directory, 'clips')
  mkdirSync(clips, { recursive: true })
  const scratch = mkdtempSync(join(directory, 'prepare-'))
  try {
    for (const [name, item] of files) await render(item, join(scratch, name), scratch)
    for (const name of files.keys()) renameSync(join(scratch, name), join(clips, name))
    console.log('Prepared ' + files.size + ' clips in ' + clips)
  } finally {
    rmSync(scratch, { recursive: true, force: true })
  }
}

async function elementary() {
  const { corpus } = await import('./generate.mjs')
  const { dir } = corpus()
  const speech = fileURLToPath(new URL('../../samples/speech/', import.meta.url))
  const streams = new Map([
    ['clip.h264', [join(dir, 'mp4-h264-aac.mp4'), 'h264']],
    ['clip.hevc', [join(dir, 'mp4-hevc-aac.mp4'), 'hevc']],
    ['clip.m4v', [join(dir, 'mp4-mpeg4-aac.mp4'), 'm4v']],
    ['clip.mpeg2video', [join(dir, 'ts-mpeg2video-aac.ts'), 'mpeg2video']],
    ['nb.amr', [join(speech, 'amr-nb.3gp'), 'amr']],
    ['wb.amr', [join(speech, 'amr-wb.3gp'), 'amr']],
  ])
  await stage('elementary', streams, ([input, format], output) => {
    // MPEG-4 Part 2 stores its sequence header in the MP4 sample entry.
    const header = format === 'm4v' ? ['-bsf:v', 'dump_extra'] : []
    streamCopy(input, output, format === 'amr', [...header, '-f', format])
  })
}

const { values } = parseArgs({
  options: {
    offline: { type: 'boolean' },
    download: { type: 'boolean' },
    elementary: { type: 'boolean' },
    extra: { type: 'boolean' },
  },
})
if (values.offline && values.download)
  throw Error('Choose either --offline or --download for external fixtures.')
if (values.offline || values.download) {
  const files = validate(
    JSON.parse(readFileSync(new URL('conformance.json', import.meta.url), 'utf8')),
  )
  mkdirSync(cache, { recursive: true })
  await stage('conformance', files, async (item, output, scratch) => {
    prepare(item, await original(item, scratch, values.download), output)
  })
} else if (!values.elementary && !values.extra) {
  throw Error(
    'Use node lab/shared/conformance-files.mjs [--offline | --download] [--elementary] [--extra]',
  )
}
if (values.elementary) await elementary()

if (values.extra) {
  const { cases, generate } = await import('./extra-fixtures.mjs')
  const files = new Map(cases.map((item) => [item.codec + '.' + item.extension, item]))
  await stage('extra', files, (item, output) => generate(output, item))
}
