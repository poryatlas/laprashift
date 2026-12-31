import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { checkIcons, iconFrames } from './check-windows-icons.mjs'

function sample() {
  const ico = Buffer.alloc(46)
  ico.writeUInt16LE(1, 2)
  ico.writeUInt16LE(2, 4)
  for (const [i, size] of [16, 256].entries()) {
    const pos = 6 + 16 * i
    ico[pos] = ico[pos + 1] = size % 256
    ico.writeUInt32LE(4, pos + 8)
    ico.writeUInt32LE(38 + i * 4, pos + 12)
  }
  ico.write('abcdwxyz', 38)
  return ico
}

test('malformed or missing ICO data cannot pass a byte comparison', () => {
  assert.throws(() => iconFrames(Buffer.alloc(0)), /header/)
  assert.throws(() => iconFrames(sample().subarray(0, 20)), /directory/)
  assert.throws(() => iconFrames(sample().subarray(0, 45)), /frame/)
  const empty = sample()
  empty.writeUInt32LE(0, 14)
  assert.throws(() => iconFrames(empty), /frame/)
})

test('a stale connector, launcher or SVG is detected independently', t => {
  const root = mkdtempSync(join(tmpdir(), 'laprashift-icons-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  const write = (file, value) => writeFileSync(join(root, file), value)
  for (const dir of ['src-tauri/icons', 'dist/assets']) mkdirSync(join(root, dir), { recursive: true })
  write('src-tauri/icons/icon.ico', sample())
  write('src-tauri/icon.svg', '<svg/>')
  write('dist/assets/icon-A.svg', '<svg/>')
  write('LapraShift.exe', 'wxyz:assets/icon-A.svg:abcd')
  write('laprashift-chrome.exe', 'abcd:wxyz')
  const check = () => checkIcons(root, root)
  assert.deepEqual(check().frames, ['16x16', '256x256'])
  write('laprashift-chrome.exe', 'abcd')
  assert.throws(check, /laprashift-chrome\.exe.*256x256/)
  write('laprashift-chrome.exe', 'wxyz:abcd')
  write('LapraShift.exe', 'wxyz:assets/icon-A.svg')
  assert.throws(check, /LapraShift\.exe.*16x16/)
  write('LapraShift.exe', 'wxyz:assets/icon-B.svg:abcd')
  assert.throws(check, /frontend icon/)
  write('dist/assets/icon-A.svg', '<svg>old</svg>')
  assert.throws(check, /desktop SVG/)
})
