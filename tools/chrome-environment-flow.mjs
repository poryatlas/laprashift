// Local-only routing and persistence experiment, without extensions or CDP.
import { execFile } from 'node:child_process'
import { createServer } from 'node:http'
import { lstat, mkdtemp, realpath, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { basename, dirname, join } from 'node:path'
import { promisify } from 'node:util'
import { FixtureError, runFixture } from './browser-fixture.mjs'
import { testChrome } from './chrome-test-binary.mjs'

await runFixture(async () => {
  const browser = await testChrome()
  const temp = await realpath(tmpdir())
  const root = await mkdtemp(join(temp, 'LapraShift-route-'))
  const original = await lstat(root, { bigint: true })
  const hits = []
  const servers = []
  async function listener(label) {
    const server = createServer((req, res) => {
      const url = new URL(req.url, origin)
      if (url.origin !== origin || !/^\/(write|read|offline)\/[AB]$/.test(url.pathname)) {
        res.writeHead(404).end()
        return
      }
      hits.push(label + url.pathname)
      const value = url.pathname.endsWith('/A') ? 'A' : 'B'
      res.writeHead(200, { 'Content-Type': 'text/html', 'Cache-Control': 'no-store' })
      res.end('<body><script>' +
        (url.pathname.startsWith('/write/') ? 'localStorage.setItem("sample", "' + value + '");' : '') +
        'document.body.textContent = "' + label + '-"+localStorage.getItem("sample")</script></body>')
    })
    // Never tunnel a request or forward anything to another host.
    server.on('connect', (_, socket) => socket.destroy())
    await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve))
    servers.push(server)
    return server.address().port
  }
  let origin
  try {
    origin = 'http://route.test:' + await listener('direct')
    const first = await listener('one')
    const second = await listener('two')
    async function visit(id, mode, port, expected) {
      const { stdout } = await promisify(execFile)(browser, [
        '--headless=new', '--dump-dom', '--no-first-run', '--no-default-browser-check',
        '--disable-background-mode', '--disable-background-networking', '--disable-component-update',
        '--disable-extensions', '--disable-sync', '--user-data-dir=' + join(root, id),
        '--host-resolver-rules=MAP route.test 127.0.0.1, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
        port ? '--proxy-server=http://127.0.0.1:' + port : '--no-proxy-server',
        origin + '/' + mode + '/' + id,
      ], { cwd: root, windowsHide: true, timeout: 30000, maxBuffer: 2 ** 21 })
      // On a failed navigation Chrome for Testing can exit successfully
      // without serializing a DOM. Check the origin server as ground truth
      // and prove it is reachable on both sides of this negative test.
      if (expected ? !stdout.includes('<body>' + expected + '-' + id + '</body>') :
        stdout.trim() && !stdout.includes('ERR_PROXY_CONNECTION_FAILED')) {
        const reason = stdout.match(/ERR_[A-Z_]+/)?.[0] ?? 'no error code'
        throw new FixtureError('Unexpected result for synthetic ' + id + ' ' + mode + ' (' + reason + ', ' + stdout.length + ' characters, ' + hits.length + ' requests)')
      }
    }
    const pair = async (...tasks) => {
      for (const result of await Promise.allSettled(tasks)) if (result.status === 'rejected') throw result.reason
    }
    await pair(visit('A', 'write', first, 'one'), visit('B', 'write', second, 'two'))
    await pair(visit('A', 'read', second, 'two'), visit('B', 'read', first, 'one'))
    await visit('A', 'read', null, 'direct')
    await new Promise(resolve => servers[1].close(resolve))
    await visit('A', 'offline', first, null)
    await visit('A', 'read', null, 'direct')
    const expected = ['one/write/A', 'two/write/B', 'two/read/A', 'one/read/B', 'direct/read/A', 'direct/read/A']
    if (hits.sort().join() !== expected.sort().join()) throw new FixtureError('Wrong synthetic listener received a request')
    console.log(JSON.stringify({ profiles: 2, matched: hits.length, switched: true, offlineFallback: false }))
  } finally {
    for (const server of servers) if (server.listening) server.close()
    const current = await lstat(root, { bigint: true })
    if (dirname(root) !== temp || !/^LapraShift-route-[a-zA-Z0-9]{6}$/.test(basename(root))
      || !current.isDirectory() || current.isSymbolicLink() || current.ino !== original.ino
      || current.dev !== original.dev || await realpath(root) !== root) throw new FixtureError('Unexpected test directory')
    await rm(root, { recursive: true, maxRetries: 8, retryDelay: 200 })
  }
})
