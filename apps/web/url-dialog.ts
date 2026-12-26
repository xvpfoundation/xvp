import { detectProtocol, readPlaylist, type PlaylistEntry } from 'xvp-web'
import type { Choice, StreamProtocol } from './choice'

export function setupURLDialog(open: (choice: Choice) => void) {
  const dialog = document.querySelector<HTMLDialogElement>('#url-dialog')!
  const form = dialog.querySelector('form')!
  const input = form.querySelector('input')!
  const type = form.querySelector('select')!
  const submit = form.querySelector<HTMLButtonElement>('[type=submit]')!
  const trigger = document.querySelector<HTMLButtonElement>('#url-open')!
  const preferences = form.querySelector<HTMLFieldSetElement>('#stream-preferences')!
  const bitrate = form.querySelector<HTMLInputElement>('#max-bitrate')!
  const language = form.querySelector<HTMLInputElement>('#audio-language')!
  for (const field of [bitrate, language]) {
    const sync = () => {
      field.ariaInvalid = String(field.matches(':user-invalid'))
    }
    field.onblur = field.oninput = sync
    field.oninvalid = () => {
      field.ariaInvalid = 'true'
    }
  }
  let request: AbortController | undefined
  trigger.onclick = () => dialog.showModal()
  dialog.querySelector<HTMLButtonElement>('[type=button]')!.onclick = () => dialog.close()
  input.oninvalid = () => {
    input.ariaInvalid = 'true'
  }
  function reset() {
    input.setCustomValidity('')
    input.ariaInvalid = 'false'
    let source = type.value
    if (source === 'auto' && input.validity.valid) {
      try {
        source = detectProtocol(input.value.trim())
      } catch {
        // Submitting says what is wrong with the address.
      }
    }
    preferences.hidden = preferences.disabled =
      source !== 'hls' && source !== 'dash' && source !== 'playlist'
  }
  function busy(value: boolean) {
    input.readOnly = type.disabled = submit.disabled = value
    preferences.disabled = Boolean(preferences.hidden) || value
    submit.textContent = value ? 'Reading playlist…' : 'Load video'
  }
  input.oninput = type.onchange = reset
  dialog.onclose = () => {
    request?.abort()
    request = undefined
    busy(false)
    form.reset()
    language.ariaInvalid = bitrate.ariaInvalid = 'false'
    reset()
  }
  form.onsubmit = async (event) => {
    event.preventDefault()
    if (request) return
    const controller = new AbortController()
    request = controller
    const adaptive =
      preferences.disabled || (!bitrate.value && !language.value)
        ? undefined
        : {
            maxVideoBitrate: bitrate.value ? bitrate.valueAsNumber * 1000 : undefined,
            audioLanguage: language.value || undefined,
          }
    let url: URL
    let protocol: StreamProtocol | undefined
    let entries: readonly PlaylistEntry[] | undefined
    try {
      url = new URL(input.value.trim())
      const detected = detectProtocol(url)
      const choice = type.value === 'auto' ? detected : type.value
      if (choice === 'playlist') {
        busy(true)
        entries = await readPlaylist(url, { signal: controller.signal })
        if (!dialog.open || controller.signal.aborted) return
        const first = entries[0]!
        url = first.url
        protocol = first.protocol
      } else if (
        choice === 'hls' ||
        choice === 'ts' ||
        choice === 'ts-wasm' ||
        choice === 'icy' ||
        choice === 'dash'
      )
        protocol = choice
    } catch (error) {
      if (!dialog.open || controller.signal.aborted) return
      const reading = input.readOnly
      busy(false)
      input.setCustomValidity(
        error instanceof TypeError || error instanceof DOMException
          ? reading
            ? 'Could not load the playlist. Check the URL, network and CORS permissions.'
            : 'Enter a complete HTTP or HTTPS URL.'
          : String((error as Error).message),
      )
      input.reportValidity()
      return
    } finally {
      if (request === controller) request = undefined
    }
    dialog.close()
    open({ source: url, protocol, entries, adaptive })
  }
  return dialog
}
