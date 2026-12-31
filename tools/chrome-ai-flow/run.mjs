// Windows, Node 24, freshly extracted Chrome for Testing. See README.md.
import { FixtureError, runFixture } from "../browser-fixture.mjs";
import { readReport } from "./diagnostics.mjs";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { cp, lstat, mkdtemp, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { basename, dirname, isAbsolute, join } from "node:path";

await runFixture(async () => {
  const [executable, size = "100", argument] = process.argv.slice(2);
  if (!executable) throw new FixtureError("Pass the path to Chrome for Testing (chrome-win64/chrome.exe)");
  const chrome = await realpath(executable);
  if (!/[\\/]chrome-win(?:32|64)[\\/]chrome\.exe$/i.test(chrome)) {
    throw new FixtureError("Use a dedicated extracted Chrome for Testing directory");
  }
  const count = Number(size);
  if (!Number.isSafeInteger(count) || count < 8 || count > 500) throw new FixtureError("Expected 8 to 500 tabs");
  // Legacy Windows PowerShell strips quotes from native command arguments.
  const input = argument?.startsWith("base64:")
    ? Buffer.from(argument.slice(7), "base64").toString("utf8") : argument;
  let plan;
  try {
    const data = input === undefined ? { name: "Rust 学习", ids: [1, 2] } : JSON.parse(input);
    plan = { name: data?.name, ids: data?.ids };
  } catch {
    throw new FixtureError("Expected a JSON group plan");
  }
  if (typeof plan?.name !== "string" || plan.name.trim() !== plan.name || !plan.name ||
      [...plan.name].length > 24 || /[\p{Cc}\p{Bidi_Control}]/u.test(plan.name) ||
      !Array.isArray(plan.ids) || plan.ids.length !== 2 || !plan.ids.includes(1) || !plan.ids.includes(2)) {
    throw new FixtureError("Expected a valid group name and numeric ids 1, 2");
  }

  const titles = ["Workspace", "Rust 所有权与借用", "Rust 生命周期指南", "周末咖啡食谱"];
  const prefix = "/" + crypto.randomUUID() + "/";
  let result;
  let hits = 0;
  const routes = { before: 0, outage: 0, recovered: 0, direct: 0, wrong: 0 };
  // Use a separate origin port so a direct fallback is observable. The test
  // proxy accepts only this synthetic origin and never forwards any requests.
  const proxy = createServer((request, response) => {
    const route = "http://route.laprashift.test:" + server.address().port + prefix;
    if (request.method !== "GET" || !request.url.startsWith(route)) return response.writeHead(404).end();
    const phase = request.url.slice(route.length);
    if (!["before", "outage", "recovered"].includes(phase)) {
      routes.wrong++;
      return response.writeHead(400).end();
    }
    routes[phase]++;
    if (phase === "outage") return response.destroy();
    response.writeHead(200, { "Cache-Control": "no-store" });
    response.end("proxy");
  });
  const server = createServer(async (request, response) => {
    const path = request.url.slice(prefix.length);
    if (request.url.startsWith(prefix) && ["before", "outage", "recovered", "direct"].includes(path)) {
      if (path === "direct") routes.direct++;
      else routes.wrong++;
      response.writeHead(200, { "Cache-Control": "no-store" });
      return response.end("origin");
    }
    if (request.url.startsWith(prefix) && request.method === "GET" && /^\d+$/.test(path)) {
      hits++;
      response.writeHead(200, { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store" });
      return response.end('<!doctype html><link rel="icon" href="data:,"><title>' +
        (titles[Number(path)] ?? "Fixture " + path) + "</title>");
    }
    if (request.url === prefix + "report" && request.method === "POST" && !result) {
      try {
        let body = "";
        for await (const chunk of request) {
          body += chunk.toString("utf8");
          if (body.length > 8192) return response.writeHead(413).end();
        }
        result = readReport(body, count);
      } catch { return response.writeHead(400).end(); }
      return response.writeHead(204).end();
    }
    response.writeHead(404).end();
  });

  const temp = await realpath(tmpdir());
  const root = await mkdtemp(join(temp, "LapraShift-cft-"));
  const original = await lstat(root, { bigint: true });
  async function cleanUp() {
    const info = await lstat(root, { bigint: true });
    if (!isAbsolute(root) || dirname(root) !== temp || !/^LapraShift-cft-[a-zA-Z0-9]{6}$/.test(basename(root)) ||
        !info.isDirectory() || info.isSymbolicLink() || original.ino !== info.ino ||
        original.dev !== info.dev || await realpath(root) !== root) {
      throw new FixtureError("Unexpected temporary directory, refusing cleanup");
    }
    await rm(root, { recursive: true, force: true, maxRetries: 8, retryDelay: 200 });
  }
  const extension = join(root, "extension");
  let browser;
  try {
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    const origin = "http://127.0.0.1:" + server.address().port;
    const base = origin + prefix;
    proxy.listen(0, "127.0.0.1");
    await once(proxy, "listening");
    const proxyPort = proxy.address().port;
    const routeOrigin = "http://route.laprashift.test:" + server.address().port;
    await cp(new URL("../../apps/chrome-extension/", import.meta.url), extension, { recursive: true });
    const file = join(extension, "manifest.json");
    const manifest = JSON.parse(await readFile(file, "utf8"));
    manifest.permissions = ["storage", "proxy", ...manifest.optional_permissions];
    delete manifest.optional_permissions;
    delete manifest.key;
    manifest.host_permissions = ["http://127.0.0.1/*", "http://route.laprashift.test/*"];
    manifest.background.service_worker = "flow.mjs";
    manifest.content_security_policy.extension_pages =
      "script-src 'self'; object-src 'none'; connect-src " + origin + " " + routeOrigin + "; base-uri 'none'";
    await writeFile(file, JSON.stringify(manifest));
    await cp(new URL("flow.mjs", import.meta.url), join(extension, "flow.mjs"));
    await writeFile(join(extension, "settings.mjs"),
      "export default " + JSON.stringify({ base, count, plan, titles, proxyPort }) + ";\n");
    browser = spawn(chrome, [
      "--headless=new", "--no-first-run", "--no-default-browser-check", "--disable-background-mode",
      "--disable-background-networking", "--disable-component-update", "--disable-sync", "--no-proxy-server",
      "--host-resolver-rules=MAP route.laprashift.test 127.0.0.1, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1", "--renderer-process-limit=8",
      "--user-data-dir=" + join(root, "data"), "--disable-extensions-except=" + extension,
      "--load-extension=" + extension, base + "0",
    ], { windowsHide: true, stdio: "ignore" });
    browser.unref();
    let timer;
    let code;
    try {
      [code] = await Promise.race([
        once(browser, "exit"),
        new Promise((_, reject) => {
          timer = setTimeout(() => reject(new FixtureError("Timed out awaiting Chrome exit")), 180_000);
        }),
      ]);
    } finally {
      clearTimeout(timer);
    }
    if (!result) throw new FixtureError("Chrome exited without a test report, code " + code);
    const ok = result.ok && code === 0 && routes.wrong === 0 &&
      [routes.before, routes.outage, routes.recovered, routes.direct].every(count => count > 0);
    console.log(JSON.stringify({ ...result, ok, routes, hits, suppliedPlan: Boolean(input), exitCode: code }, null, 2));
    if (!ok) process.exitCode = 1;
  } finally {
    proxy.close();
    proxy.closeAllConnections();
    server.close();
    server.closeAllConnections();
    if (browser?.pid && browser.exitCode === null && !browser.signalCode) {
      console.error("Chrome may still be running. Preserved the isolated directory under the system temporary folder.");
    } else {
      await cleanUp();
    }
  }
});
