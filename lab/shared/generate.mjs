// Generates the media of the lab with FFmpeg, once for each version of its sources.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

const sample = resolve('samples/night-signal.mp4')
export function corpus() {
  const version = execFileSync('ffmpeg', ['-version'])
  const key = createHash('sha256')
    .update(version)
    .update(readFileSync(sample))
    .update(readFileSync(new URL(import.meta.url)))
    .update(readFileSync('crates/xvp-lab/src/fixtures.rs'))
    .update(readFileSync('crates/xvp-lab/src/matrix.rs'))
    .update(readFileSync('crates/xvp-lab/src/probe.rs'))
    .digest('hex')
    .slice(0, 16)
  const dir = resolve('.lab', key)
  const index = join(dir, 'index.json')
  if (!existsSync(index)) {
    mkdirSync('.lab', { recursive: true })
    const temp = mkdtempSync(resolve('.lab', 'build-'))
    try {
      console.log('Generating and inspecting XVP fixtures…')
      const output = join(temp, 'corpus')
      execFileSync('sh', ['script/lab.sh', 'generate', output], { stdio: 'inherit' })
      const catalogue = join(output, 'fixtures.json')
      const fixtures = JSON.parse(readFileSync(catalogue, 'utf8'))
      rmSync(catalogue)
      writeFileSync(
        join(output, 'index.json'),
        JSON.stringify({ key, ffmpeg: version.toString().split('\n')[0], ...fixtures }, null, 2),
      )
      try {
        renameSync(output, dir)
      } catch (error) {
        // A lab and a package test may finish the same cold build together.
        if (!['EEXIST', 'ENOTEMPTY'].includes(error.code) || !existsSync(index)) throw error
      }
    } finally {
      rmSync(temp, { recursive: true, force: true })
    }
  }
  return { dir, ...JSON.parse(readFileSync(index, 'utf8')) }
}
if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { dir, cases } = corpus()
  console.log(cases.length, 'fixtures in', dir)
}
