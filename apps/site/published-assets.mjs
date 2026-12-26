import { createHash } from 'node:crypto'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { out } from './lib/out.mjs'

// The Worker deploy replaces the whole asset set. Carry the published player and
// media forward only if every file matches the release pinned in the repository.
export async function restorePublishedAssets() {
  const assets = JSON.parse(readFileSync('published-assets.json', 'utf8'))
  const files = Object.entries(assets)
  if (!assets['sdk/player.js'])
    throw new Error(
      'The published SDK has no player.js, which the homepage needs. Deploy a full build once, then add its digests to published-assets.json.',
    )
  console.log(`Reusing ${files.length} published SDK and media files`)
  async function download([path, digest]) {
    const url = 'https://xvpfoundation.com/' + path
    for (let attempt = 1; ; attempt++) {
      try {
        const response = await fetch(url, { signal: AbortSignal.timeout(60000), redirect: 'error' })
        if (!response.ok) throw new Error(`${url} returned ${response.status}`)
        const bytes = new Uint8Array(await response.arrayBuffer())
        if (createHash('sha256').update(bytes).digest('hex') !== digest)
          throw new Error(`Unexpected content for ${path}. Check published-assets.json`)
        mkdirSync(dirname(out + '/' + path), { recursive: true })
        writeFileSync(out + '/' + path, bytes)
        return
      } catch (error) {
        if (attempt === 3) throw error
        await delay(1000 * attempt)
      }
    }
  }
  for (let i = 0; i < files.length; i += 4) await Promise.all(files.slice(i, i + 4).map(download))
}
