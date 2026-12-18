import { test, after } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync, rmSync, copyFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { pathToFileURL } from "node:url";
import { runInNewContext } from "node:vm";

const dir = mkdtempSync(join(tmpdir(), "ix-sdk-"));
const scriptDir = mkdtempSync(join(tmpdir(), "ix-script-"));
after(() => {
  for (const path of [dir, scriptDir]) rmSync(path, { recursive: true, force: true });
});
const { version } = JSON.parse(readFileSync("sdk/package.json", "utf8"));
writeFileSync(join(dir, "package.json"), '{"private":true,"type":"module"}');
execFileSync(
  "npm",
  [
    "install",
    "--offline",
    "--no-audit",
    "--no-fund",
    "--ignore-scripts",
    "--cache",
    join(dir, "cache"),
    resolve("sdk/dist/ixprint-sdk-" + version + ".tgz"),
  ],
  { cwd: dir },
);
writeFileSync(join(dir, "index.js"), 'export * from "@ixprint/sdk";');
const sdk = await import(pathToFileURL(join(dir, "index.js")));
test("clean npm install has no runtime dependencies and checks consumer types", () => {
  const lock = JSON.parse(readFileSync(join(dir, "package-lock.json"), "utf8"));
  assert.deepEqual(Object.keys(lock.packages), ["", "node_modules/@ixprint/sdk"]);
  copyFileSync("sdk/test/consumer.ts", join(dir, "consumer.ts"));
  execFileSync(
    process.execPath,
    [
      resolve("node_modules/typescript/bin/tsc"),
      "--strict",
      "--noEmit",
      "--target",
      "ES2020",
      "--module",
      "NodeNext",
      "consumer.ts",
    ],
    { cwd: dir, stdio: "inherit" },
  );
});

const hash = "4ad7f9f135b070c0465e06761c1e015b6441586ae270bac2a67ab4f00ca89119";
const ref = { preset: "starter-label", revision: hash };
const data = { sku: "DEMO-001" };
const opts = { simulate: true };
function bridge() {
  const calls = [];
  const features = ["pairing", "printers", "revisions", "preflight", "preview"];
  const fetch = async (url, init) => {
    const path = new URL(url).pathname;
    const body = init.body && JSON.parse(init.body);
    calls.push({ url, path, ...init, body });
    switch (path) {
      case "/v2/capabilities":
        return Response.json({ protocol: 2, features, challenge: "abc" });
      case "/v2/pairings":
        return Response.json({ access_token: "secret" });
      case "/v2/presets/starter-label/revisions/" + hash:
        return Response.json(ref);
      case "/v2/preflight":
        return Response.json({ ...ref, records: 1, printer: null, media: "60x40mm" });
      case "/v2/preview":
        return new Response("%PDF-1.7", { headers: { "Content-Type": "application/pdf" } });
      case "/v2/printers":
        return Response.json([{ name: "Office" }]);
      case "/v2/presets":
        return Response.json([ref]);
      default:
        throw Error(path);
    }
  };
  return { calls, fetch, features };
}
for (const mode of ["npm", "standalone"])
  test(mode + " pairs once and pins both simulations", async (t) => {
    const mock = bridge();
    let client;
    if (mode === "npm") {
      t.mock.method(globalThis, "fetch", mock.fetch);
      client = sdk.ixprint;
    } else {
      const file = join(scriptDir, "ixprint.min.js");
      copyFileSync("sdk/dist/ixprint.min.js", file);
      const context = { fetch: mock.fetch, crypto, Blob, TextEncoder, AbortController, setTimeout, clearTimeout };
      runInNewContext(readFileSync(file, "utf8"), context);
      client = context.ixprint;
      assert.equal(typeof context.createIxPrint, "function");
    }
    assert.equal((await client.status()).connected, true);
    assert.equal(mock.calls.length, 1);
    const [printers, presets] = await Promise.all([client.printers(), client.presets()]);
    assert.equal(printers[0].name, "Office");
    assert.equal(presets[0].revision, hash);
    for (let i = 0; i < 2; i++) {
      const { report, pdf } = await client.print(client.starterLabel, data, opts);
      assert.equal(report.revision, hash);
      assert.equal(await pdf.text(), "%PDF-1.7");
    }
    await client.preview(ref.preset, data);
    await client.validate(ref, data);
    await assert.rejects(client.job("id"), { code: "upgrade_required" });
    const { calls } = mock;
    assert.equal(calls.filter((c) => c.path === "/v2/pairings").length, 1);
    assert.equal(calls.filter((c) => c.path === "/v2/preview").length, 3);
    for (const c of calls) {
      assert.ok(c.url.startsWith("http://127.0.0.1:18032/v2/"));
      assert.equal(c.redirect, "error");
      assert.equal(c.credentials, "omit");
      assert.equal(
        c.headers.Authorization,
        ["/v2/capabilities", "/v2/pairings"].includes(c.path) ? undefined : "Bearer secret",
      );
      if (c.path === "/v2/pairings") assert.deepEqual(c.body, { challenge: "abc" });
      if (c.method === "PUT") assert.deepEqual(Object.keys(c.body), ["design"]);
      if (c.path === "/v2/preview") {
        assert.equal(c.body.simulate, true);
        assert.equal(c.body.revision, hash);
      }
    }
  });
test("invalid input and missing preview never prompt or submit", async (t) => {
  const mock = bridge();
  mock.features.pop();
  t.mock.method(globalThis, "fetch", mock.fetch);
  const client = sdk.createIxPrint();
  await assert.rejects(client.print(ref, data, { simulate: false }), { code: "invalid_input" });
  await assert.rejects(client.print({ ...sdk.starterLabel, presets: {} }, data, opts), { code: "invalid_input" });
  assert.equal(mock.calls.length, 0);
  await assert.rejects(client.print(ref, data, opts), { code: "simulation_unavailable" });
  assert.equal(mock.calls.length, 1);
});
test("an offline bridge leaves installation unknown", async (t) => {
  t.mock.method(globalThis, "fetch", async () => {
    throw Error();
  });
  const status = await sdk.createIxPrint().status();
  assert.equal(status.installed, null);
  assert.equal(status.error.code, "bridge_unreachable");
});
test("manual credentials and structured errors, without print fallback", async (t) => {
  const mock = bridge();
  t.mock.method(globalThis, "fetch", async (url, init) => {
    const response = await mock.fetch(url, init);
    if (url.endsWith("/preview"))
      return Response.json({ code: "simulation_unavailable", message: "Check renderer" }, { status: 503 });
    if (url.endsWith("/preflight") && !JSON.parse(init.body).data.sku)
      return Response.json(
        { code: "invalid_data", message: "Missing sku", fields: { sku: "Required" } },
        { status: 422 },
      );
    return response;
  });
  const client = sdk.createIxPrint({ token: "manual" });
  await assert.rejects(client.validate(ref, {}), { name: "IxPrintError", status: 422, fields: { sku: "Required" } });
  await assert.rejects(client.print(ref, data, opts), { code: "simulation_unavailable", status: 503 });
  assert.deepEqual(
    mock.calls.map((c) => c.path),
    ["/v2/capabilities", "/v2/preflight", "/v2/preflight", "/v2/preview"],
  );
  assert.equal(mock.calls.at(-1).headers.Authorization, "Bearer manual");
});
test("revocation stops the request and only a later action can pair again", async (t) => {
  const mock = bridge();
  let revoked = true;
  t.mock.method(globalThis, "fetch", async (url, init) => {
    const response = await mock.fetch(url, init);
    if (revoked && url.endsWith("/preflight")) {
      revoked = false;
      return Response.json({ code: "unauthorized", message: "Pair again" }, { status: 401 });
    }
    return response;
  });
  const client = sdk.createIxPrint();
  await assert.rejects(client.print(sdk.starterLabel, data, opts), { status: 401 });
  assert.equal(mock.calls.filter((c) => c.path === "/v2/pairings").length, 1);
  assert.equal(mock.calls.at(-1).path, "/v2/preflight");
  await client.print(sdk.starterLabel, data, opts);
  assert.equal(mock.calls.filter((c) => c.path === "/v2/pairings").length, 2);
});
test("a mismatched revision stops preview", async (t) => {
  const mock = bridge();
  t.mock.method(globalThis, "fetch", mock.fetch);
  await assert.rejects(sdk.createIxPrint().preview({ ...ref, revision: "a".repeat(64) }, data), {
    code: "invalid_response",
  });
  assert.equal(mock.calls.at(-1).path, "/v2/preflight");
});

const pdfFile = () => new Blob(["%PDF-1.7"], { type: "application/pdf" });
const problem = (code, status) => Response.json({ code, message: code }, { status });
const result = (status = "submitted", replayed = false) =>
  Response.json({ job_id: "j1", status, printer: "Office", replayed }, { status: status === "processing" ? 202 : 200 });

function physical(t, overrides = {}) {
  const calls = [];
  const posts = [];
  const fetch = async (url, init) => {
    const path = new URL(url).pathname.slice(4);
    const body = init.body instanceof FormData ? init.body : init.body && JSON.parse(init.body);
    const call = { path, body, key: init.headers["Idempotency-Key"], headers: init.headers };
    calls.push(call);
    if (path === "jobs") posts.push(call);
    if (overrides[path]) return overrides[path](call);
    if (path === "capabilities")
      return Response.json({
        protocol: 2,
        features: ["jobs", "preflight", "revisions", "printers", "pdf_equivalence"],
      });
    if (path.startsWith("presets/"))
      return Response.json({ preset: "starter-label", revision: path.split("/").at(-1) });
    if (path === "preflight")
      return Response.json({
        ...ref,
        revision: body.revision ?? hash,
        records: Array.isArray(body.data) ? body.data.length : 1,
        printer: body.settings.printer ?? null,
        media: "60x40mm",
      });
    if (path === "printers") return Response.json([{ name: "Office", status: "Normal" }]);
    if (path === "jobs/by-key") return problem("job_not_found", 404);
    if (path === "jobs") return result();
    if (path === "jobs/j1") return result("submitted", true);
    throw Error(path);
  };
  t.mock.method(globalThis, "fetch", fetch);
  const client = sdk.createIxPrint({ token: "manual" });
  let generated = 0;
  const fallback = {
    printer: "Office",
    paper: "60x40mm",
    copies: 2,
    requiredFields: ["sku"],
    fallback: async (context) => {
      generated++;
      assert.equal(context.pages, Array.isArray(context.data) ? context.data.length : 1);
      assert.equal(context.copies, 2);
      return pdfFile();
    },
  };
  return {
    client,
    posts,
    calls,
    fetch,
    fallback,
    counts: (callbacks, submissions) => {
      assert.equal(generated, callbacks);
      assert.equal(posts.length, submissions);
    },
  };
}

test("two bundled revisions stay pinned, batch and named actions get distinct keys", async (t) => {
  const { client, posts, counts, fallback } = physical(t);
  const second = structuredClone(sdk.starterLabel);
  second.presets["starter-label"].design.sample.sku = "B";
  const jobs = await Promise.all([
    client.print(sdk.starterLabel, data, fallback),
    client.print(second, [data, data]),
    client.print(ref.preset, data),
  ]);
  counts(0, 3);
  assert.equal(new Set(jobs.map((j) => j.idempotencyKey)).size, 3);
  assert.equal(posts.filter((p) => p.body.revision === hash).length, 2);
  assert.notEqual(posts.find((p) => Array.isArray(p.body.data)).body.revision, hash);
  for (const p of posts) {
    assert.ok(p.key);
    assert.equal("simulate" in p.body, false);
    assert.equal("fallback" in p.body, false);
  }
});
test("standalone PDF upload preserves the caller key and lets Fetch set the boundary", async (t) => {
  const { fetch, posts, counts } = physical(t);
  const context = { fetch, crypto, Blob, FormData, TextEncoder, AbortController, setTimeout, clearTimeout };
  runInNewContext(readFileSync(join(scriptDir, "ixprint.min.js"), "utf8"), context);
  const client = context.createIxPrint({ token: "manual" });
  const job = await client.print(new File([pdfFile()], "label.pdf", { type: "application/pdf" }), {
    idempotencyKey: "user-1",
    copies: 3,
  });
  counts(0, 1);
  assert.equal(job.idempotencyKey, "user-1");
  assert.equal(posts[0].headers["Content-Type"], undefined);
  assert.equal(posts[0].key, "user-1");
  assert.deepEqual(JSON.parse(posts[0].body.get("metadata")), { settings: { copies: 3 } });
});
test("lost POST response recovers by key and polls the same ID without resubmitting", async (t) => {
  const { client, calls, counts, fallback } = physical(t, {
    jobs: () => {
      throw Error("disconnected");
    },
    "jobs/by-key": () => result("processing", true),
  });
  const job = await client.print(ref, data, { ...fallback, idempotencyKey: "same" });
  assert.equal(job.status, "submitted");
  assert.equal(job.idempotencyKey, "same");
  assert.deepEqual(
    calls.slice(-3).map((c) => [c.path, c.key]),
    [
      ["jobs", "same"],
      ["jobs/by-key", "same"],
      ["jobs/j1", undefined],
    ],
  );
  const reloaded = sdk.createIxPrint({ token: "manual" });
  assert.equal((await reloaded.jobByKey("same")).jobId, "j1");
  counts(0, 1);
});
test("202 polls without a second submission", async (t) => {
  const { client, counts } = physical(t, { jobs: () => result("processing") });
  assert.equal((await client.print(pdfFile())).status, "submitted");
  counts(0, 1);
});
for (const code of ["preset_missing", "preset_unpublished"])
  test(code + " generates one equivalent batch PDF", async (t) => {
    const { client, fallback, posts, counts } = physical(t, { preflight: () => problem(code, 404) });
    await client.print(ref.preset, [data, data], fallback);
    counts(1, 1);
    assert.deepEqual(JSON.parse(posts[0].body.get("metadata")), {
      settings: { printer: "Office", paper: "60x40mm", copies: 2 },
      expected_pages: 2,
    });
  });
for (const [name, overrides, code, submissions] of [
  ["denied", { preflight: () => problem("unauthorized", 403) }, "unauthorized", 0],
  ["invalid fields", { preflight: () => problem("validation_failed", 422) }, "validation_failed", 0],
  [
    "offline",
    {
      preflight: () => problem("preset_missing", 404),
      printers: () => Response.json([{ name: "Office", status: "Offline" }]),
    },
    "printer_unavailable",
    0,
  ],
  [
    "already submitted",
    { preflight: () => problem("preset_missing", 404), "jobs/by-key": () => result() },
    "idempotency_conflict",
    0,
  ],
  ["legacy bridge", { capabilities: () => problem("not_found", 404) }, "upgrade_required", 0],
  [
    "missing jobs",
    { capabilities: () => Response.json({ protocol: 2, features: ["preflight"] }) },
    "upgrade_required",
    0,
  ],
  ["missing after submit", { jobs: () => problem("preset_missing", 404) }, "outcome_unknown", 1],
  [
    "ambiguous",
    {
      jobs: () => {
        throw Error();
      },
    },
    "outcome_unknown",
    1,
  ],
  ["unknown outcome", { jobs: () => problem("outcome_unknown", 409) }, "outcome_unknown", 1],
  ["conflicting key", { jobs: () => problem("idempotency_conflict", 409) }, "idempotency_conflict", 1],
])
  test("no PDF fallback for " + name, async (t) => {
    const { client, fallback, counts } = physical(t, overrides);
    await assert.rejects(
      client.print(ref.preset, data, { ...fallback, idempotencyKey: "same" }),
      (e) => e.code === code && (!submissions || e.idempotencyKey === "same"),
    );
    counts(0, submissions);
  });
test("missing required data or unsafe settings stop before generation", async (t) => {
  const { client, fallback, counts } = physical(t, { preflight: () => problem("preset_missing", 404) });
  await assert.rejects(client.print(ref.preset, {}, fallback), { code: "validation_failed" });
  await assert.rejects(client.print(ref.preset, data, { ...fallback, paper: undefined }), { code: "unsafe_fallback" });
  await assert.rejects(client.print(pdfFile(), { idempotencyKey: "bad key" }), { code: "invalid_input" });
  await assert.rejects(client.print(new Blob(["fake"], { type: "application/pdf" })), { code: "invalid_input" });
  counts(0, 0);
});
test("bundle requirements and dimensions cannot be overridden by fallback", async (t) => {
  const { client, fallback, counts } = physical(t, { preflight: () => problem("preset_missing", 404) });
  for (const override of [{ requiredFields: [] }, { paper: "40x60mm" }, { paper: "0x0mm" }]) {
    await assert.rejects(client.print(sdk.starterLabel, data, { ...fallback, ...override }), {
      code: "unsafe_fallback",
    });
  }
  counts(0, 0);
});
test("registration errors never authorize fallback", async (t) => {
  const { client, fallback, counts } = physical(t, {
    ["presets/starter-label/revisions/" + hash]: () => problem("preset_missing", 404),
  });
  await assert.rejects(client.print(sdk.starterLabel, data, fallback), { code: "preset_missing" });
  counts(0, 0);
});
