import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'

// Use the existing Playwright test dependency locally. No font files or
// generated Matroska files are shipped in the SDK.
export function styledFixture() {
  const require = createRequire(import.meta.url)
  const dir = join(dirname(require.resolve('playwright-core/package.json')), 'lib/vite/traceViewer')
  const file = readdirSync(dir).find((s) => /^codicon[.].*[.]ttf$/.test(s))
  if (!file) throw Error('Playwright test font unavailable')
  const font = readFileSync(join(dir, file))
  const cwd = mkdtempSync(join(tmpdir(), 'xvp-styles-'))
  try {
    const script = readFileSync('testdata/Styled.ass', 'utf8')
      .replace('Helvetica', 'codicon')
      .replace('Yellow', '\uea60')
    writeFileSync(join(cwd, 'style.ass'), script)
    writeFileSync(join(cwd, 'face.ttf'), font)
    execFileSync(
      'ffmpeg',
      [
        '-v',
        'error',
        '-f',
        'lavfi',
        '-i',
        'color=black:s=640x360:d=5:r=24',
        '-i',
        'style.ass',
        '-c:v',
        'libx264',
        '-preset',
        'ultrafast',
        '-g',
        '24',
        '-c:s',
        'copy',
        '-attach',
        'face.ttf',
        '-metadata:s:t',
        'mimetype=application/x-truetype-font',
        'style.mkv',
      ],
      { cwd },
    )
    return { bytes: readFileSync(join(cwd, 'style.mkv')), font }
  } finally {
    rmSync(cwd, { recursive: true, force: true })
  }
}

export async function checkAss(page) {
  const fixture = styledFixture()
  const offset = fixture.bytes.indexOf(fixture.font)
  if (offset < 0) throw Error('Missing font')
  await page.evaluate(
    async ({ file, at }) => {
      const p = window.player
      const bytes = Uint8Array.from(atob(file), (c) => c.charCodeAt(0))
      window.styledFile = new Blob([bytes])
      bytes.fill(255, at, at + 12)
      window.badFace = new Blob([bytes])
      window.faces = () =>
        Array.from(document.fonts).filter((f) => f.family.includes('XvpSubtitle'))
      await p.open(window.styledFile, { protocol: 'file' })
      p.subtitles.select(p.subtitles.list[0].index)
    },
    { file: fixture.bytes.toString('base64'), at: offset },
  )
  const visible = () =>
    page.waitForFunction(() => window.player.playback.activeCues.length === 2, null, {
      timeout: 5000,
    })
  await visible()
  await page.evaluate(() => {
    const p = window.player
    if (window.faces().length || p.playback.activeCues.some((c) => c.appearance))
      throw Error('Styled captions require opt-in')
    p.subtitles.setStyle({ authored: true, embeddedFonts: true })
  })
  await page.waitForFunction(
    () => window.player.playback.activeCues.some((c) => c.appearance?.embedded),
    null,
    { timeout: 5000 },
  )
  await page.evaluate(() => {
    const p = window.player
    const cue = p.playback.activeCues.find((c) => c.text === '\uea60')
    if (
      !cue ||
      cue.x !== 0.5 ||
      Math.abs(cue.y - 40 / 360) > 0.001 ||
      cue.anchorY !== 0 ||
      cue.appearance.family !== 'codicon' ||
      cue.appearance.color !== '#ffff00ff' ||
      cue.appearance.outline?.color !== '#000000ff' ||
      Math.abs(cue.appearance.outline.radius - 1.6 / 360) > 0.00001 ||
      cue.appearance.shadow?.color !== '#0000007f' ||
      Math.abs(cue.appearance.shadow.offset - 1 / 360) > 0.00001 ||
      !cue.appearance.bold
    )
      throw Error('ASS cue ' + JSON.stringify(cue))
    const span = [...document.querySelectorAll('[data-xvp-captions] span')].find(
      (el) => el.textContent === cue.text,
    )
    const style = getComputedStyle(span),
      face = window.faces()[0]
    if (
      !face ||
      window.faces().length !== 1 ||
      face.status !== 'loaded' ||
      !style.fontFamily.includes(face.family) ||
      style.color !== 'rgb(255, 255, 0)' ||
      Math.abs(parseFloat(style.fontSize) - 18) > 0.3
    )
      throw Error('ASS paint ' + [face?.status, style.fontFamily, style.color, style.fontSize])
    if (
      style.backgroundColor !== 'rgba(0, 0, 0, 0)' ||
      Math.abs(parseFloat(style.webkitTextStrokeWidth) - 2.4) > 0.01
    )
      throw Error('ASS outline ' + [style.backgroundColor, style.webkitTextStrokeWidth])
    p.subtitles.setStyle({ authored: true, embeddedFonts: true, background: 'navy' })
    if (getComputedStyle(span).backgroundColor !== 'rgb(0, 0, 128)')
      throw Error('Explicit caption background lost')
    p.subtitles.setStyle({ authored: true, embeddedFonts: true })
    const canvas = document.createElement('canvas')
    canvas.width = 96
    canvas.height = 96
    const ctx = canvas.getContext('2d')
    const draw = (font) => {
      ctx.clearRect(0, 0, 96, 96)
      ctx.font = '48px ' + font
      ctx.fillText(cue.text, 8, 64)
      const pixels = ctx.getImageData(0, 0, 96, 96).data
      if (!pixels.some((b) => b)) throw Error('No glyph pixels')
      return canvas.toDataURL()
    }
    if (draw(style.fontFamily) === draw('sans-serif'))
      throw Error('Fallback glyph instead of attachment')
    p.seek(2)
  })
  await page.waitForFunction(
    () =>
      window.player.playback.currentTime > 1.95 &&
      window.player.playback.activeCues.some((c) => c.appearance?.embedded),
    null,
    { timeout: 5000 },
  )
  await page.click('#play')
  await page.waitForFunction(() => window.player.playback.currentTime > 2.3, null, {
    timeout: 5000,
  })
  await page.evaluate(() => {
    const p = window.player
    p.pause()
    if (window.faces().length !== 1 || !p.playback.activeCues.some((c) => c.appearance?.embedded))
      throw Error('Font lost on seek or play')
    p.subtitles.setStyle({ authored: true })
  })
  await visible()
  await page.evaluate(async () => {
    const p = window.player
    if (window.faces().length || p.playback.activeCues.some((c) => c.appearance?.embedded))
      throw Error(
        'Font survived opt-out ' +
          [window.faces().length, p.playback.activeCues[0]?.appearance?.embedded],
      )
    p.subtitles.select(null)
    p.subtitles.load(
      '[Script Info]\nPlayResY: 360\n[V4 Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, Bold, Alignment\nStyle: Main,Missing,24,255,-1,6\n[Events]\nDialogue: Marked=0,0:00:00.00,0:00:04.50,Main,,0,0,0,,Classic',
    )
  })
  await page.waitForFunction(() => window.player.playback.activeCues[0]?.text === 'Classic', null, {
    timeout: 5000,
  })
  await page.evaluate(async () => {
    const p = window.player
    const cue = p.playback.activeCues[0]
    if (
      cue.appearance?.color !== '#ff0000ff' ||
      !cue.appearance.bold ||
      cue.anchorY !== 0 ||
      cue.anchorX !== 0.5
    )
      throw Error('SSA style')
    p.subtitles.setStyle({ authored: true, embeddedFonts: true })
    await p.open(window.badFace, { protocol: 'file' })
    p.subtitles.select(p.subtitles.list[0].index)
  })
  await visible()
  await page.evaluate(async () => {
    const p = window.player
    if (
      window.faces().length ||
      p.playback.subtitleError ||
      !p.playback.activeCues.every((c) => c.appearance && !c.appearance.embedded)
    )
      throw Error('Invalid font fallback')
    await p.open(window.styledFile, { protocol: 'file' })
    p.subtitles.select(p.subtitles.list[0].index)
    p.subtitles.select(null)
    await p.shutdown()
    if (window.faces().length) throw Error('Leaked font')
  })
  console.log(
    'Passed static ASS and SSA, font opt-in, glyphs, seek, playback, fallback and teardown',
  )
}
