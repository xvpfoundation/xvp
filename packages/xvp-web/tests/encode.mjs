import { execFileSync } from 'node:child_process'

/**
 * Make a test file with FFmpeg. Its encoder for DTS sometimes writes outside of its
 * memory and dies. That says nothing about XVP, so try again. An error that FFmpeg
 * reports by itself still counts.
 */
export function encode(args, options) {
  for (let left = 8; ; left--)
    try {
      return execFileSync('ffmpeg', ['-v', 'error', '-nostdin', '-y', ...args], options)
    } catch (error) {
      if (!left || !['SIGBUS', 'SIGSEGV', 'SIGABRT', 'SIGTRAP'].includes(error.signal)) throw error
    }
}
