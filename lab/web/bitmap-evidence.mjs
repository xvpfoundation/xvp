import assert from 'node:assert/strict'

// Require a separate image, timing and clearing observation for each decoder.
// The reference runner also verifies the codec names through host FFprobe.
export const subtitleCodecs = ['hdmv_pgs_subtitle', 'dvd_subtitle', 'dvb_subtitle']
export function verifyBitmapEvidence(rows) {
  assert.ok(Array.isArray(rows))
  assert.deepEqual(
    rows.map((r) => r.codec),
    subtitleCodecs,
  )
  for (const row of rows) {
    assert.equal(row.width, 120)
    assert.equal(row.height, 32)
    assert.ok(Number.isFinite(row.time) && Math.abs(row.time - 1.45) < 0.05)
    assert.ok(Number.isFinite(row.clearedAt) && row.clearedAt >= 2.2 && row.clearedAt < 3)
    assert.equal(row.cleared, true)
    assert.ok(
      Array.isArray(row.samples) &&
        row.samples.length === 12 &&
        row.samples.every((b) => Number.isInteger(b) && b >= 0 && b <= 255),
    )
    const [r, g, b, a, , , , gap, red, green, blue, opacity] = row.samples
    assert.ok(
      r > 240 &&
        g > 240 &&
        b > 240 &&
        a === 255 &&
        gap === 0 &&
        red > 230 &&
        green < 25 &&
        blue < 25 &&
        opacity === 255,
      'Incorrect subtitle pixels for ' + row.codec,
    )
  }
}
