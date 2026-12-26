// Feed names select fixed loopback test pairs. No caller-supplied FFmpeg options.
import { createServer } from 'node:http'
import { publish, transports } from '../shared/gateway-feeds.mjs'

const host = '127.0.0.1'
let active = false
const server = createServer(async (req, res) => {
  if (
    req.headers.host !== host + ':' + server.address().port ||
    req.headers.origin ||
    req.headers['sec-fetch-site'] ||
    req.headers.range ||
    req.headers.cookie ||
    req.headers.authorization ||
    req.method !== 'GET'
  )
    return res.writeHead(403).end()
  const transport = transports.find((name) => req.url === '/' + name + '.ts')
  if (!transport) return res.writeHead(404).end()
  if (active) return res.writeHead(409).end()
  active = true
  const stop = new AbortController()
  res.once('close', () => stop.abort())
  try {
    await publish(transport, res, stop.signal, { marked: true })
  } catch (error) {
    console.error(transport, error.message)
    process.exitCode = 1
    res.destroy()
  } finally {
    active = false
    console.log('closed', transport)
  }
})
server.listen(0, host, () => console.log('TEST_RUNNER_XVP_GATEWAY_PORT=' + server.address().port))
