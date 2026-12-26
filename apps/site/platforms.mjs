/** The platforms, what each one needs, and the SDK that runs there. Every page reads
 * them from here, so their order and requirements are the same everywhere. */
export const platforms = [
  { id: 'web', name: 'Web', minimum: 'A current browser', sdk: 'web' },
  { id: 'macos', name: 'macOS', minimum: 'macOS 15+ · Apple silicon', sdk: 'apple' },
  { id: 'ios', name: 'iOS', minimum: 'iOS 18+', sdk: 'apple' },
  { id: 'android', name: 'Android', minimum: 'Android 8+ · ARM64 or x86-64', sdk: 'android' },
  { id: 'tvos', name: 'tvOS', minimum: 'tvOS 18+', sdk: 'apple' },
  { id: 'windows', name: 'Windows' },
  { id: 'linux', name: 'Linux' },
]
