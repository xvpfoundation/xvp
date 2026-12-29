import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'

// The controls, lazy engine import, workers and Wasm must change address together.
function revision(files, bytes) {
  const hash = createHash('sha256')
  for (const file of files)
    hash
      .update(file)
      .update('\0')
      .update(createHash('sha256').update(bytes.get(file)).digest())
  return hash.digest('hex')
}

// Read the preceding release before the build clears its output. A clean Worker
// build carries it forward from the same origin as the published sample videos.
export async function runtime(sdk, out, published) {
  const files = [
    'index.js',
    'player.js',
    ...readdirSync(sdk + '/assets').map((file) => 'assets/' + file),
  ].sort()
  const bytes = new Map(files.map((file) => [file, readFileSync(sdk + '/' + file)]))
  const current = { id: revision(files, bytes), files }
  const root = '/sdk/build/' + current.id
  async function read(path) {
    if (!published) return existsSync(out + path) ? readFileSync(out + path) : undefined
    const response = await fetch('https://xvpfoundation.com' + path, {
      redirect: 'error',
      signal: AbortSignal.timeout(60000),
    })
    if (response.status === 404) return
    if (!response.ok) throw new Error('Cannot restore ' + path)
    return Buffer.from(await response.arrayBuffer())
  }
  const manifest = await read('/sdk/runtime.json')
  const last = manifest && JSON.parse(manifest)
  const previous = last?.current.id === current.id ? last.previous : last?.current
  const retained = new Map()
  if (previous) {
    if (
      !/^[a-f0-9]{64}$/.test(previous.id) ||
      !Array.isArray(previous.files) ||
      previous.files.length > 100
    )
      throw new Error('Invalid previous SDK revision')
    for (const file of previous.files) {
      if (
        typeof file !== 'string' ||
        !/^(?:index\.js|player\.js|assets\/[\w.-]+\.(?:m?js|wasm))$/.test(file)
      )
        throw new Error('Invalid previous SDK asset')
      const data = await read('/sdk/build/' + previous.id + '/' + file)
      if (!data) throw new Error('Missing previous SDK asset ' + file)
      retained.set(file, data)
    }
    if (revision(previous.files, retained) !== previous.id)
      throw new Error('Previous SDK revision does not match')
  }
  return {
    root,
    write() {
      function save(id, bundle) {
        const directory = out + '/sdk/build/' + id
        mkdirSync(directory + '/assets', { recursive: true })
        for (const [file, data] of bundle) writeFileSync(directory + '/' + file, data)
      }
      save(current.id, bytes)
      if (previous) save(previous.id, retained)
      writeFileSync(out + '/sdk/runtime.json', JSON.stringify({ current, previous }))
    },
  }
}
