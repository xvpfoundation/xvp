// The people behind XVP. Names come from the git history when the site is built,
// so nobody has to keep a list. `known` adds what git does not say, and people
// who helped without a commit: give them a name and what they did.
import { execFileSync } from 'node:child_process'

export const lead = {
  name: 'Omar Albeik',
  role: 'Leads XVP',
  url: 'https://omaralbeik.com/',
  image: '/about/omar-albeik.webp',
  about:
    'Software engineer and founder of Harf Labs. Open source work includes SwiftVLC, a video playback library for Apple platforms.',
}
const known = [lead]

const git = (...args) => {
  try {
    return execFileSync('git', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] })
  } catch {
    return ''
  }
}

// The page lists people, so it leaves out the bots that sign commits.
const bot = (name) => /\[bot\]/.test(name)

/** Everyone with work in XVP, in the order of the alphabet. A .mailmap joins two names of one person. */
export function contributors() {
  const authors = git('shortlog', '-sne', '--all').matchAll(/^\s*\d+\t(.+) <(.*)>$/gm)
  const partners = git(
    'log',
    '--all',
    '--format=%(trailers:key=Co-authored-by,valueonly,unfold)',
  ).matchAll(/^(.+) <(.*)>$/gm)
  const names = new Map(known.map((person) => [person.name, person]))
  for (const [, name] of [...authors, ...partners])
    if (!bot(name) && !names.has(name)) names.set(name, { name })
  // A shallow clone knows only the last commits, and so only the last people.
  if (git('rev-parse', '--is-shallow-repository').trim() !== 'false')
    console.warn('Contributors: the git history is not complete, so people can be missing.')
  return [...names.values()].toSorted((a, b) => a.name.localeCompare(b.name, 'en'))
}

/** Who pays for the work. An entry without an image shows its name in type. */
export const sponsors = [
  {
    name: 'Harf Labs',
    url: 'https://harflabs.com/',
    image: '/about/harf-labs.svg',
    about: 'An independent research and product lab in Amsterdam.',
    // Said wherever the sponsor is named.
    tie: 'Harf Labs was founded by Omar Albeik, who also leads XVP.',
  },
]
