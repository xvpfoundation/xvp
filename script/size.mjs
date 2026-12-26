// How many lines the commits of a change add, without what tools write. CI refuses more from a fork.
//   node script/size.mjs [base]    compares with base, by default the main branch
import { execFileSync } from 'node:child_process'
import { pathToFileURL } from 'node:url'

export const limit = 400

// Nobody reads these line by line: lock files, test clips, the reference and the recorded APIs.
const recorded =
  /(^|\/)(package-lock\.json|Cargo\.lock)$|^testdata\/|^apps\/site\/reference\/|^packages\/xvp-android\/\w+\/api\/|(^|\/)public-api[^/]*\.txt$/

/** The files of `git diff --numstat -z` that count, with the most added lines first. */
export function counted(numstat) {
  const fields = numstat.split('\0')
  const files = []
  for (let at = 0; at < fields.length && fields[at]; at++) {
    const [lines, , name] = fields[at].split('\t')
    // A moved file has no name here. Its old one and its new one follow.
    const path = name || fields[(at += 2)]
    // A binary file has a dash instead of a number.
    const added = Number(lines) || 0
    if (added && !recorded.test(path)) files.push({ path, added })
  }
  return files.toSorted((a, b) => b.added - a.added)
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const base = process.argv[2] ?? 'origin/main'
  const files = counted(
    execFileSync('git', ['diff', '--numstat', '-z', '-M', `${base}...HEAD`], { encoding: 'utf8' }),
  )
  const added = files.reduce((sum, file) => sum + file.added, 0)
  console.log(`Adds ${added} lines. The limit is ${limit}.`)
  if (added > limit) {
    for (const file of files.slice(0, 10)) console.log(`${file.added}\t${file.path}`)
    console.log('Cut it into parts: CONTRIBUTING.md, "Keep it small".')
    process.exitCode = 1
  }
}
