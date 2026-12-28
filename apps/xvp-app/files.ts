// Which of the files that somebody drops can play, and in what order.

const MEDIA = `
  ivf m4a flac wav opus aiff ape wv tta caf au w64 mkv webm mov ts m4v avi wmv asf flv mpg
  mpeg vob mxf ogv rm rmvb dv nut gxf wtv y4m m2ts 3gp aac ac3 eac3 dts thd mka mpc shn tak
  ofr dsf dff amr spx oga ogg wma ra ram mid midi rmi kar sf2 mod xm s3m it mptm nsf nsfe spc
  vgm vgz gbs hes ay sap kss gym c2 h264 264 h265 hevc obu avs3 vc1 apv m2v mts trp tp divx
  f4v mj2 mve bik bk2 smk roq vqa cin fli flc pva r3d dnxhr dnxhd gif apng webp nuv ism rec
  dvr-ms str thp usm wve`
const SUBTITLES = `
  vtt srt ass ssa ttml dfxp sub sup smi sami scc sbv mpl mpl2 jss aqt pjs psb rt dks mpsub`

const endings = (text: string) => new Set(text.trim().split(/\s+/))
const media = endings(MEDIA)
const subtitles = endings(SUBTITLES)

/** What the browser's file dialog offers. */
export const accept = ['video/*', 'audio/*', ...[...media, ...subtitles].map((it) => '.' + it)]

const ending = ({ name }: File) => name.slice(name.lastIndexOf('.') + 1).toLowerCase()

/** The name of a file for people, without its ending. */
export const nameOf = ({ name }: File) => name.replace(/(?<=.)\.[^.]*$/, '')

/** As a person would list them, so that part 2 comes before part 10. */
const byName = (a: { name: string }, b: { name: string }) =>
  a.name.localeCompare(b.name, undefined, { numeric: true })
export const inOrder = <T extends { name: string }>(files: Iterable<T>) => [...files].sort(byName)

/** Separate what plays from the subtitles, covers and notes that come with it. */
export function sort(files: readonly File[]) {
  const texts = files.filter((file) => subtitles.has(ending(file)))
  const others = files.filter((file) => !texts.includes(file))
  const known = others.filter(
    (file) =>
      /^(audio|video)\//.test(file.type) ||
      (media.has(ending(file)) && !file.type.startsWith('image/')),
  )
  // A name can be wrong. A file that comes alone is worth a try.
  return { media: known.length ? known : others, subtitles: texts }
}

/** The subtitles of one of several videos have its name, and maybe a language after it. */
export function subtitlesOf(video: File, texts: readonly File[], alone: boolean) {
  const name = nameOf(video)
  return texts.filter(
    (text) =>
      alone || (text.name.startsWith(name) && !/^[\p{L}\p{N}]/u.test(text.name.slice(name.length))),
  )
}

/** The files of a drop, and those in its folders. Call it during the event. */
export async function dropped(data: DataTransfer): Promise<File[]> {
  const entries = [...data.items]
    .filter((item) => item.kind === 'file')
    .map((item) => {
      const entry = item.webkitGetAsEntry()
      return entry?.isDirectory ? entry : item.getAsFile()
    })
  return read(entries.filter((entry) => entry !== null))
}

async function read(entries: (File | FileSystemEntry)[]): Promise<File[]> {
  const files: File[] = []
  for (const entry of inOrder(entries)) {
    if (entry instanceof File) files.push(entry)
    else if (entry.isDirectory)
      files.push(...(await read(await list(entry as FileSystemDirectoryEntry))))
    else files.push(await new Promise((...done) => (entry as FileSystemFileEntry).file(...done)))
  }
  return files
}

async function list(folder: FileSystemDirectoryEntry) {
  const reader = folder.createReader()
  const entries: FileSystemEntry[] = []
  for (;;) {
    // A browser hands out a large folder in parts.
    const part = await new Promise<FileSystemEntry[]>((...done) => reader.readEntries(...done))
    if (!part.length) return entries
    entries.push(...part)
  }
}
