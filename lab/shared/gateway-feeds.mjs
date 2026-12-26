// Local test sources only. A deployment chooses its own fixed endpoints.
// No browser input reaches a process argument or selects a network address.
import { spawn } from 'node:child_process'
import { randomInt } from 'node:crypto'
import { createSocket } from 'node:dgram'
import { once } from 'node:events'
import { setTimeout as delay } from 'node:timers/promises'

export const transports = ['rtsp', 'rtp', 'udp-multicast', 'srt', 'rist']

// Describe the fixed payload before starting the sender. Probing the first
// RTP datagram for its type can consume the initial H.264 parameter sets.
function loopbackSession(port) {
  const session = [
    'v=0',
    'o=- 0 0 IN IP4 127.0.0.1',
    's=XVP',
    'c=IN IP4 127.0.0.1',
    't=0 0',
    'm=video ' + port + ' RTP/AVP 33',
    'a=rtpmap:33 MP2T/90000',
    '',
  ]
  return 'data:application/sdp;base64,' + Buffer.from(session.join('\r\n')).toString('base64')
}

// Match the lab's five quarter-second cells at 480 x 270.
function pictureClock() {
  const cells = ['drawbox=x=0:y=0:w=120:h=28:color=black:t=fill']
  for (let bit = 0; bit < 5; bit++) {
    const enabled = `mod(floor(t*4/${1 << bit}),2)`
    cells.push(`drawbox=x=${24 * bit}:y=0:w=24:h=28:color=white:t=fill:enable='${enabled}'`)
  }
  return cells.join(',')
}

export async function publish(kind, response, signal, { marked = false } = {}) {
  const local = '127.0.0.1'
  const group = '239.255.99.97'
  const port = randomInt(24000, 30000) * 2
  const host = local + ':' + port
  const [rx, tx] = {
    rtp: [
      [
        '-protocol_whitelist',
        'data,udp,rtp',
        '-f',
        'sdp',
        '-localaddr',
        local,
        '-i',
        loopbackSession(port),
      ],
      ['-f', 'rtp_mpegts', 'rtp://' + host + '?pkt_size=1328'],
    ],
    rtsp: [
      [
        '-rtsp_flags',
        'listen',
        '-listen_timeout',
        '8',
        '-rtsp_transport',
        'tcp',
        '-i',
        'rtsp://' + host + '/feed',
      ],
      ['-f', 'rtsp', '-rtsp_transport', 'tcp', 'rtsp://' + host + '/feed'],
    ],
    rist: [
      ['-f', 'mpegts', '-i', 'rist://@' + host],
      ['-f', 'mpegts', 'rist://' + host],
    ],
    srt: [
      ['-f', 'mpegts', '-i', 'srt://' + host + '?mode=listener'],
      ['-f', 'mpegts', 'srt://' + host + '?mode=caller&pkt_size=1316'],
    ],
    'udp-multicast': [[], ['-f', 'mpegts', 'pipe:1']],
  }[kind]
  const children = [],
    sockets = []
  const controller = new AbortController()
  const finish = () => controller.abort()
  const done = AbortSignal.any([signal, controller.signal])
  response.once('close', finish)
  const start = (args) => {
    const child = spawn(
      process.env.XVP_GATEWAY_FFMPEG ?? 'ffmpeg',
      ['-hide_banner', '-nostdin', '-v', 'error', ...args],
      { stdio: ['ignore', 'pipe', 'inherit'] },
    )
    const closed = new Promise((resolve) => child.once('close', resolve))
    children.push({ child, closed })
    child.once('error', finish)
    child.once('exit', finish)
    return child.stdout
  }
  try {
    response.writeHead(200, { 'Content-Type': 'video/mp2t' })
    const map = ['-map', '0:v:0', '-map', '0:a:0', '-c', 'copy', '-muxdelay', '0']
    let multicast
    if (kind === 'udp-multicast') {
      // Bind both sides to loopback. TTL zero confines packets to this host.
      const subscriber = createSocket('udp4')
      multicast = createSocket('udp4')
      sockets.push(subscriber, multicast)
      for (const socket of sockets) socket.on('error', finish)
      subscriber.bind(port, group)
      await once(subscriber, 'listening', { signal: done })
      subscriber.addMembership(group, local)
      multicast.bind(0, local)
      await once(multicast, 'listening', { signal: done })
      multicast.setMulticastInterface(local)
      multicast.setMulticastTTL(0)
      multicast.setMulticastLoopback(true)
      subscriber.on('message', (packet, sender) => {
        if (sender.address === local && !response.write(packet)) finish()
      })
    } else {
      start([
        '-fflags',
        '+genpts',
        '-analyzeduration',
        '500000',
        '-probesize',
        '800000',
        ...rx,
        ...map,
        '-f',
        'mpegts',
        'pipe:1',
      ]).pipe(response)
      await delay(500, undefined, { signal: done })
    }
    done.throwIfAborted()
    const source = start([
      '-re',
      '-i',
      'samples/night-signal.mp4',
      '-t',
      '25',
      ...map,
      '-c:v',
      'libx264',
      '-preset',
      'ultrafast',
      '-tune',
      'zerolatency',
      '-vf',
      marked ? 'scale=480:-2,' + pictureClock() : 'scale=480:-2',
      '-g',
      '24',
      '-bf',
      '0',
      ...tx,
    ])
    if (multicast) {
      let tail = Buffer.alloc(0)
      source.on('data', (data) => {
        if (done.aborted) return
        const chunk = Buffer.concat([tail, data])
        let i = 0
        for (; i + 1316 <= chunk.length; i += 1316)
          multicast.send(chunk.subarray(i, i + 1316), port, group, (error) => {
            if (error) finish()
          })
        tail = chunk.subarray(i)
      })
    }
    if (!done.aborted)
      await new Promise((resolve) => done.addEventListener('abort', resolve, { once: true }))
  } catch (error) {
    if (!done.aborted) throw error
  } finally {
    finish()
    for (const socket of sockets) socket.close()
    for (const { child } of children) {
      if (child.exitCode === null && !child.signalCode) child.kill('SIGKILL')
      child.stdout.destroy()
    }
    await Promise.all(children.map(({ closed }) => closed))
    response.destroy()
  }
}
