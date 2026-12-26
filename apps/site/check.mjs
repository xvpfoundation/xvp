// Build the site and test it on a local Worker of its own.
import { execFileSync, spawn } from 'node:child_process'
import { once } from 'node:events'
import { createServer } from 'node:net'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'

process.chdir(fileURLToPath(new URL('.', import.meta.url)))
execFileSync('npm', ['run', 'build'], { stdio: 'inherit' })

// A free port, so that a Worker someone already runs stays as it is.
const server = createServer().listen(0, '127.0.0.1')
await once(server, 'listening')
const port = String(server.address().port)
server.close()
await once(server, 'close')

const origin = 'http://127.0.0.1:' + port
const worker = spawn(
  'node_modules/.bin/vite',
  ['preview', '--host', '127.0.0.1', '--port', port, '--strictPort'],
  { stdio: ['ignore', 'ignore', 'inherit'] },
)
try {
  const answers = () =>
    fetch(origin).then(
      () => true,
      () => false,
    )
  for (const end = Date.now() + 60000; !(await answers()); await delay(200)) {
    if (worker.exitCode !== null) throw new Error('The local Worker stopped.')
    if (Date.now() > end) throw new Error('The local Worker did not start within a minute.')
  }
  execFileSync('npm', ['test'], {
    stdio: 'inherit',
    env: { ...process.env, SITE_ORIGIN: origin },
  })
} finally {
  worker.kill()
}
