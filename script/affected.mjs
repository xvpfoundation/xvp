// Which areas a change affects. `cargo xtask check` and CI both ask here.
//   node script/affected.mjs [base]    areas that differ from base, by default the main branch
//   node script/affected.mjs --ci base the same as outputs of a GitHub Actions step
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { appendFileSync, existsSync, readdirSync, readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

export const areas = ['core', 'web', 'apple', 'android', 'lab', 'site']

// The first match decides. A path that nothing matches affects everything.
const rules = [
  // The site publishes these as pages.
  [/^apps\/site\/content\/|^lab\/compare\/METHOD\.md$|^skills\//, ['site']],
  [/\.md$|^docs\/|^LICENSE$|^\.gitignore$/, []],
  [/^\.github\/(?!workflows\/check\.yml$)/, []],
  [/^script\/(install-)?coverage\.(sh|txt)$/, ['core']],
  // The texts for what is in the add-on with FFmpeg.
  [/^LICENSES\//, ['android']],
  [/^lab\/apple\//, ['apple', 'lab']],
  [/^lab\/android\//, ['android', 'lab']],
  // The site reports with the tools of the comparison.
  [/^lab\/compare\/(report|plan|trouble)\.mjs$/, ['lab', 'site']],
  // The browser tests of the web SDK import these, and what these import.
  [
    /^lab\/(web\/(browsers|probe)|shared\/(generate|streams|server|codec-matrix|role-fixtures))\.mjs$/,
    ['web', 'lab'],
  ],
  [/^lab\/|^crates\/xvp-lab\//, ['lab']],
  // The site offers the icons of the native players.
  [/^apps\/(ios|tvos)\/Brand\.xcassets\/|^apps\/macos\/XVP\.icns$/, ['apple', 'site']],
  [/^apps\/android\/src\/main\/res\//, ['android', 'site']],
  [
    /^Package\.swift$|^(crates|packages)\/xvp-apple\/|^apps\/(ios|macos|tvos)\/|^script\/.*(apple|ios)/,
    ['apple'],
  ],
  [/^(crates|packages)\/xvp-android|^apps\/android\//, ['android']],
  // The reference on the website comes from the code of the SDKs.
  [/^script\/reference\/web\.mjs$|^apps\/site\/reference\/web\//, ['web', 'site']],
  [/^script\/reference\/apple\.mjs$|^apps\/site\/reference\/apple\//, ['apple', 'site']],
  [/^script\/reference\/android\.mjs$|^apps\/site\/reference\/android\//, ['android', 'site']],
  [/^script\/reference\//, ['web', 'apple', 'android', 'site']],
  // The site plays with the web SDK, and the lab drives the player around it.
  [/^(crates|packages)\/xvp-web|^script\/.*web/, ['web', 'lab', 'site']],
  [/^apps\/web\//, ['web', 'lab']],
  [/^(package(-lock)?|tsconfig)\.json$|^playwright\.config/, ['web', 'lab', 'site']],
  [/^apps\/xvp-app\//, ['web']],
  // The players and the lab use the font of the site.
  [/^apps\/site\/src\/fonts\/mona-sans\.woff2$/, ['web', 'lab', 'site']],
  [/^apps\/site\/|^brand\//, ['site']],
  [/^samples\//, ['web', 'apple', 'android', 'lab', 'site']],
]
// Rust tests read the codec scripts, and a change to how they run should try all of them.
const everyCrate =
  /^(testdata|\.cargo)\/|^Cargo\.|^rust-toolchain|^codecs\/configure\.sh$|^script\/(build-codecs\.sh|(install-)?coverage\.(sh|txt))$|^\.github\/workflows\/check\.yml$/
// The tests of xtask compare what these say about versions and tools.
const xtask =
  /^xtask\/|^(packages\/xvp-apple\/)?Package\.swift$|^docs\/development\.md$|\/LibraryPlugin\.kt$|^apps\/android\/build\.gradle\.kts$/
// Crates whose tests read files of a crate that they do not depend on.
const readers = [
  [/^crates\/xvp-core\/tests\//, ['xvp-picture', 'xvp-sound']],
  [/^xtask\/src\//, ['xvp-android']],
]

export function affected(paths) {
  const found = new Set()
  for (const path of paths) {
    const rule = rules.find(([pattern]) => pattern.test(path))
    for (const area of rule ? rule[1] : areas) found.add(area)
  }
  return areas.filter((area) => found.has(area))
}

/** The crate that a file belongs to, '*' if it matters to all of them, or nothing. */
function crate(path) {
  if (everyCrate.test(path)) return '*'
  if (xtask.test(path)) return 'xtask'
  if (path.endsWith('.md')) return undefined
  return path.match(/^crates\/([^/]+)\//)?.[1] ?? (path.endsWith('.rs') ? '*' : undefined)
}

/** What cargo has to test: the crates of these files and those that build on them. */
export function crates(paths) {
  const found = new Set(paths.map(crate).filter(Boolean))
  for (const [pattern, names] of readers)
    if (paths.some((path) => pattern.test(path))) for (const name of names) found.add(name)
  const all = readdirSync('crates').filter((name) => existsSync(`crates/${name}/Cargo.toml`))
  // A crate that was removed or renamed can be missing anywhere.
  if ([...found].some((name) => name !== 'xtask' && !all.includes(name))) return ['--workspace']
  const needs = new Map(
    all.map((name) => {
      const manifest = readFileSync(`crates/${name}/Cargo.toml`, 'utf8')
      return [name, Array.from(manifest.matchAll(/path = "\.\.\/([^"/]+)"/g), ([, on]) => on)]
    }),
  )
  // A set also visits what is added on the way.
  for (const name of found) for (const [user, on] of needs) if (on.includes(name)) found.add(user)
  if (found.size > all.length) return ['--workspace']
  return [...found].toSorted().flatMap((name) => ['-p', name])
}

/** A digest of the committed files that matter to a test. The same digest gives the same result. */
function digest(matters, words) {
  const tree = execFileSync('git', ['ls-tree', '-r', '-z', 'HEAD'], {
    encoding: 'utf8',
    maxBuffer: 1 << 26,
  })
  const files = tree.split('\0').filter((line) => line && matters(line.split('\t')[1]))
  return createHash('sha256')
    .update([...words, ...files].join('\0'))
    .digest('hex')
}

function changed(base) {
  const git = (...args) =>
    execFileSync('git', args, { encoding: 'utf8' }).split('\0').filter(Boolean)
  const from = execFileSync('git', ['merge-base', base, 'HEAD'], { encoding: 'utf8' }).trim()
  return [
    // Without renames, a moved file counts at both of its places.
    ...git('diff', '--name-only', '--no-renames', '-z', from),
    ...git('ls-files', '--others', '--exclude-standard', '-z'),
  ]
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const ci = process.argv[2] === '--ci'
  const base = process.argv[ci ? 3 : 2]
  // A new branch, a rewritten one and a start by hand have no earlier commit to compare with.
  let paths
  try {
    if (ci && !base) throw new Error('Nothing to compare with')
    paths = changed(base || 'origin/main')
  } catch (error) {
    if (!ci) throw error
    paths = ['unknown']
  }
  const found = affected(paths)
  console.log(found.join(' '))
  if (ci) {
    const rust = paths.includes('unknown') ? ['--workspace'] : crates(paths)
    const web = (path) => affected([path]).includes('web')
    const outputs = {
      crates: rust.join(' '),
      'rust-files': digest(crate, rust),
      web: found.includes('web'),
      'web-files': digest(web, []),
      tools: found.some((area) => ['lab', 'apple', 'android'].includes(area)),
    }
    const lines = Object.entries(outputs).map(([name, value]) => `${name}=${value}\n`)
    appendFileSync(process.env.GITHUB_OUTPUT, lines.join(''))
  }
}
