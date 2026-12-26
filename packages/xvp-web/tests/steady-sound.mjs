/** Runs in a page before anything else. Pictures wait for the sound that is heard, so with
 * wireless headphones they come long after the clock. A test that compares both must not
 * depend on what somebody listens with. */
export function steadySound() {
  Object.defineProperty(AudioContext.prototype, 'outputLatency', { get: () => 0.016 })
}
