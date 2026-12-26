// Runs in a page. Reads the number that `fault-origin.mjs` put into a picture, or
// null if there is none to see.
export function readNumber(video, context) {
  const { videoWidth: width, videoHeight: height } = video
  if (!width) return null
  const [columns, across, down] = [16, 4, 3]
  // The middle of the lowest twelfth.
  context.drawImage(video, 0, height * 0.94, width, height * 0.04, 0, 0, columns * across, down)
  const { data } = context.getImageData(0, 0, columns * across, down)
  const light = (column) => data[4 * (columns * across + column * across + 2)]
  if (light(0) < 180 || light(1) > 70) return null
  let number = 0
  for (let bit = 0; bit < 10; bit++) if (light(bit + 2) > 128) number |= 1 << bit
  return number
}
