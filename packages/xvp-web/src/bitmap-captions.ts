import { BitmapSchedule, type DiscCaptions } from '../generated/xvp.js'
import { fitCues } from './caption-layout'
import type { TextPacket } from './codecs'

export function bitmapCodec(codec: string) {
  return ['hdmv_pgs_subtitle', 'dvd_subtitle', 'dvb_subtitle'].includes(codec)
}

// All regions of a display set move together. Only scale the main image
// when both sets would otherwise need more than the height of the picture.
export function imageLayers(overlay: HTMLElement, height: number, view?: DOMRect) {
  const layers = [...overlay.querySelectorAll<HTMLElement>('[data-xvp-image-layer]')].sort(
    (a, b) => Number(a.dataset.xvpImageLayer) - Number(b.dataset.xvpImageLayer),
  )
  const boxes = layers
    .map((layer) => {
      if (view) layer.style.transform = ''
      let top = height,
        bottom = 0
      const images = layer.querySelectorAll('canvas')
      for (const canvas of images) {
        if (view) {
          const area = canvas.getBoundingClientRect()
          top = Math.min(top, area.top - view.top)
          bottom = Math.max(bottom, area.bottom - view.top)
        } else {
          // A floating window fits the picture independently of the page.
          const y = (parseFloat(canvas.style.top) * height) / 100
          top = Math.min(top, y)
          bottom = Math.max(bottom, y + (parseFloat(canvas.style.height) * height) / 100)
        }
      }
      return { layer, images, top, bottom, height: bottom - top, scale: 1, shift: 0 }
    })
    .filter((box) => box.height > 0)
  const [first, second] = boxes
  if (first && second && first.top < second.bottom && second.top < first.bottom) {
    const room = Math.max(0, height - 2)
    const total = first.height + second.height * 0.85
    const scale = Math.min(1, room / total)
    let bottom = Math.min(height, Math.max(first.bottom, total * scale + 2))
    for (const [box, factor] of [
      [first, scale],
      [second, scale * 0.85],
    ] as const) {
      box.scale = factor
      box.shift = bottom - box.bottom * factor
      box.top = bottom - box.height * factor
      bottom = box.top - 2
    }
  }
  return boxes
}

function placeImages(overlay: HTMLElement) {
  const view = overlay.getBoundingClientRect()
  if (!view.height) return
  let inset = 0
  for (const { layer, top, shift, scale } of imageLayers(overlay, view.height, view)) {
    if (scale !== 1 || shift)
      layer.style.transform = 'translateY(' + shift + 'px) scale(' + scale + ')'
    if (top > view.height / 2 && top < view.height)
      inset = Math.max(inset, Math.ceil(view.height - top) + 4)
  }
  overlay.style.setProperty('--xvp-bitmap-inset', inset + 'px')
}

class BitmapPlane {
  private viewport = document.createElement('div')
  protected plane = this.viewport.appendChild(document.createElement('div'))

  private overlay?: HTMLElement
  private observer = new ResizeObserver(() => this.reserveDialogue())

  constructor(second: boolean) {
    this.viewport.dataset.xvpImageLayer = second ? '1' : '0'
    this.viewport.style.cssText =
      'position:absolute;inset:0;container-type:size;pointer-events:none;z-index:-1;transform-origin:center top'
    this.viewport.setAttribute('aria-hidden', 'true')
    this.observer.observe(this.viewport)
    this.observer.observe(this.plane)
    this.plane.style.cssText = 'position:absolute;left:50%;top:50%;translate:-50% -50%'
  }

  attach(overlay: HTMLElement, picture: HTMLCanvasElement | HTMLVideoElement) {
    this.overlay = overlay
    if (!this.plane.childElementCount) {
      if (this.viewport.parentElement) {
        this.viewport.remove()
        placeImages(overlay)
      }
      return
    }
    if (this.viewport.parentElement !== overlay) overlay.prepend(this.viewport)
    fitCues(this.plane, picture)
  }

  protected reserveDialogue() {
    if (this.overlay && this.viewport.isConnected) placeImages(this.overlay)
  }

  protected region(
    pixels: Uint8ClampedArray<ArrayBuffer> | ImageBitmap,
    w: number,
    h: number,
    x: number,
    y: number,
    width: number,
    height: number,
  ) {
    const canvas = document.createElement('canvas')
    canvas.dataset.xvpBitmap = ''
    canvas.width = w
    canvas.height = h
    canvas.style.cssText = `position:absolute;left:${100 * x}%;top:${100 * y}%;width:${100 * width}%;height:${100 * height}%`
    const ctx = canvas.getContext('2d')
    if (!ctx) throw new Error('No subtitle canvas available.')
    if (pixels instanceof Uint8ClampedArray) ctx.putImageData(new ImageData(pixels, w, h), 0, 0)
    else ctx.drawImage(pixels, 0, 0)
    this.plane.append(canvas)
  }

  close() {
    this.observer.disconnect()
    this.viewport.remove()
    if (this.overlay) placeImages(this.overlay)
    this.plane.replaceChildren()
  }
}

export type ImscRegion = { png: Uint8Array; place: Float64Array }

/** Only one decode at a time. A seek replaces the pending images, including
 * any that the browser is still decoding. */
export class ImscPictures extends BitmapPlane {
  private pending: ImscRegion[] = []
  private decoding = false

  constructor(
    private readonly wake: () => void,
    second: boolean,
  ) {
    super(second)
  }

  update(
    regions: ImscRegion[],
    overlay: HTMLElement,
    picture: HTMLCanvasElement | HTMLVideoElement,
  ) {
    this.pending = [...regions]
    this.plane.replaceChildren()
    this.attach(overlay, picture)
    if (!this.decoding) void this.decode()
  }

  private async decode() {
    this.decoding = true
    while (this.pending.length) {
      const current = this.pending
      const { png, place } = current.shift()!
      let bitmap: ImageBitmap | undefined
      try {
        bitmap = await createImageBitmap(
          new Blob([png as Uint8Array<ArrayBuffer>], { type: 'image/png' }),
        )
        const [x, y, width, height, w, h] = place
        if (current !== this.pending || bitmap.width !== w || bitmap.height !== h) continue
        this.region(bitmap, w, h, x!, y!, width!, height!)
        this.reserveDialogue()
        this.wake()
      } catch {
        // A damaged image must not suppress the next one.
      } finally {
        bitmap?.close()
      }
    }
    this.decoding = false
  }

  override close() {
    this.pending = []
    super.close()
  }
}

/** A file stays seekable for as long as it is selected. */
export class DiscPictures extends BitmapPlane {
  constructor(
    private readonly track: DiscCaptions,
    second: boolean,
  ) {
    super(second)
  }

  get next() {
    return this.track.next_change()
  }

  update(time: number, overlay: HTMLElement, picture: HTMLVideoElement | HTMLCanvasElement) {
    if (this.track.update(time)) {
      this.plane.replaceChildren()
      for (let i = 0; ; i++) {
        const place = this.track.place(i)
        if (!place) break
        const [w, h, x, y, width, height] = place
        const rgba = this.track.rgba(i)!
        this.region(
          new Uint8ClampedArray(rgba.buffer as ArrayBuffer, rgba.byteOffset, rgba.length),
          w!,
          h!,
          x!,
          y!,
          width!,
          height!,
        )
      }
      this.reserveDialogue()
    }
    this.attach(overlay, picture)
  }

  override close() {
    this.track.free()
    super.close()
  }
}

/** The worker sends one complete display set at a time. Honor explicit clear
 * events, including zero-duration sets. A text sidecar remains independent. */
export class BitmapCaptions extends BitmapPlane {
  private schedule = new BitmapSchedule()
  private buffers: Uint8Array<ArrayBuffer>[] = []
  private displayed?: Uint8Array<ArrayBuffer>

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
      const rgba = new Uint8ClampedArray(data.buffer, data.byteOffset + offset, 4 * w * h)
      offset += rgba.length
      this.region(rgba, w, h, x / width, y / height, w / width, h / height)
    }
  }

  override close() {
    super.close()
    this.schedule.free()
    this.buffers = []
    this.displayed = undefined
  }
}
