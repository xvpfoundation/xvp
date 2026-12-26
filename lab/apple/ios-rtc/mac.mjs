// A test-only IPv4 STUN Binding responder. No public interfaces, relays,
// discovery service, credentials, logged candidates or external traffic.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { createSocket } from 'node:dgram'
import { once } from 'node:events'

const loopback = '127.0.0.1'
const socket = createSocket('udp4')
const cookie = 0x2112a442
let count = 0
socket.on('message', (pkt, client) => {
  if (
    client.address !== loopback ||
    pkt.length < 20 ||
    pkt.length > 1200 ||
    pkt.length % 4 !== 0 ||
    pkt.readUInt16BE() !== 1 ||
    pkt.readUInt16BE(2) !== pkt.length - 20 ||
    pkt.readUInt32BE(4) !== cookie ||
    count >= 128
  )
    return
  // Success response with the request transaction ID and XOR-MAPPED-ADDRESS.
  const answer = Buffer.alloc(32)
  answer.writeUInt16BE(0x101)
  answer.writeUInt16BE(12, 2)
  pkt.copy(answer, 4, 4, 20)
  answer.writeUInt16BE(0x20, 20)
  answer.writeUInt16BE(8, 22)
  answer[25] = 1
  answer.writeUInt16BE(client.port ^ (cookie >>> 16), 26)
  answer.writeUInt32BE(0x7f000001 ^ cookie, 28)
  socket.send(answer, client.port, loopback)
  count++
})
socket.bind(0, loopback)
await once(socket, 'listening')
try {
  const tests = spawn(
    'xcodebuild',
    [
      '-project',
      'MacPeerCheck.xcodeproj',
      '-scheme',
      'MacPeerCheck',
      '-destination',
      'platform=macOS,arch=' + (process.arch === 'arm64' ? 'arm64' : 'x86_64'),
      'CODE_SIGN_IDENTITY=-',
      '-parallel-testing-enabled',
      'NO',
      '-test-iterations',
      '3',
      ...process.argv.slice(2),
      'test',
    ],
    {
      cwd: import.meta.dirname,
      stdio: 'inherit',
      timeout: 240000,
      env: { ...process.env, TEST_RUNNER_XVP_MAC_RTC_STUN_PORT: String(socket.address().port) },
    },
  )
  const [status] = await once(tests, 'close')
  assert.equal(status, 0, 'hosted receiver tests failed')
  assert.ok(count > 0, 'missing STUN requests')
  console.log('XVP loopback STUN replies', count)
} finally {
  socket.close()
}
