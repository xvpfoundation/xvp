/** What a property of the element does with the text of its attribute. */
interface Kind<Value> {
  read(text: string | null): Value
  /** The text to store. Nothing removes the attribute. */
  write(value: Value): string | undefined
}

const text: Kind<string> = { read: (value) => value ?? '', write: String }
/** An address reads as a whole one, as on a video element. */
const address: Kind<string> = {
  read(value) {
    if (!value) return ''
    const link = document.createElement('a')
    link.href = value
    return link.href
  },
  write: String,
}
const number: Kind<number> = { read: Number, write: String }
const flag: Kind<boolean> = {
  read: (value) => value !== null,
  write: (value) => (value ? '' : undefined),
}

const KINDS = {
  src: address,
  protocol: text,
  start: number,
  heading: text,
  poster: address,
  autoplay: flag,
  loop: flag,
  preload: text,
  keys: text,
  remember: flag,
  nocontrols: flag,
} satisfies Record<string, Kind<string> | Kind<number> | Kind<boolean>>

export const REFLECTED = Object.keys(KINDS) as (keyof typeof KINDS)[]

/** Make properties of the attributes. A framework assigns a property that exists, and gives null
 * or undefined to take its value back. */
export function reflect(prototype: HTMLElement) {
  for (const name of REFLECTED) {
    const { read, write } = KINDS[name] as Kind<unknown>
    Object.defineProperty(prototype, name, {
      configurable: true,
      enumerable: true,
      get(this: HTMLElement) {
        return read(this.getAttribute(name))
      },
      set(this: HTMLElement, value: unknown) {
        const next = value === null || value === undefined ? undefined : write(value)
        if (next === undefined) this.removeAttribute(name)
        else this.setAttribute(name, next)
      },
    })
  }
}
