import type { Bookmark } from './sdk'
import { anySignal } from './signals'

export interface SavedProgress {
  duration: number
  position: number
  bookmarks: readonly Bookmark[]
}

export function identifier(value: string) {
  if (typeof value !== 'string' || !/^[a-zA-Z0-9._-]{1,96}$/.test(value))
    throw new TypeError('Expected an opaque profile and media ID of at most 96 characters.')
  return value
}

// One short transaction per operation. A new source can invalidate
// a restore but cannot redirect a pending save to another title.
export async function progress(
  profile: string,
  media: string | undefined,
  action: 'read' | 'delete' | SavedProgress,
  signal?: AbortSignal,
): Promise<SavedProgress | undefined> {
  const account = identifier(profile)
  const key = media === undefined && action === 'delete' ? undefined : [account, identifier(media!)]
  const lifetime = anySignal([signal, AbortSignal.timeout(5000)])
  lifetime.throwIfAborted()
  return new Promise((resolve, reject) => {
    const open = indexedDB.open('xvp-viewing-history', 1)
    let transaction: IDBTransaction | undefined
    let record: SavedProgress | undefined
    const cancel = () => {
      if (transaction) {
        try {
          transaction.abort()
        } catch {
          // A committed write must resolve through oncomplete.
          return
        }
      }
      reject(lifetime.reason)
    }
    const finish = (error?: unknown) => {
      lifetime.removeEventListener('abort', cancel)
      if (error) reject(error)
      else resolve(record)
    }
    lifetime.addEventListener('abort', cancel, { once: true })
    open.onupgradeneeded = () => open.result.createObjectStore('positions')
    open.onerror = () => finish(open.error)
    open.onsuccess = () => {
      const db = open.result
      try {
        lifetime.throwIfAborted()
        transaction = db.transaction('positions', action === 'read' ? 'readonly' : 'readwrite')
        const tx = transaction
        const store = tx.objectStore('positions')
        tx.oncomplete = () => finish()
        tx.onabort = () =>
          finish(tx.error ?? lifetime.reason ?? new Error('Viewing history is full.'))
        if (!key) {
          store.delete(IDBKeyRange.bound([account], [account, []]))
        } else if (action === 'delete') {
          store.delete(key)
        } else if (action === 'read') {
          const read = store.get(key)
          read.onsuccess = () => {
            record = read.result
          }
        } else {
          const found = store.getKey(key)
          const size = store.count()
          size.onsuccess = () => {
            if (found.result === undefined && size.result >= 256) tx.abort()
            else store.put(action, key)
          }
        }
      } catch (error) {
        finish(error)
      } finally {
        db.close()
      }
    }
  })
}
