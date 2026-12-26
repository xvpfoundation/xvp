import { Controls, focus_neighbor, swipe_direction } from '../generated/xvp.js'
import type { ControlAction, ControlBindings } from './sdk'

const actions = new Set<ControlAction>([
  'toggle',
  'backward',
  'forward',
  'louder',
  'quieter',
  'mute',
])
function bindings(source: Readonly<Record<string, ControlAction>> | undefined, gesture = false) {
  const result = new Map<string, ControlAction>()
  for (const [code, action] of Object.entries(source ?? {})) {
    if (
      result.size >= 64 ||
      !actions.has(action) ||
      !(
        gesture
          ? /^(up|down|left|right)$/
          : /^(Key[A-Z]|Digit[0-9]|Space|Arrow(Left|Right|Up|Down)|MediaPlayPause)$/
      ).test(code)
    )
      throw new RangeError('Unsupported player binding.')
    result.set(code, action)
  }
  return result
}

function move(surface: HTMLElement, target: HTMLButtonElement, code: string) {
  if (!code.startsWith('Arrow')) return false
  const candidates = surface.querySelectorAll<HTMLButtonElement>('button[data-xvp-focus]')
  if (candidates.length > 128) return false
  const buttons = Array.from(candidates).filter(
    (button) =>
      !button.matches(':disabled,[aria-disabled="true"]') &&
      !button.closest('[inert],[hidden],[aria-hidden="true"]') &&
      button.checkVisibility({ visibilityProperty: true, opacityProperty: true }),
  )
  const index = buttons.indexOf(target)
  if (index < 0) return false
  const rects = buttons.flatMap((button) => {
    const { left, top, width, height } = button.getBoundingClientRect()
    return [left, top, width, height]
  })
  const next = focus_neighbor(code, index, rects)
  if (next === undefined) return false
  const button = buttons[next]!
  button.focus()
  return button.matches(':focus')
}

/** Bind only this surface. Keep native button activation, browser navigation,
 * text editing and assistive shortcuts outside the player's key map. */
export function bindInputs(
  surface: HTMLElement,
  config: ControlBindings,
  volume: number,
  apply: (controls: Controls, action: ControlAction, repeat: boolean) => boolean,
) {
  const keys = bindings(config.keys)
  const swipes = bindings(config.swipes, true)
  const spatial = config.directionalFocus === true
  const controller = new AbortController()
  const { signal } = controller
  const controls = new Controls(volume)
  signal.addEventListener('abort', () => controls.free(), { once: true })
  surface.addEventListener(
    'keydown',
    (e) => {
      if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey || e.isComposing)
        return
      const target = e.composedPath()[0]
      if (spatial && target instanceof HTMLButtonElement && target.hasAttribute('data-xvp-focus')) {
        if (move(surface, target, e.code)) e.preventDefault()
        return
      }
      if (
        target !== surface ||
        surface.isContentEditable ||
        surface.matches('input,button,textarea,select,a[href]')
      )
        return
      const action = keys.get(e.code)
      if (action && apply(controls, action, e.repeat)) e.preventDefault()
    },
    { signal },
  )
  if (swipes.size) {
    let start: { id: number; x: number; y: number; time: number } | undefined
    surface.addEventListener(
      'pointerdown',
      (e) => {
        start = undefined
        if (
          e.defaultPrevented ||
          !e.isPrimary ||
          e.button !== 0 ||
          e
            .composedPath()
            .some(
              (el) =>
                el instanceof HTMLElement &&
                (el.isContentEditable ||
                  el.matches(
                    'a[href],button,input,textarea,select,[role="slider"],[role="button"],[role="link"]',
                  )),
            )
        )
          return
        start = { id: e.pointerId, x: e.clientX, y: e.clientY, time: e.timeStamp }
      },
      { signal },
    )
    surface.addEventListener(
      'pointercancel',
      () => {
        start = undefined
      },
      { signal },
    )
    surface.addEventListener(
      'pointerleave',
      () => {
        start = undefined
      },
      { signal },
    )
    surface.addEventListener(
      'pointerup',
      (e) => {
        const from = start
        start = undefined
        if (!from || from.id !== e.pointerId || e.defaultPrevented) return
        const dir = swipe_direction(
          e.clientX - from.x,
          e.clientY - from.y,
          (e.timeStamp - from.time) / 1000,
        )
        const action = dir && swipes.get(dir)
        if (action && apply(controls, action, false)) e.preventDefault()
      },
      { signal },
    )
  }
  return controller
}
