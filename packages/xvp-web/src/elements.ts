/** What a player says that the browser does not let start by itself. */
export const NEEDS_GESTURE = 'Start playback from a user gesture.'

// Safari starts sound only in a video element that a tap or click has started
// before. The element keeps that permission when its source changes, so a
// queue or a reconnect continues in the same one.
export class Elements {
  private spare?: HTMLVideoElement

  private get needed() {
    return navigator.vendor === 'Apple Computer, Inc.'
  }

  take() {
    const video = this.spare ?? document.createElement('video')
    this.spare = undefined
    return video
  }

  /** Keep an element without a source or listeners for the next stream. */
  give(video: HTMLVideoElement) {
    if (!this.needed) return
    for (const name of video.getAttributeNames()) video.removeAttribute(name)
    this.spare = video
  }

  /** Call while a tap or click is handled. A file needs no element, but the next source may. */
  unlock() {
    if (!this.needed || !navigator.userActivation?.isActive) return
    this.spare ??= document.createElement('video')
    this.spare.load()
  }

  clear() {
    this.spare = undefined
  }
}
