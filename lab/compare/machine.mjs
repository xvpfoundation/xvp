// The computer that the comparison runs on: what it is, and how busy it is.
import { execFileSync, spawn } from 'node:child_process'
import { cpus, platform, release, totalmem } from 'node:os'

const ask = (command, ...args) => {
  try {
    return execFileSync(command, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] })
  } catch {
    return ''
  }
}

/** Starts to watch the processors. The result gives the share of their time that was
 * in use since then, from 0 to 1. */
export function watchLoad() {
  const add = (values) => values.reduce((a, b) => a + b)
  const read = () => {
    const all = cpus().map(({ times }) => times)
    return [add(all.map(({ idle }) => idle)), add(all.flatMap((times) => Object.values(times)))]
  }
  const [idle, total] = read()
  return () => {
    const [idleNow, totalNow] = read()
    return totalNow > total ? 1 - (idleNow - idle) / (totalNow - total) : 0
  }
}

/** How busy the computer is with other work, over some seconds. */
export async function otherLoad(seconds) {
  const load = watchLoad()
  await new Promise((resolve) => setTimeout(resolve, seconds * 1000))
  return load()
}

/** The programs that use the most processor time now. */
export const busiest = () =>
  ask('ps', '-Aceo', 'pcpu,comm', '-r').split('\n').slice(1, 6).join('\n')

export function describeMachine() {
  const [{ model }] = cpus()
  const mac = platform() === 'darwin'
  const power = mac ? /'(.+?)'/.exec(ask('pmset', '-g', 'batt'))?.[1] : undefined
  return {
    processor: model,
    cores: cpus().length,
    memory: Math.round(totalmem() / 2 ** 30) + ' GB',
    system: mac
      ? 'macOS ' + ask('sw_vers', '-productVersion').trim()
      : `${platform()} ${release()}`,
    power: power ?? 'unknown',
    lowPower: mac ? /lowpowermode\s+1/.test(ask('pmset', '-g')) : undefined,
  }
}

/** Keep a Mac awake for as long as this process runs. */
export function stayAwake() {
  if (platform() !== 'darwin') return
  const awake = spawn('caffeinate', ['-dims', '-w', String(process.pid)], { stdio: 'ignore' })
  awake.on('error', () => {})
  awake.unref()
}
