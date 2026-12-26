import { mix_speakers } from '../generated/xvp.js'
import type { Planar } from './codecs'

const STEREO = 3

/** Sound that Web Audio can mix for the speakers of the device. It would drop the
 * center of a layout that it does not know. */
export function forSpeakers(block: Planar, codec = ''): Planar {
  const { samples, channels, places = 0 } = block
  if (channels < 2 || (channels === 2 && places <= STEREO)) return block
  const mixed = mix_speakers(samples, channels, places, codec) as
    Float32Array<ArrayBuffer> | undefined
  return mixed ? { ...block, samples: mixed, channels: 6, places: undefined } : block
}
