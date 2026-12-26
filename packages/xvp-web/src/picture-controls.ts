import { videoStyle } from './display'
import type { PlayerPicture, VideoFilter, VideoShader, VideoStyle } from './sdk'
import type { Stage } from './stage'

export class PictureControls implements PlayerPicture {
  /** The style in use, also for a window that has no part in the page's layout. */
  style: VideoStyle = {}

  constructor(
    private readonly stage: Stage,
    private readonly canvas: HTMLCanvasElement,
  ) {}

  setStyle(style: VideoStyle) {
    this.stage.assertOpen()
    const video = this.stage.video ?? this.stage.files.plane.element
    videoStyle(video ? [this.canvas, video] : [this.canvas], style)
    this.style = { ...style }
    this.stage.wake()
  }

  setFilter(filter: VideoFilter | null) {
    const files = this.managed()
    files.filter.set(filter, files.position)
  }

  setShader(options: VideoShader | null) {
    const files = this.managed()
    files.filter.setShader(options, files.position)
  }

  setInverseTelecine(order: 'top-first' | 'bottom-first' | null) {
    this.managed().setInverseTelecine(order)
  }

  setDirect(enabled: boolean) {
    this.stage.assertOpen()
    const { plane } = this.stage.files
    plane.always = enabled
    // The next picture decides again. Until then the canvas has this one.
    if (!enabled) plane.hide()
  }

  attach(canvas: HTMLCanvasElement, fit: NonNullable<VideoStyle['fit']> = 'contain') {
    return this.managed().outputs.attach(canvas, fit)
  }

  matchDisplayRate(availableHz: readonly number[]) {
    this.stage.assertOpen()
    if (!Array.isArray(availableHz) || availableHz.length > 64)
      throw new RangeError('Supply up to 64 display modes.')
    const modes = new Float64Array(availableHz.length)
    for (let i = 0; i < modes.length; i++) {
      const hz = availableHz[i]
      if (!Number.isFinite(hz) || hz! < 15 || hz! > 1000)
        throw new RangeError('Use display rates between 15 and 1000 Hz.')
      modes[i] = hz!
    }
    const { active, files } = this.stage
    return active === files ? files.matchDisplayRate(modes) : undefined
  }

  /** A video file whose pictures XVP draws. */
  private managed() {
    const { stage } = this
    stage.assertOpen()
    const { files } = stage
    if (
      stage.active !== files ||
      stage.opening ||
      !files.media?.video ||
      !['playing', 'paused', 'ended'].includes(files.state)
    )
      throw new Error('Open a managed video file first.')
    files.plane.hide()
    return files
  }
}
