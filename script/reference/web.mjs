// The TypeScript compiler reads the declarations that the package ships.
import { execFileSync } from 'node:child_process'
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import ts from 'typescript'

const { SyntaxKind } = ts
const out = 'target/reference/web'

export function web() {
  rmSync(out, { recursive: true, force: true })
  mkdirSync(out, { recursive: true })
  execFileSync('node_modules/.bin/tsc', [
    '--project',
    'packages/xvp-web/tsconfig.json',
    '--declaration',
    '--emitDeclarationOnly',
    '--noEmit',
    'false',
    '--rootDir',
    'packages/xvp-web',
    '--outDir',
    out,
  ])
  // The same places as in the package. See pack() in xtask/src/package.rs.
  const place = (from, to) =>
    writeFileSync(
      `${out}/${to}`,
      readFileSync(`${out}/src/${from}`, 'utf8').replaceAll("'../sdk.js'", "'./index.js'"),
    )
  place('sdk.d.ts', 'index.d.ts')
  place('errors.d.ts', 'errors.d.ts')
  place('ui/player.d.ts', 'player.d.ts')
  place('ui/words.d.ts', 'words.d.ts')

  const entries = { 'xvp-web': `${out}/index.d.ts`, 'xvp-web/player': `${out}/player.d.ts` }
  const program = ts.createProgram(Object.values(entries), {
    target: ts.ScriptTarget.ESNext,
    module: ts.ModuleKind.ESNext,
    moduleResolution: ts.ModuleResolutionKind.Bundler,
    lib: ['lib.esnext.d.ts', 'lib.dom.d.ts', 'lib.dom.iterable.d.ts'],
    strict: true,
    types: [],
  })
  const wrong = ts.getPreEmitDiagnostics(program)
  if (wrong.length) throw new Error(ts.formatDiagnostics(wrong, ts.createCompilerHost({})))
  const checker = program.getTypeChecker()
  const real = (symbol) =>
    symbol && symbol.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(symbol) : symbol

  // Every exported name first, so that links can lead to later ones.
  const tops = new Map()
  for (const [module, file] of Object.entries(entries))
    for (const symbol of checker.getExportsOfModule(
      checker.getSymbolAtLocation(program.getSourceFile(file)),
    ))
      if (!tops.has(real(symbol))) tops.set(real(symbol), { module, name: symbol.name })

  const ids = new Map([...tops].map(([symbol, { name }]) => [symbol, name]))
  const members = (symbol) => {
    const nodes = symbol.declarations.filter(
      (node) => ts.isClassDeclaration(node) || ts.isInterfaceDeclaration(node) || isObject(node),
    )
    return nodes
      .flatMap((node) => (ts.isTypeAliasDeclaration(node) ? node.type.members : node.members))
      .filter(
        (node) =>
          !node.modifiers?.some(({ kind }) => kind === SyntaxKind.PrivateKeyword) &&
          !(node.name && ts.isPrivateIdentifier(node.name)),
      )
  }
  const isObject = (node) => ts.isTypeAliasDeclaration(node) && ts.isTypeLiteralNode(node.type)
  const label = (node, file) =>
    ts.isConstructorDeclaration(node)
      ? 'constructor'
      : node.name
        ? node.name.getText(file)
        : node.getText(file).split(']')[0] + ']'

  const symbols = []
  for (const [symbol, { module, name }] of tops) {
    const list = members(symbol)
    const counts = new Map()
    const own = list.map((node) => {
      const title = label(node, node.getSourceFile())
      const at = (counts.get(title) ?? 0) + 1
      counts.set(title, at)
      const id = `${name}.${title}` + (at > 1 ? `-${at}` : '')
      if (at === 1 && node.symbol) ids.set(node.symbol, id)
      return { node, title, id }
    })
    symbols.push({ symbol, module, name, own })
  }

  const describe = (node) => {
    const docs = ts.getJSDocCommentsAndTags(node).filter(ts.isJSDoc)
    const doc = docs.at(-1)
    const tags = doc?.tags ?? []
    const words = (comment) =>
      typeof comment === 'string'
        ? comment
        : (comment ?? [])
            .map((part) => {
              if (!part.name) return part.text
              const target = real(checker.getSymbolAtLocation(part.name))
              const title = part.text.replace(/^\s*\|?\s*/, '') || part.name.getText()
              return `[\`${title}\`](ref:${ids.get(target) ?? ''})`
            })
            .join('')
    const tidy = (text) => text.replace(/^\s*-\s+/, '').trim()
    const params = tags
      .filter(ts.isJSDocParameterTag)
      .map((tag) => ({ name: tag.name.getText(), text: tidy(words(tag.comment)) }))
    const returns = tags.find(ts.isJSDocReturnTag)
    const throws = tags
      .filter(ts.isJSDocThrowsTag)
      .map((tag) => ({ name: null, text: tidy(words(tag.comment)) }))
    const deprecated = tags.find(ts.isJSDocDeprecatedTag)
    return {
      text: words(doc?.comment).trim(),
      params: params.length ? params : null,
      returns: returns && tidy(words(returns.comment)),
      throws: throws.length ? throws : null,
      deprecated: deprecated && (words(deprecated.comment).trim() || 'Deprecated.'),
    }
  }

  /** The words of the declaration as they stand in the file, each with what it names. */
  const tokens = (node, end = node.end) => {
    const file = node.getSourceFile()
    const parts = []
    let at = node.getStart(file)
    const visit = (child) => {
      if (child.getStart(file) >= end) return
      if (ts.isIdentifier(child)) {
        const start = child.getStart(file)
        if (start > at) parts.push([file.text.slice(at, start)])
        parts.push([child.text, ids.get(real(checker.getSymbolAtLocation(child)))])
        at = child.end
      } else if (!ts.isJSDoc(child)) ts.forEachChild(child, visit)
    }
    ts.forEachChild(node, visit)
    if (end > at) parts.push([file.text.slice(at, end)])
    // Members start one step to the right. The compiler writes steps of four spaces.
    const own = file.getLineAndCharacterOfPosition(node.getStart(file)).character
    return parts.map(([text, id]) => [
      text.replace(/\n( *)/g, (_, space) => '\n' + ' '.repeat(Math.max(0, space.length - own) / 2)),
      id,
    ])
  }

  const kindOf = (node) =>
    ts.isClassDeclaration(node)
      ? 'class'
      : ts.isInterfaceDeclaration(node)
        ? 'interface'
        : ts.isTypeAliasDeclaration(node)
          ? 'type'
          : ts.isFunctionDeclaration(node)
            ? 'function'
            : 'constant'
  const memberKind = (node) =>
    ts.isConstructorDeclaration(node) || ts.isConstructSignatureDeclaration(node)
      ? 'constructor'
      : ts.isMethodDeclaration(node) ||
          ts.isMethodSignature(node) ||
          ts.isCallSignatureDeclaration(node)
        ? 'function'
        : 'property'

  return symbols.flatMap(({ symbol, module, name, own }) =>
    symbol.declarations.flatMap((node, at) => {
      const file = node.getSourceFile()
      if (ts.isVariableDeclaration(node)) node = node.parent.parent
      // A type with members shows only its head. They follow one by one.
      const open =
        own.length && node.members !== undefined
          ? file.text.indexOf('{', node.heritageClauses?.end ?? node.name.end)
          : undefined
      const head = own.length && ts.isTypeAliasDeclaration(node) ? node.type.getStart(file) : open
      const parts = tokens(node, head).map(([text, id]) => [
        text.replace(/^export |\bdeclare /g, ''),
        id,
      ])
      if (head !== undefined) parts.push([ts.isTypeAliasDeclaration(node) ? '{ … }' : ''])
      return [
        {
          id: name + (at ? `-${at + 1}` : ''),
          parent: null,
          name,
          kind: kindOf(symbol.declarations[at]),
          module,
          declaration: trim(parts),
          ...describe(node),
        },
        ...(at
          ? []
          : own.map(({ node: member, title, id }) => ({
              id,
              parent: name,
              name: title,
              kind: memberKind(member),
              module,
              declaration: trim(tokens(member)),
              ...describe(member),
            }))),
      ]
    }),
  )
}

/** Without the space and the semicolon at the end. */
function trim(parts) {
  const all = parts.filter(([text]) => text)
  while (all.length) {
    const last = all.at(-1)
    const text = last[0].replace(/[\s;]+$/, '')
    if (text) {
      all[all.length - 1] = [text, ...last.slice(1)]
      break
    }
    all.pop()
  }
  return all
}
