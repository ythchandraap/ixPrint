import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, copyFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";

const { chromium } = createRequire(import.meta.url)(process.env.IXPRINT_PLAYWRIGHT || "playwright-core");
const [mode, dir] = process.argv.slice(2);
const started = performance.now();
const read = (path) => readFileSync(path, "utf8");
const guide = read("sdk/README.md");
const snippet = (part, language) => part.split("```" + language + "\n")[1].split("```")[0];
const section = guide.split("### " + mode + "\n")[1];
const example = snippet(section, "js");
assert.match(example, /simulate: true/);
// The follow-up uses the same client but only the installed name, without a bundle.
const main =
  example +
  `
window.runBatch = () => ixprint.print("starter-label", [{ sku: "BATCH-A" }, { sku: "BATCH-B" }], { simulate: true });
`;
const html = snippet(guide, "html") + snippet(section, "html");
writeFileSync(join(dir, "main.js"), main);
const files = new Map([["/", html]]);
if (mode === "npm") {
  const tar = snippet(guide, "sh").trim().split(" ").at(-1);
  copyFileSync(resolve("sdk/dist", tar), join(dir, tar));
  writeFileSync(join(dir, "package.json"), '{"private":true,"type":"module"}');
  execFileSync(
    "npm",
    ["install", "--offline", tar, "--cache", join(dir, "cache"), "--no-audit", "--no-fund", "--ignore-scripts"],
    { cwd: dir },
  );
  execFileSync("bun", ["build", "main.js", "--target", "browser", "--outfile", "app.js"], { cwd: dir });
  files.set("/main.js", read(join(dir, "app.js")));
} else {
  copyFileSync("sdk/dist/ixprint.min.js", join(dir, "ixprint.min.js"));
  files.set("/ixprint.min.js", read(join(dir, "ixprint.min.js")));
  files.set("/main.js", main);
}
const setup = performance.now() - started;
const server = createServer((req, res) => {
  if (!files.has(req.url)) {
    res.writeHead(404).end();
    return;
  }
  res.setHeader("Content-Type", req.url === "/" ? "text/html" : "text/javascript");
  res.end(files.get(req.url));
});
await new Promise((ok, fail) => server.once("error", fail).listen(41739, "127.0.0.1", ok));
let browser;
try {
  browser = await chromium.launch({ executablePath: process.env.IXPRINT_CHROMIUM, chromiumSandbox: true });
  console.log(mode, "Chromium", browser.version());
  const page = await browser.newPage();
  const errors = [];
  const routes = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("request", (req) => {
    const url = new URL(req.url());
    if (url.port === "18032") routes.push(url.pathname);
  });
  await page.goto("http://127.0.0.1:41739/");
  assert.equal(await page.inputValue("#sku"), "DEMO-001");
  let previous = "";
  for (const sku of ["DEMO-001", "DEMO-002"]) {
    if (previous) await page.fill("#sku", sku);
    const click = performance.now();
    await page.click("#simulate");
    await page
      .waitForFunction(
        (old) => {
          const src = document.querySelector("#preview").src;
          return src.startsWith("blob:") && src !== old;
        },
        previous,
        { timeout: 10000 },
      )
      .catch((e) => {
        throw Error(errors.join(", ") || e.message);
      });
    const elapsed = performance.now() - click;
    previous = await page.getAttribute("#preview", "src");
    const bytes = Buffer.from(
      await page.evaluate(async (url) => [...new Uint8Array(await (await fetch(url)).arrayBuffer())], previous),
    );
    assert.equal(bytes.subarray(0, 5).toString(), "%PDF-");
    assert.doesNotMatch(bytes.toString("latin1"), /ixp_|Bearer /);
    writeFileSync(join(dir, sku + ".pdf"), bytes);
    console.log(mode, sku, "setup_ms", Math.round(setup), "click_to_blob_ms", Math.round(elapsed));
  }
  assert.deepEqual(errors, []);
  await page.fill("#sku", "");
  await page.click("#simulate");
  await page
    .frameLocator("#preview")
    .getByText('Record 1 requires "sku". Enter a value and try again.', { exact: true })
    .waitFor({ timeout: 5000 });
  assert.notEqual(await page.getAttribute("#preview", "src"), previous);
  assert.deepEqual(errors, []);
  const beforeBatch = routes.length;
  const batch = await page.evaluate(async () => {
    const { pdf, report } = await window.runBatch();
    return { records: report.records, revision: report.revision, bytes: [...new Uint8Array(await pdf.arrayBuffer())] };
  });
  assert.equal(batch.records, 2);
  assert.ok(routes.includes("/v2/presets/starter-label/revisions/" + batch.revision));
  assert.deepEqual(routes.slice(beforeBatch), ["/v2/preflight", "/v2/preview"]);
  const bytes = Buffer.from(batch.bytes);
  assert.doesNotMatch(bytes.toString("latin1"), /ixp_|Bearer /);
  writeFileSync(join(dir, "batch.pdf"), bytes);
  assert.equal(routes.filter((p) => p === "/v2/preflight").length, 4);
  assert.equal(new Set(routes.filter((p) => p.startsWith("/v2/presets/"))).size, 1);
  assert.equal(routes.filter((p) => p === "/v2/pairings").length, 1);
  assert.equal(routes.filter((p) => p === "/v2/preview").length, 3);
  assert.ok(!routes.some((p) => p.startsWith("/v2/jobs") || p === "/print"));
  assert.equal(await page.evaluate(() => localStorage.length + sessionStorage.length), 0);
} finally {
  await browser?.close();
  server.close();
}
