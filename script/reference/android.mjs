// The Kotlin compiler reads the modules through Dokka: packages/xvp-android/reference.
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'

const modules = ['core', 'ui', 'session', 'downloads', 'media3', 'test']
const short = (id) => id?.replace(/\/PointingToDeclaration\/.*$/s, '')

export function android() {
  execFileSync(
    'gradle',
    ['-q', '-p', 'packages/xvp-android', ...modules.map((name) => `:${name}:reference`)],
    { stdio: ['ignore', 'ignore', 'inherit'] },
  )
  return modules.flatMap((name) => {
    const symbols = JSON.parse(
      readFileSync(`packages/xvp-android/${name}/build/reference/reference.json`),
    )
    const enums = new Set(symbols.filter(({ kind }) => kind === 'enum').map(({ id }) => id))
    const links = (text) =>
      text.replace(/\(ref:([^\s]+?)\/PointingTo(\w+)(?:\(\d+\))?\/[^)]*\)/g, (_, id, what) =>
        what === 'Declaration' ? `(ref:${id})` : `(ref:)`,
      )
    return symbols
      .filter(({ name: own, text, parent }) => {
        // The compiler writes these by itself.
        if (enums.has(parent) && /^(values|valueOf|entries)$/.test(own)) return false
        return text || !/^(equals|hashCode|toString|copy|component\d+)$/.test(own)
      })
      .map((symbol) => ({
        ...symbol,
        id: short(symbol.id),
        parent: short(symbol.parent),
        module: name === 'core' ? 'xvp-android' : `xvp-android-${name}`,
        declaration: declaration(symbol),
        text: links(symbol.text),
        returns: symbol.returns && links(symbol.returns),
        params: symbol.params?.map(({ name: own, text }) => ({ name: own, text: links(text) })),
        throws: symbol.throws?.map(({ name: own, text }) => ({ name: own, text: links(text) })),
      }))
  })
}

function declaration({ kind, declaration: parts }) {
  // Every enum is an Enum of itself.
  const end = kind === 'enum' ? parts.findIndex(([text]) => text === ' : ') : -1
  return (end < 0 ? parts : parts.slice(0, end)).map(([text, id]) => [text, short(id)])
}
