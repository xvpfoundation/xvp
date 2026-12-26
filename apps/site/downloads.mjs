// How much code each kind of file needs, from src/downloads.csv. See bench/README.md.
import assert from 'node:assert/strict'

/** Files that need the same code become one row. */
export function downloadGroups(rows) {
  const groups = [...Map.groupBy(rows, ({ player, parts }) => `${player} ${parts}`).values()].map(
    (own) => {
      const [{ player, gzip, code, parts }] = own
      assert.ok(own.every((row) => row.gzip === gzip && row.code === code))
      return {
        player,
        files: own.map(({ container, video, audio }) => `${container} with ${video} and ${audio}`),
        gzip: Number(gzip),
        code: Number(code),
        parts: parts.split(' ').filter(Boolean),
      }
    },
  )
  // XVP first, and the smallest download first.
  return groups.toSorted((a, b) => (b.player === 'XVP') - (a.player === 'XVP') || a.gzip - b.gzip)
}
