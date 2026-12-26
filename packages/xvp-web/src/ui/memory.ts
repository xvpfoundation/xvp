/** What a viewer likes, kept in this browser. A player in a frame keeps nothing. */
export function recall<T>(key: string): Partial<T> {
  try {
    if (window === window.top) return JSON.parse(localStorage.getItem(key)!) ?? {}
  } catch {
    // Nothing is kept, or the browser refuses storage.
  }
  return {}
}

export function keep(key: string, value: object) {
  if (window !== window.top) return
  try {
    localStorage.setItem(key, JSON.stringify(value))
  } catch {
    // Private windows can refuse storage.
  }
}
