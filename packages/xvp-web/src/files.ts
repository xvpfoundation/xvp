import init from '../generated/files.js'

let loading: Promise<unknown> | undefined

/** Load what files need, and live sources that the SDK decodes by itself. A page that only plays
 * streams never asks for it. */
export function prepareFiles() {
  return (loading ??= init().catch((error) => {
    // The next source tries again.
    loading = undefined
    throw error
  }))
}
