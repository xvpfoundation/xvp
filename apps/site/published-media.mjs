import { createHash } from 'node:crypto'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { out } from './lib/out.mjs'

// The Worker deploy replaces the whole asset set. Carry the published videos forward only if every
// file matches its digest in the repository.
export async function restorePublishedMedia() {
  const files = Object.entries(JSON.parse(readFileSync('published-media.json', 'utf8')))
  console.log(`Reusing ${files.length} published media files`)
  async function download([path, digest]) {
    const url = 'https://xvpfoundation.com/' + path
    for (let attempt = 1; ; attempt++) {
      try {
        const response = await fetch(url, { signal: AbortSignal.timeout(60000), redirect: 'error' })
        if (!response.ok) throw new Error(`${url} returned ${response.status}`)
        const bytes = new Uint8Array(await response.arrayBuffer())
        if (createHash('sha256').update(bytes).digest('hex') !== digest)
          throw new Error(`Unexpected content for ${path}. Check published-media.json`)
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
