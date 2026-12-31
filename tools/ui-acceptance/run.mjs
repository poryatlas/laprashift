// Windows + Node 24. Run after npm ci in apps/desktop.
import { FixtureError, runFixture } from '../browser-fixture.mjs'
import { testChrome } from '../chrome-test-binary.mjs'
import { execFile } from 'node:child_process'
import { existsSync } from 'node:fs'
import { lstat, mkdtemp, realpath, rm, writeFile } from 'node:fs/promises'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { basename, dirname, join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { promisify } from 'node:util'

await runFixture(async () => {
  const desktop = fileURLToPath(new URL('../../apps/desktop/', import.meta.url))
  const require = createRequire(join(desktop, 'package.json'))
  const { build } = require('vite')
  const { default: vue } = require('@vitejs/plugin-vue')
  const browser = process.env.LAPRASHIFT_CFT_EXE ? await testChrome() : [process.env['ProgramFiles(x86)'], process.env.ProgramFiles]
    .filter(Boolean).map(root => join(root, 'Microsoft/Edge/Application/msedge.exe')).find(existsSync)
  if (!browser) throw new FixtureError('Install Microsoft Edge or provide the pinned Chrome for Testing')

  // Keep all test-only imports and generated files out of the production build.
  const { output } = await build({
    root: desktop, plugins: [vue()], configFile: false, publicDir: false, logLevel: 'error',
    resolve: { dedupe: ['vue', '@tauri-apps/api'] },
    build: {
      write: false, assetsInlineLimit: Infinity, cssCodeSplit: false,
      rolldownOptions: {
        input: fileURLToPath(new URL('fixture.js', import.meta.url)),
        output: { format: 'iife' },
      },
    },
  })
  const temp = await realpath(tmpdir())
  const directory = await mkdtemp(join(temp, 'LapraShift-ui-'))
  const original = await lstat(directory, { bigint: true })
  try {
    const html = join(directory, 'index.html')
    const css = output.find(file => file.fileName.endsWith('.css')).source
    const script = output.find(file => file.type === 'chunk' && file.isEntry).code
    await writeFile(join(directory, 'fixture.js'), script)
    await writeFile(join(directory, 'fixture.css'), css)
    await writeFile(html, `<!doctype html><meta charset="utf-8">
      <pre id="report"></pre>
      <iframe width="1120" height="790" srcdoc='<!doctype html><html lang="zh-CN">
        <link rel="stylesheet" href="fixture.css"><div id="app"></div>
        <script>window.onerror = (message, file, line, column) => {
          parent.document.getElementById("report").textContent = encodeURIComponent(JSON.stringify({
            ok: false, errors: ["Fixture error at " + line + "/" + column]
          }))
        }</script><script src="fixture.js"></script></html>'></iframe>`)
    for (const scale of [1, 1.5, 2]) {
      const { stdout } = await promisify(execFile)(browser, [
        '--force-device-scale-factor=' + scale,
        '--headless=new', '--dump-dom', '--no-first-run', '--no-default-browser-check',
        '--disable-background-mode', '--disable-background-networking', '--disable-component-update',
        '--disable-extensions', '--disable-sync', '--host-resolver-rules=MAP * ~NOTFOUND',
        '--user-data-dir=' + join(directory, 'profile-' + scale), pathToFileURL(html).href,
      ], { cwd: directory, windowsHide: true, timeout: 60_000 })
      const report = stdout.match(/<pre id="report">([^<]+)<\/pre>/)?.[1]
      if (!report) throw new FixtureError('Browser returned no UI test report (' + stdout.length + ' characters)')
      const result = JSON.parse(decodeURIComponent(report))
      console.log(JSON.stringify(result, null, 2))
      if (!result.ok || result.scale !== scale) process.exitCode = 1
    }
  } finally {
    const stat = await lstat(directory, { bigint: true })
    if (dirname(directory) !== temp || !/^LapraShift-ui-[a-zA-Z0-9]{6}$/.test(basename(directory))
      || !stat.isDirectory() || stat.isSymbolicLink() || stat.ino !== original.ino || stat.dev !== original.dev
      || await realpath(directory) !== directory) throw new FixtureError('Unexpected temporary folder. Check the UI fixture cleanup instructions.')
    await rm(directory, { recursive: true, maxRetries: 8, retryDelay: 200 })
  }
})
