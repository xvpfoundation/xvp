// The Swift compiler describes the module for each platform, as it does for DocC.
import { execFile } from 'node:child_process'
import { existsSync, globSync, mkdirSync, readFileSync, rmSync } from 'node:fs'
import { promisify } from 'node:util'

const run = promisify(execFile)
const platforms = [
  ['iOS', 'iphoneos', 'arm64-apple-ios18.0'],
  ['macOS', 'macosx', 'arm64-apple-macos15.0'],
  ['tvOS', 'appletvos', 'arm64-apple-tvos18.0'],
]
const kinds = {
  'swift.struct': 'struct',
  'swift.enum': 'enum',
  'swift.enum.case': 'case',
  'swift.class': 'class',
  'swift.protocol': 'protocol',
  'swift.typealias': 'typealias',
  'swift.init': 'constructor',
  'swift.property': 'property',
  'swift.type.property': 'static property',
  'swift.method': 'function',
  'swift.type.method': 'static function',
  'swift.func': 'function',
  'swift.func.op': 'operator',
  'swift.subscript': 'subscript',
  'swift.var': 'property',
}

async function graphs([name, sdk, target]) {
  const out = `target/reference/${name}`
  rmSync(out, { recursive: true, force: true })
  mkdirSync(out, { recursive: true })
  const { stdout } = await run('xcrun', ['--sdk', sdk, '--show-sdk-path'])
  const place = ['-target', target, '-sdk', stdout.trim(), '-I', 'crates/xvp-apple/include']
  // The interface alone, so nobody has to build the engine for this.
  await run(
    'xcrun',
    [
      '--sdk',
      sdk,
      'swiftc',
      '-module-name',
      'XVP',
      '-parse-as-library',
      '-swift-version',
      '6',
    ].concat(
      ['-emit-module', '-emit-module-path', `${out}/XVP.swiftmodule`, ...place],
      ['-Xfrontend', '-experimental-skip-all-function-bodies'],
      globSync('packages/xvp-apple/Sources/XVP/**/*.swift').sort(),
    ),
    { maxBuffer: 1 << 28 },
  )
  await run(
    'xcrun',
    ['swift-symbolgraph-extract', '-module-name', 'XVP', ...place, '-I', out].concat([
      '-minimum-access-level',
      'public',
      '-output-dir',
      out,
    ]),
    { maxBuffer: 1 << 28 },
  )
  return ['XVP', 'XVP@SwiftUICore', 'XVP@SwiftUI']
    .map((file) => `${out}/${file}.symbols.json`)
    .filter((file) => existsSync(file))
    .map((file) => JSON.parse(readFileSync(file)))
}

export async function apple() {
  const found = new Map()
  const parents = new Map()
  const bases = new Map()
  for (const [at, all] of (await Promise.all(platforms.map(graphs))).entries())
    for (const { symbols, relationships } of all) {
      for (const { kind, source, target, targetFallback } of relationships) {
        if (kind === 'memberOf') parents.set(source, target)
        else if (/^(conformsTo|inheritsFrom)$/.test(kind) && targetFallback) {
          if (!bases.has(source)) bases.set(source, new Set())
          bases.get(source).add(targetFallback.split('.').at(-1))
        }
      }
      for (const symbol of symbols) {
        const { precise } = symbol.identifier
        // The rest comes from protocols of Swift and SwiftUI. A class that Objective-C can see starts with c:.
        if (
          !/^s:3XVP|^s:7SwiftUI4ViewP3XVPE|^c:@M@XVP@/.test(precise) ||
          !symbol.declarationFragments
        )
          continue
        const known = found.get(precise)
        if (known) known.platforms.push(platforms[at][0])
        else found.set(precise, { ...symbol, platforms: [platforms[at][0]] })
      }
    }
  const all = [...found.values()].filter(
    ({ names, docComment }) =>
      docComment ||
      !/^(==\(_:_:\)|hash\(into:\)|hashValue|encode\(to:\)|init\(from:\)|description|id)$/.test(
        names.title,
      ),
  )
  const paths = new Map()
  for (const symbol of all) {
    const path = symbol.pathComponents.join('.')
    if (!paths.has(path)) paths.set(path, [])
    paths.get(path).push(symbol)
  }
  // Overloads have the same path, so they get a number, in the order of their declarations.
  const ids = new Map()
  for (const [path, same] of paths) {
    same.sort((a, b) => (text(a) < text(b) ? -1 : 1))
    for (const [at, symbol] of same.entries())
      ids.set(symbol.identifier.precise, at ? `${path}-${at + 1}` : path)
  }
  const named = new Set(ids.values())
  const byPath = (a, b) => (ids.get(a.identifier.precise) < ids.get(b.identifier.precise) ? -1 : 1)
  return all.sort(byPath).map((symbol) => {
    const path = symbol.pathComponents
    const parent = path.slice(0, -1).join('.')
    return {
      id: ids.get(symbol.identifier.precise),
      parent:
        parent === 'View'
          ? null
          : (ids.get(parents.get(symbol.identifier.precise)) ?? (parent || null)),
      name: symbol.names.title.split('.').at(-1),
      kind: kinds[symbol.kind.identifier] ?? fail(symbol.kind.identifier),
      module: 'XVP',
      platforms: symbol.platforms.length === platforms.length ? null : symbol.platforms,
      conforms: conformances(bases.get(symbol.identifier.precise)),
      extends: parent === 'View' ? 'View' : null,
      declaration: symbol.declarationFragments.map(({ spelling, preciseIdentifier }) => [
        spelling,
        ids.get(preciseIdentifier),
      ]),
      deprecated: symbol.availability?.find(
        ({ isUnconditionallyDeprecated }) => isUnconditionallyDeprecated,
      )?.message,
      ...documentation(symbol, named),
    }
  })
}

/** Without what the compiler adds to nearly every type. */
function conformances(names) {
  const all = [...(names ?? [])].filter(
    (name) => !/^(Copyable|Escapable|SendableMetatype|BitwiseCopyable)$/.test(name),
  )
  return all.length ? all.sort() : null
}

const text = ({ declarationFragments }) =>
  declarationFragments.map(({ spelling }) => spelling).join('')
const fail = (kind) => {
  throw new Error('Unknown kind of symbol: ' + kind)
}

/** Takes parameters, results and errors out of the comment, as Xcode does. */
function documentation({ docComment, pathComponents }, named) {
  // An inherited comment belongs to a type of somebody else.
  if (!docComment || (docComment.module && docComment.module !== 'XVP')) return {}
  const body = []
  const params = []
  let returns
  let throws
  let add = (line) => body.push(line)
  let inList = false
  for (const { text: line } of docComment.lines) {
    const field = /^- (Parameters?|Returns|Throws)\b\s*([^:]*):\s*(.*)$/.exec(line)
    const item = inList && /^\s+- ([^:]+):\s*(.*)$/.exec(line)
    if (field) {
      const [, what, name, rest] = field
      inList = what === 'Parameters'
      if (what === 'Parameter') add = parameter(name.trim(), rest)
      else if (what === 'Returns') add = (more) => (returns = `${returns} ${more.trim()}`.trim())
      else if (what === 'Throws') add = (more) => (throws = `${throws} ${more.trim()}`.trim())
      if (what === 'Returns') returns = rest
      if (what === 'Throws') throws = rest
    } else if (item) add = parameter(item[1].trim(), item[2])
    else if (!line.trim() && add.length && body.length && (params.length || returns || throws))
      add = (more) => body.push(more)
    else add(line)
  }
  function parameter(name, rest) {
    const one = { name, text: rest }
    params.push(one)
    return (more) => (one.text = `${one.text} ${more.trim()}`.trim())
  }
  const links = (md) =>
    md?.replace(/``([^`]+)``/g, (_, name) => {
      const path = name.replaceAll('/', '.')
      for (let up = pathComponents.length; up >= 0; up--) {
        const id = [...pathComponents.slice(0, up), path].join('.')
        if (named.has(id)) return `[\`${name.split('/').at(-1)}\`](ref:${id})`
      }
      return `\`${name}\``
    })
  return {
    text: links(body.join('\n').trim()),
    params: params.length ? params.map((one) => ({ ...one, text: links(one.text) })) : null,
    returns: links(returns),
    throws: throws ? [{ name: null, text: links(throws) }] : null,
  }
}
