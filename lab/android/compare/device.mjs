// What the runner sees and does on the device, all of it from outside of the app.
import { execFile, spawn } from 'node:child_process'
import { createInterface } from 'node:readline'
import { promisify } from 'node:util'

const execute = promisify(execFile)
/** The clock of the kernel for processor time has steps of 10 ms on every Android. */
const TICK = 10

/** The programs of Android that decode and sound for an app, on all versions and from all makers. */
const HELPERS = /^(media|audio)(server|\.)|(\.|^)(c2|omx|audio)\w*[@.-].*service/

export function open(serial, adb = `${process.env.ANDROID_HOME}/platform-tools/adb`) {
  const run = async (...words) =>
    (await execute(adb, ['-s', serial, ...words], { maxBuffer: 64 << 20 })).stdout
  // Many answers are "there is none", with a code of failure. A lost device still fails.
  const shell = (command) => run('shell', `${command}; true`)

  return {
    run,
    shell,

    /** The lines of the test app as objects, from now on. */
    listen(hear) {
      const log = spawn(adb, ['-s', serial, 'logcat', '-v', 'raw', '-T', '1', '-s', 'XvpCompare:I'])
      createInterface({ input: log.stdout }).on('line', (line) => {
        if (line.startsWith('{')) hear(JSON.parse(line))
      })
      return () => log.kill()
    },

    async about() {
      const names =
        'ro.build.version.release ro.build.version.sdk ro.product.model ro.build.fingerprint ro.boot.qemu ro.kernel.qemu'
      const [release, level, model, print, ...isEmulator] = (
        await shell(
          names
            .split(' ')
            .map((it) => `getprop ${it}`)
            .join(';'),
        )
      )
        .split('\n')
        .map((it) => it.trim())
      return { release, level: Number(level), model, print, isEmulator: isEmulator.includes('1') }
    },

    /** The version of an app, which is that of its player. */
    async version(name) {
      return /versionName=(\S+)/.exec(await shell(`dumpsys package ${name}`))?.[1]
    },

    /** Processor time and wakings of the app and its helpers up to now. */
    async work(name) {
      const text = await shell(
        `P=$(pidof ${name}); cat /proc/uptime; echo @; cat /proc/$P/task/*/stat; echo @; grep ctxt /proc/$P/task/*/status; echo @; cat /proc/[0-9]*/stat 2>/dev/null; echo @; head -1 /proc/stat; echo @; ps -A -o PID,NAME`,
      )
      return parseWork(text)
    },

    /** Kilobytes, as Android itself counts them, and those of the processes that decode for the app. */
    async memory(name) {
      const [app, status, list] = (
        await shell(
          `P=$(pidof ${name}); dumpsys meminfo $P; echo @@; cat /proc/$P/status; echo @@; ps -A -o PID,NAME`,
        )
      ).split('@@')
      let decoders = 0
      for (const [id, helper] of parseNames(list))
        if (HELPERS.test(helper))
          decoders += parseMemory(await shell(`dumpsys meminfo ${id}`)).pss ?? 0
      const threads = Number(/^Threads:\s+(\d+)/m.exec(status)?.[1])
      return {
        ...parseMemory(app),
        peak: Number(/^VmHWM:\s+(\d+)/m.exec(status)?.[1]),
        threads,
        decoders,
      }
    },

    /** Whether a track with sound runs for the app. */
    async sounds(name) {
      const [pid, text] = (await shell(`pidof ${name}; echo @@; dumpsys audio`)).split('@@')
      return text
        .split('\n')
        .some((it) => it.includes(`/${pid.trim()} `) && it.includes('state:started'))
    },

    /** The layer of SurfaceFlinger with the pictures of the app. */
    async layer(name) {
      const lines = (await shell('dumpsys SurfaceFlinger --list'))
        .split('\n')
        .filter((it) => it.includes('SurfaceView') && it.includes(name))
      const names = lines.map((it) => /^RequestedLayerState\{(.*?#\d+)/.exec(it)?.[1] ?? it.trim())
      // Newer versions have a frame around the layer that gets the pictures.
      return (
        names.find((it) => it.includes('BLAST')) ??
        names.find((it) => !/Background|Bounds/i.test(it)) ??
        names[0]
      )
    },

    /** When the last 127 pictures of `layer` were on the display, in ns, and the time between two refreshes. */
    async presents(layer) {
      return parsePresents(await shell(`dumpsys SurfaceFlinger --latency '${layer}'`))
    },
  }
}

/** Lines of /proc/…/stat: the name in brackets can hold spaces. */
function stats(text) {
  return text
    .trim()
    .split('\n')
    .flatMap((line) => {
      const [, id, name, rest] = /^(\d+) \((.*)\) (.*)$/.exec(line) ?? []
      if (!id) return []
      const fields = rest.split(' ')
      return [{ id: Number(id), name, ms: (Number(fields[11]) + Number(fields[12])) * TICK }]
    })
}

/** `ps -A -o PID,NAME`. The kernel itself keeps only 15 letters of a name. */
export function parseNames(text) {
  const rows = text.split('\n').map((line) => /^\s*(\d+)\s+(\S+)/.exec(line))
  return new Map(rows.filter(Boolean).map(([, id, name]) => [Number(id), name]))
}

export function parseWork(text) {
  const [uptime, threads, switches, processes, total, list] = text.split('@\n')
  const names = parseNames(list)
  const wakings = new Map()
  for (const line of switches.split('\n')) {
    const [, id, count] = /\/task\/(\d+)\/status:voluntary_ctxt_switches:\s+(\d+)/.exec(line) ?? []
    if (id) wakings.set(Number(id), Number(count))
  }
  const busy = total.trim().split(/\s+/).slice(1).map(Number)
  return {
    seconds: Number(uptime.split(' ')[0]),
    threads: stats(threads).map((it) => ({ ...it, wakings: wakings.get(it.id) ?? 0 })),
    processes: stats(processes).map((it) => ({ ...it, name: names.get(it.id) ?? it.name })),
    // All but idle and waiting for the disk.
    device: (busy[0] + busy[1] + busy[2] + busy[5] + busy[6]) * TICK,
  }
}

/** What happened between two calls of `work`, for one minute. A thread that ended meanwhile is lost, a new one counts. */
export function workBetween(before, after, pid) {
  const minute = 60 / (after.seconds - before.seconds)
  const old = new Map(before.threads.map((it) => [it.id, it]))
  const threads = after.threads
    .map((it) => ({
      name: it.name,
      ms: Math.round((it.ms - (old.get(it.id)?.ms ?? 0)) * minute),
      wakings: Math.round((it.wakings - (old.get(it.id)?.wakings ?? 0)) * minute),
    }))
    .filter((it) => it.ms > 0 || it.wakings > 0)
    .sort((a, b) => b.ms - a.ms || b.wakings - a.wakings)
  const past = new Map(before.processes.map((it) => [it.id, it.ms]))
  const spent = (it) => Math.round((it.ms - (past.get(it.id) ?? 0)) * minute)
  const helpers = after.processes.filter(
    (it) => it.id !== pid && HELPERS.test(it.name) && spent(it) > 0,
  )
  const app = after.processes.find((it) => it.id === pid)
  return {
    cpu: app ? spent(app) : undefined,
    helped: helpers.reduce((sum, it) => sum + spent(it), 0),
    device: Math.round((after.device - before.device) * minute),
    wakings: threads.reduce((sum, it) => sum + it.wakings, 0),
    threads,
    helpers: helpers.map((it) => ({ name: it.name, ms: spent(it) })),
  }
}

/** The table "App Summary" of `dumpsys meminfo`, in kilobytes. */
export function parseMemory(text) {
  const value = (name) => {
    const found = new RegExp(`^\\s*${name}:?\\s+(\\d+)`, 'm').exec(
      text.slice(text.indexOf('App Summary')),
    )
    return found ? Number(found[1]) : undefined
  }
  return {
    pss: value('TOTAL(?: PSS)?'),
    java: value('Java Heap'),
    native: value('Native Heap'),
    code: value('Code'),
    stack: value('Stack'),
    graphics: value('Graphics'),
    other: value('Private Other'),
    system: value('System'),
  }
}

/** The first line is the time between two refreshes, then one line for each picture: wanted, shown, ready. */
export function parsePresents(text) {
  const [refresh, ...lines] = text.trim().split('\n')
  const never = 0x7fffffffffffffffn
  const times = lines
    .map((it) => it.trim().split(/\s+/)[1])
    .filter((it) => it && /^\d+$/.test(it) && BigInt(it) !== 0n && BigInt(it) !== never)
    .map(Number)
  return { refresh: Number(refresh), times }
}
