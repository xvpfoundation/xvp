/** The volume in whole percent, and the level to return to after silence. */
export class Level {
  private percent = 80
  private restore = 80
  /** Whether it is silent because the level is zero, so that a higher level is heard. */
  private lowered = false

  constructor(level: number, muted = false) {
    this.set(level)
    if (muted) this.mute()
  }

  get value() {
    return this.percent / 100
  }
  /** The last level that could be heard. */
  get heard() {
    return this.restore / 100
  }
  get muted() {
    return !this.percent
  }

  set(level: number) {
    if (!Number.isFinite(level)) return
    const muted = this.muted && !this.lowered
    this.percent = Math.round(Math.min(1, Math.max(0, level)) * 100)
    if (this.percent) this.restore = this.percent
    this.lowered = !this.percent && !muted
  }

  mute() {
    this.percent = this.percent ? 0 : this.restore
    this.lowered = false
  }

  /** Set the level and stay muted, as a media element does. */
  change(level: number) {
    const muted = this.muted && !this.lowered
    this.set(level)
    if (muted && this.percent) this.mute()
  }

  /** Mute, or return to the last level that could be heard. */
  silence(muted: boolean) {
    if (muted !== this.muted) this.mute()
    this.lowered = false
  }

  /** Take over what the player reports. It is muted there for a level of zero as well. */
  follow(level: number, muted: boolean) {
    const { lowered } = this
    this.set(level)
    if (muted && this.percent) this.mute()
    this.lowered = this.muted && (lowered || !muted)
  }
}
