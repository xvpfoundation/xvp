// Writes songs with covers, one of them damaged, for the Swift tests, which find them by
// XVP_ARTWORK.
import { createHash } from 'node:crypto'
import { mkdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { artworkFixture } from '../../packages/xvp-web/tests/test-artwork.mjs'

const root = process.argv[2] ?? '.lab/ios-artwork'
mkdirSync(root, { recursive: true })
function save(name, bytes) {
  writeFileSync(join(root, name), bytes)
  console.log(name, createHash('sha256').update(bytes).digest('hex'))
}

for (const [codec, name] of [
  ['copy', 'jpeg'],
  ['png', 'png'],
]) {
  const { song, art } = artworkFixture(codec)
  save(name + '.mp3', song)
  save('cover.' + name, art)
  if (name === 'png') {
    // Change the claimed width inside the attached packet, leaving the MP3 intact.
    const offset = song.indexOf(art)
    if (offset < 0 || song.readUInt32BE(offset + 16) !== 480) throw Error('Missing cover')
    song.writeUInt32BE(5000, offset + 16)
    save('bad.mp3', song)
  }
}
