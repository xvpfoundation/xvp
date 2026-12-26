// One new, silent test player per trial. Never attach to a user's player.
import assert from 'node:assert/strict'
import { execFileSync, spawn, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { once } from 'node:events'
import {
  existsSync,
  copyFileSync,
  mkdtempSync,
  openSync,
  readFileSync,
  writeFileSync,
  closeSync,
  writeSync,
  rmSync,
} from 'node:fs'
import { createConnection } from 'node:net'
import { resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { setTimeout as delay } from 'node:timers/promises'
import { scoreMotion } from './score.mjs'

const [route, mode, clip, observer, stage, out] = process.argv.slice(2)
const app = { vlc: 'VLC', iina: 'IINA' }[route]
const local = ['cpu', 'videotoolbox', 'avplayer'].includes(route)
const vlc = route === 'vlc'
assert.equal(process.platform, 'darwin')
assert.ok(local || ['mpv', 'iina', 'vlc'].includes(route))
const sustained = mode === 'sustained'
assert.ok(sustained || mode === 'playing' || (mode === 'paused' && !vlc))
assert.ok(!existsSync(out))
if (app) assert.equal(spawnSync('pgrep', ['-x', app]).status, 1, 'close existing player first')
const dir = mkdtempSync('/private/tmp/xvp-motion.')
const file = dir + '/motion.mp4',
  sock = dir + '/command',
  fifo = dir + '/input',
  log = dir + '/log'
const now = () => Number(process.hrtime.bigint()) / 1e9
const frames = [],
  costs = [],
  seeks = []
const trace = { route, mode, frames, costs, seeks, replies: [] }
const readLog = () => (existsSync(log) ? readFileSync(log, 'utf8') : '')
let pid, player, capture, client, input
const matching = () => {
  const found = spawnSync('pgrep', ['-x', app], { encoding: 'utf8' })
  if (found.status === 1) return undefined
  assert.equal(found.status, 0)
  const pids = found.stdout.trim().split(/\s+/)
  assert.ok(pids.every((id) => /^\d+$/.test(id)))
  const text = spawnSync('/bin/ps', ['-p', pids.join(','), '-o', 'pid=,command='], {
    encoding: 'utf8',
  }).stdout
  const matches = text
    .split('\n')
    .map((line) => line.trim().split(/\s+/))
    .filter(
      (row) =>
        row[1] === '/Applications/' + app + '.app/Contents/MacOS/' + app && row.includes(file),
    )
  assert.ok(matches.length <= 1)
  return Number(matches[0]?.[0])
}
async function waitFor(test, seconds, exiting = false, period = 6) {
  const limit = now() + seconds
  do {
    if (test()) return true
    if (player.exitCode !== null || (!exiting && capture?.exitCode != null))
      throw Error('player or observer exited')
    await delay(period)
  } while (now() < limit)
  return false
}
function command(value) {
  if (local) return writeSync(input, value + '\n')
  if (vlc) return client.write((value === 'quit' ? 'quit' : 'seek ' + value) + '\n')
  const args =
    value === 'quit'
      ? ['quit']
      : value === 'pause' || value === 'play'
        ? ['set_property', 'pause', value === 'pause']
        : ['seek', value, 'absolute+exact']
  client.write(JSON.stringify({ command: args }) + '\n')
}
async function trial() {
  copyFileSync(clip, file)
  trace.sha256 = createHash('sha256').update(readFileSync(file)).digest('hex')
  const open = ['-n', '-g', '-W', '--stdout', log, '--stderr', dir + '/err']
  let binary = '/usr/bin/open',
    args
  if (local) {
    execFileSync('mkfifo', [fifo])
    input = openSync(fifo, 'r+')
    args = [
      ...open,
      '--stdin',
      fifo,
      resolve(stage, 'XVPWindowLab.app'),
      '--args',
      sustained ? 'sustained' : 'motion',
      route,
      file,
    ]
  } else if (app) {
    const options = vlc
      ? [
          '--ignore-config',
          '--no-audio',
          '--avcodec-hw=none',
          '--no-video-title-show',
          '--no-osd',
          '--no-macosx-recentitems',
          '--no-media-library',
          '--macosx-video-autoresize',
          '--no-video-deco',
          '--extraintf=oldrc',
          '--rc-fake-tty',
          '--rc-unix=' + sock,
          '--codec=avcodec',
        ]
      : [
          '--mpv-audio=no',
          '--mpv-hwdec=no',
          '--mpv-resume-playback=no',
          '--mpv-save-position-on-quit=no',
          '--mpv-input-ipc-server=' + sock,
          '--mpv-osd-level=0',
        ]
    args = [...open, '/Applications/' + app + '.app', '--args', ...options, file]
  } else {
    binary = 'mpv'
    args = [
      '--no-config',
      '--no-audio',
      '--no-resume-playback',
      '--no-input-default-bindings',
      '--osd-level=0',
      '--no-osc',
      '--pause',
      '--hwdec=no',
      '--border=no',
      '--geometry=640x360-18+36',
      '--input-ipc-server=' + sock,
      file,
    ]
  }
  trace.launch = now()
  player = spawn(binary, args, { stdio: 'ignore' })
  if (app) {
    assert.ok(
      await waitFor(() => {
        pid = matching()
        return pid > 1
      }, 4),
      'missing unique pid',
    )
  } else if (local) {
    assert.ok(
      await waitFor(() => {
        pid = Number(/^motion pid (\d+)/m.exec(readLog())?.[1])
        return pid > 1
      }, 4),
      'missing lab pid',
    )
  } else pid = player.pid
  assert.ok(Number.isInteger(pid) && pid > 1)
  capture = spawn(resolve(observer), [String(pid)], { stdio: ['ignore', 'pipe', 'inherit'] })
  createInterface({ input: capture.stdout }).on('line', (line) => {
    const [key, ...values] = line.split(' '),
      row = values.map(Number)
    if (key === 'frame') frames.push(row)
    else if (key === 'cost') costs.push(row)
    else if (['window', 'timebase'].includes(key)) trace[key] = row
    else trace.observer = key
  })
  if (!local) {
    assert.ok(await waitFor(() => existsSync(sock), 4), 'missing socket')
    client = createConnection(sock)
    client.on('error', (e) => {
      trace.socketError = e.code
    })
    await once(client, 'connect')
    createInterface({ input: client }).on('line', (line) => {
      if (vlc) {
        if (/returned|Press pause/.test(line)) trace.replies.push(line.slice(0, 100))
      } else if (line.startsWith('{')) {
        const response = JSON.parse(line)
        if (response.error) trace.replies.push(response.error)
      }
    })
  }
  assert.ok(await waitFor(() => frames.some(([n]) => n >= 0), 6), 'missing startup picture')
  if (mode === 'paused') {
    if (route === 'iina') {
      command('pause')
      await delay(100)
      command(0)
    }
    assert.ok(await waitFor(() => frames.at(-1)?.[0] === 0, 2), 'missing initial zero')
    await delay(180)
    assert.equal(frames.at(-1)[0], 0)
  } else {
    if (!app) command('play')
    if (sustained) {
      // Leave four seconds of media after the measurement for orderly shutdown.
      const first = frames.find((row) => row[0] >= 0)
      assert.ok(await waitFor(() => now() - first[1] >= 122, 128, false, 100), 'short playback')
    } else assert.ok(await waitFor(() => frames.at(-1)?.[0] >= 242, 6), 'short playback')
  }
  for (const target of sustained ? [] : mode === 'paused' ? [180, 60, 240, 0] : [60, 180, 0, 240]) {
    const at = now()
    seeks.push({ at, target })
    command(target / 60)
    const observed = await waitFor(
      () => frames.some(([n, t]) => t >= at && n >= target && n <= target + 15),
      mode === 'paused' ? 1.5 : 0.65,
    )
    seeks.at(-1).observed = observed
    await delay(180)
  }
  trace.stop = now()
  command('quit')
  assert.ok(await waitFor(() => player.exitCode !== null, 3, true), 'player did not exit')
  assert.equal(player.exitCode, 0)
  if (local) {
    trace.commands = readLog()
      .split('\n')
      .filter((l) => l.startsWith('motion '))
    assert.equal(trace.commands.at(-1), 'motion done')
  }
  trace.score = scoreMotion(trace)
  console.log(JSON.stringify(trace.score))
  const motion = trace.score.motion
  if (
    trace.score.seeks.some((s) => s.clean === false || s.exactMs === null) ||
    motion?.backwards ||
    motion?.unreadable ||
    motion?.unseen.length
  )
    process.exitCode = 1
}
try {
  await trial()
} catch (error) {
  trace.error = error.message
  throw error
} finally {
  client?.destroy()
  if (input !== undefined) closeSync(input)
  if (capture?.exitCode === null) capture.kill()
  if (player?.exitCode === null) {
    if (app && pid && matching() === pid) process.kill(pid, 'SIGTERM')
    else if (!local && !app) player.kill()
  }
  if (vlc && existsSync(dir + '/err')) {
    const diagnostics = readFileSync(dir + '/err', 'utf8')
    trace.vlc = {
      videoToolbox: diagnostics.includes('Using Video Toolbox'),
      noFrame: (diagnostics.match(/no frame!/g) ?? []).length,
    }
  }
  writeFileSync(out, JSON.stringify(trace) + '\n', { flag: 'wx' })
  rmSync(dir, { recursive: true })
}
