import { BitmapSchedule } from '../generated/xvp.js'
import { fitCues } from './caption-layout'
import type { TextPacket } from './codecs'

export function bitmapCodec(codec: string) {
  return ['hdmv_pgs_subtitle', 'dvd_subtitle', 'dvb_subtitle'].includes(codec)
}

/** The worker sends one complete display set at a time. Honor explicit clear
 * events, including zero-duration sets. A text sidecar remains independent. */
export class BitmapCaptions {
  private schedule = new BitmapSchedule()
  private buffers: Uint8Array<ArrayBuffer>[] = []
  private displayed?: Uint8Array<ArrayBuffer>
  private viewport = document.createElement('div')
  private plane = this.viewport.appendChild(document.createElement('div'))

  private overlay?: HTMLElement
  private observer = new ResizeObserver(() => this.reserveDialogue())

  constructor() {
    this.viewport.style.cssText =
      'position:absolute;inset:0;container-type:size;pointer-events:none;z-index:-1'
    this.viewport.setAttribute('aria-hidden', 'true')
    this.observer.observe(this.viewport)
    this.observer.observe(this.plane)
    this.plane.style.cssText = 'position:absolute;left:50%;top:50%;translate:-50% -50%'
  }

  push({ start, duration, data }: TextPacket, earliest: number) {
    this.discard(earliest)
    if (!this.schedule.push(start, duration, data.byteLength))
      throw new Error('Invalid or excessive bitmap subtitle data.')
    this.buffers.push(data)
  }

  private discard(time: number) {
    const n = this.schedule.discard_before(time)
    if (n) this.buffers.splice(0, n)
  }

  update(time: number, earliest: number, overlay: HTMLElement, picture: HTMLCanvasElement) {
    this.discard(earliest)
    const index = this.schedule.visible(time)
    const next = index === undefined ? undefined : this.buffers[index]
    if (this.displayed !== next) {
      this.displayed = next
      this.plane.replaceChildren()
      if (next) this.draw(next)
      this.reserveDialogue()
    }
    this.attach(overlay, picture)
  }

  attach(overlay: HTMLElement, picture: HTMLCanvasElement) {
    this.overlay = overlay
    if (!this.plane.childElementCount) {
      this.viewport.remove()
      overlay.style.removeProperty('--xvp-bitmap-inset')
      return
    }
    if (this.viewport.parentElement !== overlay) overlay.prepend(this.viewport)
    fitCues(this.plane, picture)
  }

  // Reserve space above lower-half image regions for unpositioned
  // dialogue. Letterboxing changes this distance when the host resizes.
  private reserveDialogue() {
    if (!this.overlay || !this.viewport.isConnected) return
    const viewport = this.viewport.getBoundingClientRect()
    let inset = 0
    for (const canvas of this.plane.children) {
      const area = canvas.getBoundingClientRect()
      if (area.top > viewport.top + viewport.height / 2 && area.top < viewport.bottom)
        inset = Math.max(inset, Math.ceil(viewport.bottom - area.top) + 4)
    }
    this.overlay.style.setProperty('--xvp-bitmap-inset', inset + 'px')
  }

  // Read only the bounded, normalized little-endian output from worker.c.
  // Avoid allocating a transparent canvas at the full video resolution.
  private draw(data: Uint8Array<ArrayBuffer>) {
    const view = new DataView(data.buffer, data.byteOffset, data.byteLength)
    let offset = 0
    const word = () => {
      const n = view.getUint32(offset, true)
      offset += 4
      return n
    }
    const width = word(),
      height = word(),
      count = word()
    for (let i = 0; i < count; i++) {
      const x = word(),
        y = word(),
        w = word(),
        h = word()
      const canvas = document.createElement('canvas')
      canvas.dataset.xvpBitmap = ''
      canvas.width = w
      canvas.height = h
      canvas.style.cssText = `position:absolute;left:${(100 * x) / width}%;top:${(100 * y) / height}%;width:${(100 * w) / width}%;height:${(100 * h) / height}%`
      const rgba = new Uint8ClampedArray(data.buffer, data.byteOffset + offset, 4 * w * h)
      offset += rgba.length
      const ctx = canvas.getContext('2d')
      if (!ctx) throw new Error('No subtitle canvas available.')
      ctx.putImageData(new ImageData(rgba, w, h), 0, 0)
      this.plane.append(canvas)
    }
  }

  close() {
    this.observer.disconnect()
    this.overlay?.style.removeProperty('--xvp-bitmap-inset')
    this.schedule.free()
    this.viewport.remove()
    this.plane.replaceChildren()
    this.buffers = []
    this.displayed = undefined
  }
}
