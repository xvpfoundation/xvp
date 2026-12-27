/** The address of a worker that imports the real one, for each that came from elsewhere. */
const stands = new Map<string, string>()

/**
 * Starts a worker of this package. A browser takes one only from the origin of the page,
 * so when the package comes from another, a small worker of the page imports it.
 * It has the name of the browser's own, because Vite looks for `new Worker(new URL(`.
 */
export const Worker = function (script: URL, options: WorkerOptions) {
  if (script.origin === globalThis.origin) return new globalThis.Worker(script, options)
  let stand = stands.get(script.href)
  if (!stand) {
    const code = `import ${JSON.stringify(script.href)}`
    stand = URL.createObjectURL(new Blob([code], { type: 'text/javascript' }))
    stands.set(script.href, stand)
  }
  return new globalThis.Worker(stand, options)
} as unknown as new (script: URL, options: WorkerOptions) => globalThis.Worker
