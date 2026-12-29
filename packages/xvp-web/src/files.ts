import init from '../generated/files.js'

let loading: Promise<unknown> | undefined

/** File and broadcast readers, also used to unpack clear AAC for WebKit. */
export function prepareFiles() {
  return (loading ??= init().catch((error) => {
    // The next source tries again.
    loading = undefined
    throw error
  }))
}
