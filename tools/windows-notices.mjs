// Run after the Windows GNU release build, with its Cargo cache and toolchain.
// See docs/credits.md for the package layout and remaining manual checks.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { lstatSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { basename, dirname, join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

const [mode, directory, ...extra] = process.argv.slice(2)
if (!['--write', '--check'].includes(mode) || !directory || extra.length) {
  throw new Error('Usage: node tools/windows-notices.mjs (--write|--check) <portable-directory>')
}
const root = resolve(import.meta.dirname, '..')
const desktop = join(root, 'apps/desktop')
const portable = resolve(directory)
const target = 'x86_64-pc-windows-gnu'
const read = path => readFileSync(path, 'utf8')
const json = path => JSON.parse(read(path))
const run = (cmd, ...args) => execFileSync(cmd, args, {
  cwd: root, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024, windowsHide: true,
}).trim()
const texts = new Map()
const files = new Map([
  ['LICENSE', readFileSync(join(root, 'LICENSE'))],
  ['credits.txt', readFileSync(join(root, 'docs/credits.md'))],
])

function compare(path, expected) {
  if (!readFileSync(path).equals(Buffer.from(expected))) throw new Error(`Content mismatch: ${basename(path)}`)
}

function addText(title, text) {
  if (!text.trim() || text.includes('\uFFFD')) throw new Error(`Invalid notice: ${title}`)
  if (!texts.has(text)) texts.set(text, [])
  texts.get(text).push(title)
}

function collectNotices(folder, title) {
  const names = readdirSync(folder).filter(name =>
    /^(licen[cs]e|notice|copying|copyright|unlicense|thirdpartynotice)/i.test(name))
  if (!names.length) throw new Error(`Missing notice: ${title}`)
  for (const name of names.sort()) addText(`${title} / ${name}`, read(join(folder, name)))
}

// Vite knows which modules reached the chunks. npm's non-dev closure also
// contains the Vue SFC compiler and other packages absent from the bundle.
const requireDesktop = createRequire(join(desktop, 'package.json'))
const { build } = await import(pathToFileURL(requireDesktop.resolve('vite')))
// Reproduce the exact app bundle when collecting licenses. Only the UTC
// timestamp may come from dist. All emitted files are compared below.
const assets = join(desktop, 'dist/assets')
const bundles = readdirSync(assets).filter(name => /^index-[\w-]+\.js$/.test(name))
if (bundles.length !== 1) throw new Error('Expected one Vite entry bundle')
const stamps = read(join(assets, bundles[0])).match(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g)
if (stamps?.length !== 1 || new Date(stamps[0]).toISOString() !== stamps[0]) {
  throw new Error('Missing or ambiguous desktop build timestamp')
}
const { output } = await build({
  root: desktop, configLoader: 'runner', logLevel: 'silent',
  define: { 'import.meta.env.LAPRASHIFT_BUILT_UTC': JSON.stringify(stamps[0]) },
  build: { write: false, license: { fileName: 'licenses.json' } },
})
const modules = JSON.parse(output.find(item => item.fileName === 'licenses.json').source)
const expected = new Set()
for (const item of output) {
  if (item.fileName === 'licenses.json') continue
  expected.add(item.fileName)
  compare(join(desktop, 'dist', item.fileName), item.type === 'chunk' ? item.code : item.source)
}
const lock = json(join(desktop, 'package-lock.json')).packages
function npmNotice(name, version) {
  const path = `node_modules/${name}`
  const folder = join(desktop, path)
  const pkg = json(join(folder, 'package.json'))
  if (pkg.version !== version || lock[path]?.version !== version) throw new Error(`Check npm lock: ${name}`)
  collectNotices(folder, `${name} ${version}`)
  return `${name} ${version}    ${pkg.license}    https://www.npmjs.com/package/${name}/v/${version}`
}
const frontend = modules.map(({ name, version }) => npmNotice(name, version))
// These two build plugins inject virtual modules outside Vite's license list.
const helpers = ['vite', '@vitejs/plugin-vue'].map(name => npmNotice(name, lock[`node_modules/${name}`].version))
for (const [file, source] of [
  ['vue-LICENSE.txt', 'vue/LICENSE'],
  ['lucide-LICENSE.txt', '@lucide/vue/LICENSE'],
  ['tauri-api-LICENSE.txt', '@tauri-apps/api/LICENSE-MIT'],
]) {
  const bytes = readFileSync(join(desktop, 'node_modules', source))
  compare(join(desktop, 'public', file), bytes)
  compare(join(desktop, 'dist', file), bytes)
  expected.add(file)
  files.set(file, bytes)
}
// Tauri embeds the entire dist tree, including unreferenced stale chunks.
function checkAssets(dir, prefix = '') {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const name = prefix + entry.name
    if (entry.isDirectory()) {
      checkAssets(join(dir, entry.name), name + '/')
    } else if (!entry.isFile() || !expected.delete(name)) {
      throw new Error(`Unexpected frontend file: ${name}`)
    }
  }
}
checkAssets(join(desktop, 'dist'))
if (expected.size) throw new Error('Incomplete frontend output')

// Cargo metadata unifies features across build/normal edges. Use cargo tree
// with resolver v2 to isolate the normal graph of this specific binary build.
const flags = ['--frozen', '--features', 'laprashift/custom-protocol']
const metadata = JSON.parse(run('cargo', 'metadata', ...flags, '--format-version', '1', '--filter-platform', target))
const tree = run('cargo', 'tree', ...flags, '-p', 'laprashift', '--target', target,
  '--edges', 'normal,no-proc-macro', '--prefix', 'none')
const normal = new Set(tree.split(/\r?\n/).map(line => line.split(' ').slice(0, 2).join(' ')))
const crates = metadata.packages.filter(pkg => !metadata.workspace_members.includes(pkg.id))
const native = []
const tools = []
const review = []
for (const pkg of crates) {
  const folder = dirname(pkg.manifest_path)
  const title = `${pkg.name} ${pkg.version}`
  const section = normal.has(`${pkg.name} v${pkg.version}`) ? native : tools
  section.push(`${title}    ${pkg.license}    https://crates.io/crates/${pkg.name}/${pkg.version}`)
  // These archives contain no standalone license file. Pin the exceptional
  // versions so that an upgrade requires another review of the actual archive.
  if (title === 'alloc-stdlib 0.3.0') {
    review.push(`${title} shares the alloc-no-stdlib repository. See its BSD-3-Clause text below.`)
  } else if (title === 'selectors 0.41.0') {
    review.push(`${title} declares MPL-2.0 in lib.rs. See the MPL text under cssparser.`)
  } else if (['webview2-com 0.39.1', 'webview2-com-sys 0.39.1', 'webview2-com-macros 0.8.1'].includes(title)) {
    const { git } = json(join(folder, '.cargo_vcs_info.json'))
    const revision = pkg.name === 'webview2-com-macros'
      ? 'dffa41a8a46d3f5565eefbff2de57d38d399f158' : 'edc2caf886175ccaebe86078c9cfe1ae2a187328'
    if (git.sha1 !== revision) throw new Error(`Recheck the webview2-rs license for ${title}`)
    review.push(`${title} uses the webview2-rs notice from ${pkg.repository}/blob/${revision}/LICENSE`)
  } else {
    collectNotices(folder, title)
  }
  if (pkg.name === 'regex-syntax') {
    const file = 'src/unicode_tables/LICENSE-UNICODE'
    addText(`${title} / ${file}`, read(join(folder, file)))
  }
}
if (!native.length || !frontend.length) throw new Error('Empty production dependency list')

const crateFolder = name => dirname(crates.find(pkg => pkg.name === name).manifest_path)
const header = read(join(crateFolder('libsqlite3-sys'), 'sqlite3/sqlite3.h'))
const [, sqlite] = header.match(/^#define SQLITE_VERSION\s+"([^"]+)"/m)
const [blessing] = header.match(/^\/\*[\s\S]*?^\*\*    May you share freely, never taking more than you give\./m)
addText(`SQLite ${sqlite} / sqlite3.h`, blessing)
const dll = readFileSync(join(crateFolder('webview2-com-sys'), 'x64/WebView2Loader.dll'))
compare(join(portable, 'WebView2Loader.dll'), dll)
const digest = createHash('sha256').update(dll).digest('hex')
if (digest !== '86545b66cdb0603bc26b626fb9ad610cb6e71f28d468f5ea66df23b03dda96d5') {
  throw new Error('Review the WebView2 SDK version and notices for the new loader')
}
for (const [file, sha] of [
  ['webview2-rs.txt', '0dcf41516e608bbcb6cdc5229feb7b86fe4a643b85e7df251133c93408fdac73'],
  ['Microsoft.Web.WebView2.txt', '9995174528dba139ca753d02d8667dbec49f65ab17e65c643a914f2b58cfb4a2'],
]) {
  const notice = read(join(import.meta.dirname, 'notices', file)).replaceAll('\r\n', '\n')
  if (createHash('sha256').update(notice).digest('hex') !== sha) throw new Error(`Unexpected notice: ${file}`)
  addText(file, notice)
}

const rustDocs = join(run('rustc', '--print', 'sysroot'), 'share/doc/rust')
const mingw = process.env.MINGW_RUNTIME_NOTICE || join(root, 'target/local-tools/w64devkit/COPYING.MinGW-w64-runtime.txt')
addText('MinGW-w64 runtime', read(mingw))
for (const file of ['licenses/MIT.txt', 'licenses/Apache-2.0.txt', 'COPYRIGHT-library.html']) {
  addText(`Rust standard library / ${file}`, read(join(rustDocs, file)))
}

const inventory = [
  `LapraShift Windows x64 | ${target} | ${run('rustc', '--version')}`,
  'See credits.txt and the accompanying license files.',
  '', 'JavaScript modules in the Vite output', ...frontend.sort(),
  '', 'Build tools providing the modulepreload polyfill and Vue export helper', ...helpers,
  '', 'Rust normal dependencies (before linker optimization)', ...native.sort(),
  '', 'Additional Rust build dependencies and procedural macros', ...tools.sort(),
  '', `SQLite ${sqlite} bundled through libsqlite3-sys. See the sqlite3.h notice below.`,
  'WebView2Loader.dll x64 1.0.3800.47 (webview2-com-sys)',
  'Copyright Microsoft Corporation. All rights reserved.',
  `SHA-256 ${digest}`,
  'Microsoft SDK terms: https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47/License',
  '', 'Crate archives without standalone license files', ...review.sort(),
  '', 'License texts and acknowledgements (identical texts grouped together)',
]
for (const [text, names] of texts) inventory.push('', ...names.sort().map(name => `--- ${name} ---`), text)
files.set('THIRD-PARTY.txt', Buffer.from(inventory.join('\n') + '\n'))
for (const [file, expected] of files) {
  const path = join(portable, file)
  const stat = lstatSync(path, { throwIfNoEntry: false })
  if (stat && (!stat.isFile() || stat.nlink !== 1)) throw new Error(`Expected regular file: ${basename(path)}`)
  if (mode === '--write') writeFileSync(path, expected)
  compare(path, expected)
}
console.log(`Verified ${files.size} files and WebView2Loader.dll. Vite modules: ${frontend.length}, helpers: ${helpers.length}. Rust normal: ${native.length}, build: ${tools.length}.`)
console.log('Review artwork permissions before public distribution.')
