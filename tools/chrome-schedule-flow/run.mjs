// Temporary, random native messaging registration. No DevTools.
import { FixtureError, runFixture } from "../browser-fixture.mjs";
import { readReport, readProgress } from "./diagnostics.mjs";
import { fileURLToPath } from "node:url";
import { spawn, execFileSync } from "node:child_process";
import { once } from "node:events";
import { existsSync } from "node:fs";
import { cp, lstat, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";

await runFixture(async () => {
  const [browserPath, unit, binaries, mode = "quick"] = process.argv.slice(2);
  const popup = mode === "popup";
  const reconnect = popup || ["windows", "tabs"].includes(mode);
  const testName = reconnect ? "chrome::tests::isolated_cft_reconnect" : "chrome::schedule::acceptance::isolated_cft_schedule";
  const tag = reconnect ? "LINK" : "SOAK";
  const chrome = await realpath(browserPath);
  if (process.platform !== "win32" || !/[\\/]chrome-win64[\\/]chrome\.exe$/i.test(chrome) ||
      !(reconnect || ["quick", "realtime", "hour"].includes(mode))) throw new FixtureError("Expected extracted Chrome for Testing on Windows");
  const parent = await realpath(tmpdir());
  const root = await mkdtemp(join(parent, "LapraShift-soak-"));
  const created = await lstat(root, { bigint: true });
  const extension = join(root, "extension");
  const peer = join(root, "peer");
  const path = "/" + crypto.randomUUID() + "/";
  const host = "io.github.poryatlas.laprashift.qa_" + crypto.randomUUID().replaceAll("-", "");
  let registered = false;
  function register(action) {
    try {
      execFileSync("pwsh.exe", ["-NoProfile", "-NonInteractive", "-File",
        fileURLToPath(new URL("registration.ps1", import.meta.url)), action, root, host],
        { windowsHide: true, timeout: 10_000, stdio: "ignore" });
    } catch {
      throw new FixtureError("Temporary host registration failed during " + action + ". Check the fixture cleanup instructions.");
    }
    registered = action === "add";
  }
  // Attach before registration cleanup and fail promptly if either half exits early.
  function outcome(child) {
    return new Promise(resolve => {
      child.once("exit", code => resolve({ code }));
      child.once("error", error => resolve({ error }));
    });
  }
  async function successful(result, label) {
    const { error, code } = await result;
    if (error) throw error;
    if (code !== 0) throw new FixtureError(label + " exited with " + code);
    return code;
  }
  let report, desktop, browser, ready, stopped;
  const signals = new Set();
  const routes = [];
  const proxies = [];
  async function localProxy(name) {
    const proxy = createServer((req, res) => {
      // Only answer this fixture's synthetic request. Never forward traffic.
      if (req.url !== "http://route.invalid" + path + "check") return res.writeHead(502).end();
      routes.push(name);
      res.writeHead(200, { "Cache-Control": "no-store", "Access-Control-Allow-Origin": "*" }).end(name);
    });
    proxies.push(proxy);
    proxy.listen(0, "127.0.0.1");
    await once(proxy, "listening");
    return proxy.address().port;
  }
  const server = createServer(async (req, res) => {
    if (!req.url.startsWith(path)) return res.writeHead(404).end();
    const key = req.url.slice(path.length);
    if (reconnect && key === "signals" && req.method === "GET") {
      return res.writeHead(200, { "Cache-Control": "no-store" }).end(JSON.stringify([...signals]));
    }
    if (reconnect && ["race", "covered", "restore", "uncovered", "take", "controlled", "cleared",
      "released", "peerFailed"].includes(key) && req.method === "POST") {
      signals.add(key);
      return res.writeHead(204).end();
    }
    if (/^\d+$/.test(key) && req.method === "GET") {
      res.writeHead(200, { "Content-Type": "text/html", "Cache-Control": "no-store" });
      return res.end('<!doctype html><link rel="icon" href="data:,"><title>Fixture ' + key + '</title>');
    }
    if (key === "report" && req.method === "POST") {
      try {
        let body = "";
        for await (const part of req) {
          body += part.toString();
          if (body.length > 4096) return res.writeHead(413).end();
        }
        report = readReport(body);
      } catch { return res.writeHead(400).end(); }
      return res.writeHead(204).end();
    }
    res.writeHead(404).end();
  });

  try {
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    const origin = "http://127.0.0.1:" + server.address().port;
    const base = origin + path;
    const testImage = await readFile(unit);
    if (!testImage.includes(testName) || !testImage.includes(tag + " ready")) {
      throw new FixtureError("Expected the Rust test harness, never the production launcher");
    }
    await writeFile(join(root, "LapraShift.exe"), testImage, { flag: "wx" });
    await cp(join(binaries, "laprashift-chrome.exe"), join(root, "laprashift-chrome.exe"));
    const loader = join(binaries, "WebView2Loader.dll");
    if (existsSync(loader)) await cp(loader, join(root, "WebView2Loader.dll"));
    const packaged = join(binaries, "chrome-extension");
    await cp(reconnect && existsSync(packaged) ? packaged : new URL("../../apps/chrome-extension/", import.meta.url),
      extension, { recursive: true });
    const file = join(extension, "manifest.json");
    const manifest = JSON.parse(await readFile(file, "utf8"));
    if (!popup && mode !== "windows") {
      manifest.permissions.push(...manifest.optional_permissions);
      delete manifest.optional_permissions;
    }
    manifest.host_permissions = ["http://127.0.0.1/*"];
    manifest.background.service_worker = "flow.mjs";
    manifest.content_security_policy.extension_pages =
      "script-src 'self'; object-src 'none'; connect-src " + origin + "; base-uri 'none'";
    const env = { ...process.env, LAPRASHIFT_CFT_SOAK: mode };
    const settings = { base, host, mode };
    if (reconnect) {
      settings.local = await localProxy("local");
      env.LAPRASHIFT_CFT_RECONNECT = popup ? "windows" : mode;
      env.LAPRASHIFT_CFT_PORT = String(settings.local);
    }
    if (popup) {
      // Keep the stock popup, sender check and background worker. Redirect only
      // the native host in this disposable copy. Never fall back to the live host.
      const bridge = join(extension, "bridge.mjs");
      const source = await readFile(bridge, "utf8");
      const original = '"io.github.poryatlas.laprashift"';
      if (source.split(original).length !== 2) throw new FixtureError("Unexpected native host binding");
      await writeFile(bridge, source.replace(original, JSON.stringify(host)));
      const html = join(extension, "popup.html");
      await writeFile(html, (await readFile(html, "utf8")).replace("</body>",
        '<script type="module" src="test-popup.mjs"></script></body>'));
      await cp(new URL("popup.mjs", import.meta.url), join(extension, "test-popup.mjs"));
      await cp(new URL("open-popup.mjs", import.meta.url), join(extension, "flow.mjs"));
    } else if (reconnect) {
      settings.competitor = await localProxy("peer");
      await mkdir(peer);
      await writeFile(join(peer, "manifest.json"), JSON.stringify({
        manifest_version: 3, name: "Test proxy", version: "1", permissions: ["proxy"],
        background: manifest.background, host_permissions: manifest.host_permissions,
        content_security_policy: manifest.content_security_policy,
      }));
      await cp(new URL("peer.mjs", import.meta.url), join(peer, "flow.mjs"));
      await writeFile(join(peer, "settings.mjs"), "export default " + JSON.stringify({ base, port: settings.competitor }));
    }
    if (reconnect) {
      manifest.host_permissions.push("http://route.invalid/*");
      manifest.content_security_policy.extension_pages =
        "script-src 'self'; object-src 'none'; connect-src " + origin + " http://route.invalid; base-uri 'none'";
    }
    await writeFile(file, JSON.stringify(manifest));
    if (!popup) await cp(new URL(reconnect ? "reconnect.mjs" : "flow.mjs", import.meta.url), join(extension, "flow.mjs"));
    await writeFile(join(extension, "settings.mjs"), "export const " + Object.entries(settings)
      .map(([key, value]) => key + " = " + JSON.stringify(value)).join(", ") + ";\n");
    const config = JSON.parse(await readFile(new URL("../../apps/desktop/src-tauri/laprashift-chrome.json", import.meta.url), "utf8"));
    await writeFile(join(root, "host.json"), JSON.stringify({ ...config, name: host }));
    register("add");
    desktop = spawn(join(root, "LapraShift.exe"), ["--ignored", "--nocapture", "--exact",
      testName], {
      windowsHide: true, cwd: root, env,
      stdio: ["ignore", "ignore", "pipe"],
    });
    const finished = outcome(desktop);
    let log = "";
    readProgress(desktop.stderr, line => {
      log += line + "\n";
      console.log(line);
      if (log.includes(tag + " ready")) ready = true;
      if (log.includes("LINK first")) signals.add("first");
      if (log.includes("LINK second")) signals.add("second");
      if (log.includes(tag + " stopped")) stopped = true;
    });
    for (let n = 0; !ready && n < 100 && desktop.exitCode === null; n++)
      await new Promise(r => setTimeout(r, 100));
    if (!ready) throw new FixtureError("Isolated test listener unavailable");
    const extensions = reconnect && !popup ? [extension, peer].join(",") : extension;
    browser = spawn(chrome, [
      "--headless=new", "--no-first-run", "--no-default-browser-check", "--disable-background-mode",
      "--disable-background-networking", "--disable-component-update", "--disable-sync", "--no-proxy-server",
      "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1", "--renderer-process-limit=6",
      "--user-data-dir=" + join(root, "data"), "--disable-extensions-except=" + extensions,
      "--load-extension=" + extensions, base + "0",
    ], { windowsHide: true, stdio: "ignore" });
    const browserExit = outcome(browser);
    let timer;
    try {
      // Reconnect requires the registration through the second handshake.
      const milestone = reconnect ? "LINK second" : "SOAK armed";
      for (let i = 0; i < 300 && !log.includes(milestone) && !report && desktop.exitCode === null; i++)
        await new Promise(r => setTimeout(r, 100));
      register("remove");
      if (!log.includes(milestone)) throw new FixtureError(report?.failure ?? "Fixture did not connect");
      const [code, exit] = await Promise.race([
        Promise.all([successful(finished, "Scheduler"), successful(browserExit, "Chrome for Testing")]),
        new Promise((_, reject) => {
          const timeout = { quick: 100_000, realtime: 2_000_000, hour: 3_800_000, windows: 45_000, tabs: 45_000, popup: 45_000 };
          timer = setTimeout(() => reject(new FixtureError("Fixture timed out")), timeout[mode]);
        }),
      ]);
      console.log(JSON.stringify({ code, exit, report, routes }));
      const rounds = log.match(/^SOAK round=/gm)?.length;
      const expectedRoutes = popup ? "local" : "local,peer,local,peer,peer";
      const verified = reconnect ? log.includes("LINK first") && routes.join() === expectedRoutes :
        rounds === (mode === "hour" ? 4 : 2);
      if (code !== 0 || exit !== 0 || !report?.ok || !stopped || !verified) process.exitCode = 1;
    } finally { clearTimeout(timer); }
  } finally {
    for (const proxy of proxies) { proxy.close(); proxy.closeAllConnections(); }
    server.close();
    server.closeAllConnections();
    for (const proc of [browser, desktop]) {
      if (!proc?.pid || proc.exitCode !== null || proc.signalCode) continue;
      // Only child handles spawned here, never a browser lookup by name.
      const exited = once(proc, "exit");
      proc.kill();
      await exited;
    }
    // If removal cannot be verified, retain host.json for manual inspection.
    if (registered) register("remove");
    const current = await lstat(root, { bigint: true });
    if (dirname(root) !== parent || !/^LapraShift-soak-[a-zA-Z0-9]{6}$/.test(basename(root)) ||
        !current.isDirectory() || current.isSymbolicLink() || current.ino !== created.ino ||
        current.dev !== created.dev || await realpath(root) !== root) throw new FixtureError("Unexpected test folder");
    await rm(root, { recursive: true, force: true, maxRetries: 8, retryDelay: 200 });
  }
});
