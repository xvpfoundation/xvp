// Which areas a change affects. `cargo xtask check` and CI both ask here.
//   node script/affected.mjs [base]    areas that differ from base, by default the main branch
//   node script/affected.mjs --ci base the same as outputs of a GitHub Actions step
import { execFileSync } from 'node:child_process'
import { appendFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

export const areas = ['core', 'web', 'apple', 'android', 'lab', 'site']

// The first match decides. A path that nothing matches affects everything.
const rules = [
  // The site publishes these as pages.
  [/^apps\/site\/content\/|^lab\/compare\/METHOD\.md$/, ['site']],
  [/\.md$|^docs\/|^LICENSE$|^\.gitignore$/, []],
  [/^\.github\/(?!workflows\/check\.yml$)/, []],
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
// Rust tests read the codec scripts, and a change to the workflow should try all of it.
const rust =
  /^(crates|xtask|testdata|\.cargo)\/|^Cargo\.|^rust-toolchain|\.rs$|^codecs\/configure\.sh$|^script\/build-codecs\.sh$|^\.github\/workflows\/check\.yml$/

export function affected(paths) {
  const found = new Set()
  for (const path of paths) {
    const rule = rules.find(([pattern]) => pattern.test(path))
    for (const area of rule ? rule[1] : areas) found.add(area)
  }
  return areas.filter((area) => found.has(area))
}

/** Whether the Rust workspace needs its tests. */
export const needsRust = (paths) => paths.some((path) => rust.test(path) && !path.endsWith('.md'))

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
    const everything = paths.includes('unknown')
    const node = found.some((area) => area !== 'site')
    const lines = ['rust=' + (everything || needsRust(paths)), 'node=' + node]
    appendFileSync(process.env.GITHUB_OUTPUT, lines.join('\n') + '\n')
  }
}
