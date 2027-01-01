import type { ClassAttributes, HTMLAttributes } from 'react'
import type { PlayerElementEventMap, XvpPlayerElement } from './player.js'

/** What React sets on the element, or leaves away. */
type Properties = Partial<
  Pick<
    XvpPlayerElement,
    | 'autoplay'
    | 'currentTime'
    | 'heading'
    | 'keys'
    | 'labels'
    | 'loop'
    | 'muted'
    | 'nocontrols'
    | 'options'
    | 'playbackRate'
    | 'poster'
    | 'preload'
    | 'prepare'
    | 'protocol'
    | 'remember'
    | 'settings'
    | 'src'
    | 'start'
    | 'volume'
  >
>

/** React listens to whatever follows `on`, letter for letter: `onstatechange`. */
type Listeners = {
  [Type in keyof PlayerElementEventMap as `on${Type}`]?: (
    event: PlayerElementEventMap[Type],
  ) => void
}

declare module 'react' {
  namespace JSX {
    interface IntrinsicElements {
      'xvp-player': Omit<HTMLAttributes<XvpPlayerElement>, keyof Properties> &
        ClassAttributes<XvpPlayerElement> &
        Properties &
        Listeners
    }
  }
}
