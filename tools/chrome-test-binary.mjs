import { createHash } from 'node:crypto'
import { readFile, realpath } from 'node:fs/promises'
import { isAbsolute } from 'node:path'
import { FixtureError } from './browser-fixture.mjs'

// Windows x64 Chrome for Testing 159.0.8154.112. The native ownership
// fixture pins the same file. Never fall back to an installed browser.
export async function testChrome() {
  const path = process.env.LAPRASHIFT_CFT_EXE
  if (process.platform !== 'win32' || !path || !isAbsolute(path) ||
    !/^[a-z]:\\.*\\chrome-win64\\chrome\.exe$/i.test(path) ||
    await realpath(path) !== path ||
    createHash('sha256').update(await readFile(path)).digest('hex') !==
      '4b1329067f1aff5e187ddee67383f26281951f6435569cd5129659b7b429d521') {
    throw new FixtureError('Expected the pinned Windows Chrome for Testing executable')
  }
  return path
}
