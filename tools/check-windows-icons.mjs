// Compare the current Windows build inputs with the two staged executables.
// This checks packaging consistency only. See docs/credits.md for artwork review.
import { readFileSync, readdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

const desktop = resolve(import.meta.dirname, '../apps/desktop')

export function iconFrames(ico) {
  if (ico.length < 6 || ico.readUInt32LE(0) !== 0x10000) throw Error('Invalid ICO header')
  const count = ico.readUInt16LE(4)
  const end = 6 + 16 * count
  if (!count || end > ico.length) throw Error('Invalid ICO directory')
  const frames = []
  for (let pos = 6; pos < end; pos += 16) {
    const length = ico.readUInt32LE(pos + 8)
    const offset = ico.readUInt32LE(pos + 12)
    if (!length || offset < end || offset + length > ico.length) throw Error('Invalid ICO frame')
    const size = (ico[pos] || 256) + 'x' + (ico[pos + 1] || 256)
    frames.push({ size, data: ico.subarray(offset, offset + length) })
  }
  return frames
}

export function checkIcons(packageDir, source = desktop) {
  const native = join(source, 'src-tauri')
  const frames = iconFrames(readFileSync(join(native, 'icons/icon.ico')))
  const svg = readFileSync(join(native, 'icon.svg'))
  const assets = join(source, 'dist/assets')
  const matches = readdirSync(assets).filter(name =>
    name.endsWith('.svg') && readFileSync(join(assets, name)).equals(svg))
  if (!svg.length || matches.length !== 1) throw Error('Expected one matching desktop SVG in dist/assets')
  for (const file of ['LapraShift.exe', 'laprashift-chrome.exe']) {
    const binary = readFileSync(join(packageDir, file))
    for (const { size, data } of frames) {
      if (!binary.includes(data)) throw Error(file + ' is missing the current ICO frame ' + size)
    }
    if (file === 'LapraShift.exe' && !binary.includes('assets/' + matches[0])) {
      throw Error('LapraShift.exe does not reference the current frontend icon')
    }
  }
  return { frontend: matches[0], frames: frames.map(frame => frame.size) }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (process.argv.length !== 3) throw Error('Usage: node tools/check-windows-icons.mjs <portable-directory>')
  console.log(checkIcons(process.argv[2]))
  console.log('Both executables match the ICO. Review the actual artwork separately.')
}
