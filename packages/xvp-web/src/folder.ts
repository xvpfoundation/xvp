/** What a file can do in a worker. The types of the DOM leave that out. */
interface OpenFile {
  write(block: Uint8Array, options: { at: number }): number
  truncate(size: number): void
  flush(): void
  close(): void
}
type WorkerFile = FileSystemFileHandle & {
  createSyncAccessHandle(): Promise<OpenFile>
  move(folder: FileSystemDirectoryHandle, name: string): Promise<void>
}

const missing = (error: unknown) => error instanceof DOMException && error.name === 'NotFoundError'

/** A file that is not complete yet. Its name says so until it is. */
export class Draft {
  length = 0

  private constructor(
    private readonly folder: FileSystemDirectoryHandle,
    private readonly name: string,
    private readonly handle: WorkerFile,
    private readonly file: OpenFile,
  ) {}

  static async open(folder: FileSystemDirectoryHandle, name: string) {
    // The planner gives no name that begins like this.
    const handle = (await folder.getFileHandle('_' + name, { create: true })) as WorkerFile
    const file = await handle.createSyncAccessHandle()
    const draft = new Draft(folder, name, handle, file)
    file.truncate(0)
    return draft
  }

  write(block: Uint8Array) {
    const count = this.file.write(block, { at: this.length })
    this.length += count
    // Not every browser throws when there is no room.
    if (count < block.length) throw new DOMException('The disk is full.', 'QuotaExceededError')
  }

  /** Give it its name once all of it is on the disk. */
  async finish() {
    this.file.flush()
    this.close()
    await this.handle.move(this.folder, this.name)
  }

  close() {
    this.file.close()
  }
}

/** The files of one download in the private file system of the origin. Before Safari 26, only
 * a worker can write there. */
export class Folder {
  constructor(private readonly handle: FileSystemDirectoryHandle) {}

  draft(name: string) {
    return Draft.open(this.handle, name)
  }

  async write(name: string, body: Uint8Array) {
    const draft = await this.draft(name)
    try {
      draft.write(body)
      await draft.finish()
    } finally {
      draft.close()
    }
  }

  async file(name: string) {
    const handle = await this.handle.getFileHandle(name)
    return handle.getFile()
  }

  /** What a small file holds, if there is one. */
  async read(name: string) {
    try {
      return new Uint8Array(await (await this.file(name)).arrayBuffer())
    } catch (error) {
      if (missing(error)) return undefined
      throw error
    }
  }

  /** The names of all files, with their lengths. */
  async list() {
    const files: Promise<[string, number]>[] = []
    for await (const [name, handle] of this.handle.entries())
      if (handle.kind === 'file')
        files.push((handle as FileSystemFileHandle).getFile().then(({ size }) => [name, size]))
    return Promise.all(files)
  }

  async remove(name: string) {
    await this.handle.removeEntry(name).catch((error) => {
      if (!missing(error)) throw error
    })
  }
}

/** Delete the folder of a download. Another page can still have a file of it open for a moment. */
export async function removeFolder(root: FileSystemDirectoryHandle, name: string) {
  for (let tries = 1; ; tries++) {
    try {
      return await root.removeEntry(name, { recursive: true })
    } catch (error) {
      if (missing(error)) return
      if (tries === 50) throw error
    }
    await new Promise((resolve) => setTimeout(resolve, 100))
  }
}
