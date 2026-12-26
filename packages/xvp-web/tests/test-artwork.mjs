import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { corpus } from '../../../lab/shared/generate.mjs'

export function artworkFixture(codec = 'copy') {
  const root = mkdtempSync(join(tmpdir(), 'xvp-art-'))
  try {
    const path = join(root, 'song.mp3')
    execFileSync('ffmpeg', [
      '-v',
      'error',
      '-i',
      join(corpus().dir, 'audio-cover.mp3'),
      '-map',
      '0',
      '-c:a',
      'copy',
      '-c:v',
      codec,
      '-metadata',
      'title=أغنية <i>signal</i>',
      '-metadata',
      'artist=Élodie',
      '-metadata',
      'album=Sea & Sky',
      '-metadata',
      'track=3/9',
      '-metadata',
      'comment=unlisted',
      '-metadata',
      'location=private',
      '-metadata',
      'composer=' + 'x'.repeat(4096),
      '-disposition:v',
      'attached_pic',
      path,
    ])
    return {
      song: readFileSync(path),
      art: execFileSync('ffmpeg', [
        '-v',
        'error',
        '-i',
        path,
        '-map',
        '0:v',
        '-c',
        'copy',
        '-f',
        'image2pipe',
        '-',
      ]),
    }
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
}

export async function checkArtwork(page, base) {
  for (const [codec, mime] of [
    ['copy', 'image/jpeg'],
    ['png', 'image/png'],
  ]) {
    const { song, art } = artworkFixture(codec)
    await page.evaluate(
      async ({ data, expected, type }) => {
        const p = window.player
        p.volume = 0
        const bytes = Uint8Array.from(atob(data), (c) => c.charCodeAt(0))
        const file = new File([bytes], 'audio.mp3', { type: 'audio/mpeg' })
        const info = await p.probe(file)
        const tags = info.tags
        if (!info.audioOnly || info.video?.length || info.artwork?.type !== type)
          throw Error('Missing cover or unexpected video')
        if (
          tags?.title !== 'أغنية <i>signal</i>' ||
          tags?.artist !== 'Élodie' ||
          tags?.album !== 'Sea & Sky' ||
          tags?.track !== '3/9' ||
          tags?.composer !== 'x'.repeat(512) ||
          'location' in tags ||
          'comment' in tags
        )
          throw Error(
            'Unexpected descriptive fields ' +
              Object.keys(tags ?? {}).join(',') +
              ' ' +
              tags?.composer?.length,
          )
        const actual = new Uint8Array(await info.artwork.arrayBuffer())
        const raw = atob(expected)
        if (actual.length !== raw.length || actual.some((v, i) => v !== raw.charCodeAt(i)))
          throw Error('Artwork bytes changed')
        const bitmap = await createImageBitmap(info.artwork)
        try {
          if (bitmap.width !== 480 || bitmap.height !== 270) throw Error('Wrong image size')
        } finally {
          bitmap.close()
        }
        await p.open(file, { protocol: 'file' })
        if (!p.playback.audioOnly || p.tracks.list.some((t) => t.kind === 'video'))
          throw Error('Unexpected video track')
      },
      { data: song.toString('base64'), expected: art.toString('base64'), type: mime },
    )
    await page.click('#play')
    await page.waitForFunction(
      () => window.player.playback.state === 'playing' && window.player.playback.currentTime > 0.3,
      null,
      { timeout: 5000 },
    )
    await page.evaluate(async (url) => {
      const p = window.player
      p.pause()
      const info = await p.probe(url)
      if (info.artwork || info.tags?.title === 'أغنية <i>signal</i>') throw Error('Stale cover')
    }, base + '/stamped-raw.mp4')
  }
  await page.evaluate(async () => {
    if ((await window.player.shutdown()).forcedWorkers) throw Error('Artwork worker teardown')
  })
  console.log('Passed exact JPEG and PNG bytes, bounded Unicode tags, audio playback and teardown')
}
