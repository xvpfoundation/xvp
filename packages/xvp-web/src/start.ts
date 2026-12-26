/** What XVP asks a server for first, 8 MiB. That holds the index of a long film and its first
 * pictures. An open end would cost visitors more: some browsers take all of a file that they can
 * get, before anybody reads it. */
export const START_OF_FILE = 'bytes=0-8388607'
