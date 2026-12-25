# First preview verification · SDK 0.2.0

**Automated simulation passed on both paths. P0 release readiness is still open.** No participant sessions or hardware output were measured. See the [eight-session worksheet](first-preview-sessions.md) and the [installer and device matrix](verification-matrix.md).

## What was verified

The [browser test](../../sdk/test/first-preview.mjs) reads the HTML and JavaScript directly from the [quickstart](../../sdk/README.md). It installs the local npm archive offline with an empty cache and bundles the entry point. The other path copies only the standalone script alongside the example. Each path starts with an empty directory, a fresh browser session and an isolated bridge with no paired app, preset or printer.

The [Rust harness](../../src-tauri/src/interfaces/http/tests/first_preview.rs) serves the v2 discovery, pairing, registration, preflight and preview routes on loopback. It uses the real SDK, browser fetch, CORS, registry and PDF renderer. It substitutes in-memory storage and an automatic consent response restricted to the fixture origin. Physical submission routes are unavailable. A counting printer adapter provides an additional check.

| Check | npm | Plain JavaScript |
| --- | --- | --- |
| First and second PDF text | DEMO-001 → DEMO-002 | DEMO-001 → DEMO-002 |
| Pages and size per preview | 1 at 60 × 40 mm | 1 at 60 × 40 mm |
| Consent responses / registered presets | 1 / 1 | 1 / 1 |
| Print requests / printer calls / History entries | 0 / 0 / 0 | 0 / 0 / 0 |
| Blank SKU | Rejected at preflight | Rejected at preflight |

PDFium checked the page text and dimensions within 0.1 mm. No bearer prefix or paired-token prefix appeared in the PDF bytes. Local and session storage stayed empty. The blank SKU produced an error naming record 1 and the required field. It generated no PDF.

**Failure found and retested.** At commit `6e51e7d`, submitting a blank SKU left the last valid PDF visible. The quickstart now replaces it with a plain-text error. Chromium verified the visible message in both paths and confirmed that the invalid request never reached the renderer. For successful PDFs, the test reads the Blob assigned to the iframe. Human verification of the browser PDF viewer remains open.

## Installed preset and batch verification

On 2026-12-21, each client followed the invalid SKU with a simulation by the installed name `starter-label`, using two new synthetic records. The batch sent only preflight and preview requests, reused the registered revision and needed no further pairing or registration. PDFium verified two 60 × 40 mm pages in order, **BATCH-A** then **BATCH-B**. Both paths passed with zero printer calls and zero History entries. No physical job was requested. The automated batch does not count toward device verification.

## Timings

Measured in milliseconds on macOS 27.0 arm64 with Node 26.4.0, npm 11.17.0 and Bun 1.3.4. Each row is one automated run. Setup includes reading the snippets and preparing the fixture. npm includes offline installation and bundling. Script setup includes copying the file. Click timing ends when the iframe receives a new Blob URL.

| Run | Path | Setup | First click | Repeat click |
| --- | --- | ---: | ---: | ---: |
| 2026-12-21 · before fix | npm | 376 | 307 | 78 |
| 2026-12-21 · before fix | Script | 1 | 79 | 80 |
| 2026-12-21 · after fix | npm | 269 | 93 | 72 |
| 2026-12-21 · after fix | Script | 1 | 71 | 74 |
| 2026-12-21 · batch test run | npm | 762 | 431 | 89 |
| 2026-12-21 · batch test run | Script | 3 | 110 | 93 |

Desktop download and installation, browser startup, reading, human approval, troubleshooting and visual confirmation are outside these numbers. Do not count these runs toward the five-minute target. The target requires eight new developers, at least seven independent completions under 300 seconds, and at least three successes on each path. Record the desktop installation time separately.

## Reproduce locally

Use a checkout with the project dependencies and host PDFium installed. Close any listener on ports 18032 and 41739 before starting. The test fails if either port is occupied. It does not change desktop settings. Use a separate test installation of Playwright Core and a compatible Chromium executable. This run used Playwright Core 1.58.2 and Chromium 159.0.8154.6.

```sh
bun run test:sdk
IXPRINT_PLAYWRIGHT=/absolute/path/to/node_modules/playwright-core \
IXPRINT_CHROMIUM=/absolute/path/to/chromium \
bun run test:first-preview
```

The browser test is opt-in because it needs a local browser, PDFium and two loopback listeners. It removes its temporary project and generated PDFs after each run. Keep credentials and personal data out of saved evidence.

## Tested files after the fix

All 27 SDK package checks passed. The npm archive includes the updated guide. The standalone script digest stayed unchanged.

| File | SHA-256 |
| --- | --- |
| ixprint-sdk-0.2.0.tgz | `7af85fb94f92716c0fc790a8d0b75fe0e7b03cc8263b65e95d52aa87b0c924e9` |
| ixprint.min.js | `f069f8ed957fcaef509c9157982451319db194498f6b2df769987a57d55f0c44` |
