import { execFileSync } from 'node:child_process'

// The player keeps about twelve seconds ahead and everything it has read. A
// check that needs a seek to fetch data repeats the six-second movie for a
// minute and seeks past what the player holds. Stamps start over every 6 s.
export function minuteMovie(source, file) {
  const input = ['-nostdin', '-y', '-v', 'error', '-stream_loop', '9', '-i', source]
  const picture = ['-vf', 'setpts=N/24/TB', '-t', '60', '-c:v', 'libx264', '-g', '24']
  execFileSync('ffmpeg', [...input, ...picture, '-c:a', 'aac', '-movflags', '+faststart', file])
  return file
}
