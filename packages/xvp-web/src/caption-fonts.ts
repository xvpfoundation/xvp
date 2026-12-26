import { font_family } from '../generated/xvp.js'

// Allocate aliases locally. No media-supplied string ever becomes a font
// descriptor, URL, CSS value or request for an installed system typeface.
let nextAlias = 0
let loading = 0
export class CaptionFonts {
  private faces = new Map<string, FontFace>()
  private generation = 0
  requested = false

  family(key: string | undefined) {
    return key ? this.faces.get(key.toLowerCase())?.family : undefined
  }

  load(attachments: Uint8Array<ArrayBuffer>[], wake: () => void) {
    if (this.requested) return
    this.requested = true
    const generation = this.generation
    for (const bytes of attachments) {
      if (loading >= 8) break
      const family = font_family(bytes)?.toLowerCase()
      if (!family || this.faces.has(family)) continue
      loading++
      void (async () => {
        try {
          const face = new FontFace('XvpSubtitle' + ++nextAlias, bytes)
          await face.load()
          if (this.generation !== generation || this.faces.has(family)) return
          document.fonts.add(face)
          this.faces.set(family, face)
          wake()
        } catch {
          // Missing or rejected fonts retain the host-selected fallback.
        } finally {
          loading--
        }
      })()
    }
  }

  clear() {
    this.generation++
    for (const face of this.faces.values()) document.fonts.delete(face)
    this.faces.clear()
    this.requested = false
  }
}
