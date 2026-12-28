import init, { Download, Offline, state_name } from '../generated/downloads.js'
import { XvpError, type ErrorCode } from './errors'
import { Folder, removeFolder } from './folder'
import { receiveAuthorization, type Found, type RequestPolicy } from './requests'
import type { DownloadState } from './sdk'
import { abortable } from './signals'
import { reason, Transfer, type Progress } from './transfer'

/** What the application asked for, as the folder of a download keeps it. */
export type Entry = {
  id: string
  /** The address that a player opens. */
  source: string
  /** Where to load from, which can get another token. */
  address: string
  wishes: { maxHeight?: number; audio: string[]; subtitles: string[]; highDynamicRange: boolean }
  /** Milliseconds since 1970, for the order. */
  added: number
  paused: boolean
  /** How far it was when it last stopped. */
  progress: Progress
}

export type Protocol = 'file' | 'hls' | 'dash'

/** What changed about a download. */
export type News = {
  /** The number of the last request that this knows of. The page ignores what is older. */
  turn: number
  state?: DownloadState
  progress?: Progress
  protocol?: Protocol
  /** What the application asked for by now, if another page changed that. */
  entry?: Entry
  error?: { code: ErrorCode; message: string; status?: number; retryAfter?: number }
}

type Policies = (RequestPolicy | undefined)[]

/** What the page asks for. Each request gets one answer. For `add`, `start`, `pause` and `move`
 * that is the entry as it is on the disk, or nothing if another page removed the download. */
export type Request =
  | { do: 'open'; module: string; name: string }
  | { do: 'network'; online: boolean }
  | { do: 'add'; entry: Entry }
  /** `unpause` is false if nobody asked for it, but it goes on by itself. */
  | { do: 'start'; id: string; unpause: boolean; policies: Policies; ports: MessagePort[] }
  | { do: 'pause'; id: string }
  | { do: 'move'; id: string; address: string }
  | { do: 'remove'; id: string }
  | { do: 'find'; id: string; address: string; first: number; last?: number }
  | { do: 'plays'; question: number; answers: Uint8Array }

export type Reply =
  | { call: number; answer?: unknown; error?: News['error'] }
  | { id: string; news: News }
  | { question: number; formats: string[] }

/** What the application asked for is in a file with this name. No file of a plan has it. */
const ENTRY = '_entry'

/** How often to look whether there is a network again, in milliseconds. */
const OFFLINE = 1000

const pause = (time: number) => new Promise((resolve) => setTimeout(resolve, time))
const send = (reply: Reply) => postMessage(reply)

let library: string
let online = navigator.onLine
let root: FileSystemDirectoryHandle
/** Reaches the other pages with the same downloads. */
let others: BroadcastChannel
const items = new Map<string, Item>()
const questions = new Map<number, (answers: Uint8Array) => void>()
let asked = 0

/** Find out what the browser plays. Only the page can tell in every browser. */
function ask(formats: string[]) {
  const { promise, resolve } = Promise.withResolvers<Uint8Array>()
  questions.set(++asked, resolve)
  send({ question: asked, formats })
  return promise
}

/** The end of the last download in the line. */
let lineEnd: Promise<unknown> = Promise.resolve()
/** One download after the other, so that the first one is complete as early as possible. */
async function inTurn<T>(signal: AbortSignal, task: () => Promise<T>) {
  const before = lineEnd
  const { promise, resolve } = Promise.withResolvers<void>()
  lineEnd = promise
  try {
    await abortable(before, signal)
    return await task()
  } finally {
    void before.then(() => resolve())
  }
}

/** Look at the folders or at an entry, or change them, while no other page does. */
const alone = <T>(task: () => Promise<T>) => navigator.locks.request(library, task)

/** The name of a folder. An identifier can have any characters and any length. */
async function folderName(id: string) {
  const sum = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(id))
  return Array.from(new Uint8Array(sum), (byte) => byte.toString(16).padStart(2, '0')).join('')
}

const plain = (error: unknown): News['error'] => {
  const { code, message, status, retryAfter } = reason(error) as XvpError
  return { code: code ?? 'media', message, status, retryAfter }
}

/** What a folder is for. Nothing if the page ended before it was written, or if it is damaged. */
async function readEntry(folder: Folder) {
  const body = await folder.read(ENTRY)
  try {
    return body && (JSON.parse(new TextDecoder().decode(body)) as Entry)
  } catch {
    return undefined
  }
}

const writeEntry = (folder: Folder, entry: Entry) =>
  folder.write(ENTRY, new TextEncoder().encode(JSON.stringify(entry)))

/** Tell the other pages what became of a download: another entry, or none. */
const announce = (id: string, entry?: Entry) => others.postMessage({ id, entry })

/** A download as this page knows it. What the application asked for can change in any page, so
 * that is only on the disk. */
class Item {
  private name!: string
  private folder?: Folder
  private offline?: Offline
  private run?: { stop: AbortController; policies: Policies; interrupted: Promise<boolean> }
  private turn = 0

  constructor(
    private readonly id: string,
    /** What a new one is for. */
    private readonly wanted?: Entry,
    /** What was asked for is done in its order, also after the end of one with the same name. */
    private line: Promise<unknown> = Promise.resolve(),
  ) {}

  /** Settles when everything is done that was asked for so far. */
  get idle() {
    return this.line
  }

  /** Do something when everything before is done. */
  after<T>(task: () => Promise<T>) {
    const done = this.line.then(task)
    this.line = done.catch(() => {})
    return done
  }

  /** Take a folder that is on the disk. Returns what a page has to know first. */
  async open(name: string, folder: Folder, entry: Entry) {
    this.name = name
    this.folder = folder
    await this.look()
    if (!this.offline) return { entry }
    const progress = entire(this.offline)
    return { entry: { ...entry, progress }, protocol: this.offline.protocol() }
  }

  /** The folder. Without room for it, the next request tries again. */
  private async made() {
    return (this.folder ??= await this.make(this.wanted!))
  }

  /** Make a folder, or go on with the one that another page made meanwhile. */
  private async make(wanted: Entry) {
    this.name = await folderName(this.id)
    const { address } = wanted
    return alone(async () => {
      const folder = new Folder(await root.getDirectoryHandle(this.name, { create: true }))
      const kept = await readEntry(folder)
      const entry = kept ? { ...kept, address, paused: false } : wanted
      await writeEntry(folder, entry)
      if (kept && kept.address !== address) announce(this.id, entry)
      return folder
    })
  }

  /** What is on the disk now. Nothing if another page removed it. */
  async read() {
    const folder = await this.made()
    return alone(() => readEntry(folder))
  }

  /** Change what is on the disk now, not what this page saw last. */
  private async edit(change: Partial<Entry>) {
    const folder = await this.made()
    return alone(async () => {
      const kept = await readEntry(folder)
      if (!kept) return undefined
      const entry = { ...kept, ...change }
      await writeEntry(folder, entry)
      return entry
    })
  }

  /** Look whether everything is there. Returns the state of the plan. */
  private async look() {
    const state = await this.folder!.read(state_name())
    this.offline = state && Offline.read(state)
    return state
  }

  private tell(news: Omit<News, 'turn'>) {
    send({ id: this.id, news: { turn: this.turn, ...news } })
  }

  async start(turn: number, unpause: boolean, policies: Policies, ports: MessagePort[]) {
    this.turn = turn
    ports.forEach((port, i) => receiveAuthorization(policies[i]!, port))
    const kept = await this.read()
    const entry = kept?.paused && unpause ? await this.edit({ paused: false }) : kept
    if (entry) this.begin(policies)
    return entry
  }

  private begin(policies: Policies) {
    const stop = new AbortController()
    this.run = { stop, policies, interrupted: this.go(stop, policies) }
  }

  /** Load everything while no other page does. Returns whether it was stopped before its end. */
  private async go(stop: AbortController, policies: Policies) {
    const { signal } = stop
    let work: Promise<DownloadState> | undefined
    const task = () => (work = inTurn(signal, () => this.load(signal, policies)))
    let news: Omit<News, 'turn'> | undefined
    try {
      const state = await navigator.locks.request(library + '/' + this.name, { signal }, task)
      news = { state, protocol: this.offline?.protocol() }
    } catch (error) {
      // Another page takes the lock away to delete everything.
      const stolen = error instanceof DOMException && error.name === 'AbortError'
      if (!signal.aborted)
        news = stolen ? { state: 'removed' } : { state: 'error', error: plain(error) }
    }
    stop.abort()
    await work?.catch(() => {})
    this.run = undefined
    if (news?.state === 'removed') this.forget()
    if (news) this.tell(news)
    return !news
  }

  /** Returns what became of it, if nothing goes wrong. */
  private async load(signal: AbortSignal, policies: Policies): Promise<DownloadState> {
    for (;;) {
      // Another page can have removed, paused or finished it, while this one waited.
      const entry = await this.read()
      if (!entry) return 'removed'
      const state = await this.look()
      if (this.offline) {
        this.tell({ progress: entire(this.offline) })
        return 'complete'
      }
      if (entry.paused) return 'paused'
      this.tell({ state: 'running' })
      try {
        await this.transfer(entry, state, signal, policies)
        await this.look()
        return 'complete'
      } catch (error) {
        const lost = error instanceof XvpError && ['network', 'timeout'].includes(error.code)
        if (!lost || online) throw error
      }
      this.tell({ state: 'waiting' })
      while (!online) await abortable(pause(OFFLINE), signal)
    }
  }

  private async transfer(
    { source, address, wishes, progress }: Entry,
    state: Uint8Array | undefined,
    signal: AbortSignal,
    policies: Policies,
  ) {
    const folder = this.folder!
    const known = state && Download.read(state)
    const { maxHeight, audio, subtitles, highDynamicRange } = wishes
    const plan = known ?? new Download(source, maxHeight, audio, subtitles, highDynamicRange)
    const tell = (now: Progress) => {
      progress = now
      this.tell({ progress })
    }
    try {
      plan.renew(address)
      // Another page can change the entry. The plan must not delete a draft of it.
      for (const [name, bytes] of await alone(() => folder.list()))
        if (!name.endsWith(ENTRY)) plan.found(name, bytes)
      await new Transfer(plan, folder, [...policies], ask, tell).run(signal)
    } finally {
      plan.free()
      // Whoever gets the lock next reads how far it is.
      await this.edit({ progress }).catch(() => {})
    }
  }

  /** Returns whether there was something to stop. */
  private async stop() {
    const { run } = this
    run?.stop.abort()
    return run?.interrupted
  }

  async pause(turn: number) {
    let entry
    try {
      // The next page in the line for the lock has to read it.
      entry = await this.edit({ paused: true })
    } finally {
      await this.stop()
      this.turn = turn
    }
    if (this.offline) this.tell({ state: 'complete', protocol: this.offline.protocol() })
    if (entry) announce(this.id, entry)
    return entry
  }

  /** Load from another address from now on. */
  async move(turn: number, address: string) {
    await this.stop()
    this.turn = turn
    const entry = await this.edit({ address })
    if (entry) announce(this.id, entry)
    return entry
  }

  /** Another page changed or removed it. */
  async follow(entry?: Entry) {
    const policies = this.run?.policies
    const stopped = await this.stop()
    if (!entry) {
      this.forget()
      this.tell({ state: 'removed' })
    } else {
      this.tell({ entry })
      // It reads from the disk whether it may go on, and from where.
      if (policies && stopped) this.begin(policies)
    }
  }

  private forget() {
    if (items.get(this.id) === this) items.delete(this.id)
  }

  async remove() {
    await this.stop()
    // Another page that still loads it learns from this that it has to stop.
    await navigator.locks.request(library + '/' + this.name, { steal: true }, () =>
      alone(() => removeFolder(root, this.name)),
    )
    this.forget()
    announce(this.id)
  }

  async find(address: string, first: number, last?: number): Promise<Found | undefined> {
    const found = this.offline?.find(address, first, last)
    if (!found) return undefined
    const { names, bounds, total } = found
    found.free()
    const parts = names.map(async (name, i) =>
      (await this.folder!.file(name)).slice(bounds[2 * i], bounds[2 * i + 1]),
    )
    return { blob: new Blob(await Promise.all(parts)), total }
  }
}

const entire = (offline: Offline): Progress => {
  const bytes = offline.bytes()
  return { bytes, total: bytes, fraction: 1 }
}

/** The private files of the origin. A page without HTTPS has none, nor do some private windows. */
async function storage() {
  try {
    return await navigator.storage.getDirectory()
  } catch (cause) {
    throw new XvpError('unsupported', 'This browser keeps no files for this page.', { cause })
  }
}

/** Find the downloads that are on the disk, the oldest first. */
async function open(module: string, name: string) {
  await init({ module_or_path: module })
  library = 'xvp-downloads/' + name
  const all = await (await storage()).getDirectoryHandle('xvp-downloads', { create: true })
  root = await all.getDirectoryHandle(await folderName(name), { create: true })
  others = new BroadcastChannel(library)
  others.onmessage = ({ data }: MessageEvent<{ id: string; entry?: Entry }>) => {
    const item = items.get(data.id)
    void item?.after(() => item.follow(data.entry))
  }
  const found = await alone(async () => {
    const names: string[] = []
    for await (const folder of root.keys()) names.push(folder)
    // One that cannot be read does not keep the page from the others.
    return Promise.all(names.map((folder) => openItem(folder).catch(() => undefined)))
  })
  return found.filter((item) => !!item).sort((a, b) => a.entry.added - b.entry.added)
}

async function openItem(name: string) {
  const folder = new Folder(await root.getDirectoryHandle(name))
  const entry = await readEntry(folder)
  // The page ended while it began this one, or while it removed it.
  if (!entry) return removeFolder(root, name)
  const item = new Item(entry.id)
  const answer = await item.open(name, folder, entry)
  items.set(entry.id, item)
  return answer
}

function handle(request: Request, turn: number): unknown {
  if (request.do === 'network') {
    online = request.online
    return
  }
  if (request.do === 'open') return open(request.module, request.name)
  if (request.do === 'plays') {
    questions.get(request.question)?.(request.answers)
    questions.delete(request.question)
    return undefined
  }
  if (request.do === 'add') {
    const { entry } = request
    const item = new Item(entry.id, entry, items.get(entry.id)?.idle)
    items.set(entry.id, item)
    return item.after(() => item.read())
  }
  const item = items.get(request.id)
  return item?.after(async (): Promise<unknown> => {
    switch (request.do) {
      case 'start':
        return item.start(turn, request.unpause, request.policies, request.ports)
      case 'pause':
        return item.pause(turn)
      case 'move':
        return item.move(turn, request.address)
      case 'remove':
        return item.remove()
      case 'find':
        return item.find(request.address, request.first, request.last)
    }
  })
}

self.onmessage = async ({ data }: MessageEvent<{ call: number; request: Request }>) => {
  const { call, request } = data
  try {
    send({ call, answer: await handle(request, call) })
  } catch (error) {
    send({ call, error: plain(error) })
  }
}
