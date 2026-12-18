# ix.print HTTP integration

This guide describes the supported network paths for the print bridge. The API
submits work to an operating-system print service. A successful submission is
not proof of physical output.

## API contracts

Try the [JavaScript and TypeScript SDK](../../sdk/README.md) for automatic pairing, preset registration, PDF simulation and direct printing via npm or a standalone script.

Use [OpenAPI for the current bridge](openapi.yaml) for PDF uploads, preset
data, callbacks and job status. [OpenAPI v2](openapi-v2.yaml) covers pairing, printers, revisions, validation, PDF previews and physical jobs. Import either document into an OpenAPI 3.1
client. The server URL assumes the default local port.

| Task | Unversioned | v2 |
| --- | --- | --- |
| Validate label data | POST /preflight, check valid even on 200 | POST /v2/preflight, preserve the returned revision |
| Print | POST /print, send Idempotency-Key | POST /v2/jobs, key required |
| Recover a lost response | Repeat identical input with the original key within 24 hours | GET /v2/jobs/by-key with the original key |
| Inspect status | GET /job-status?job_id=… | GET /v2/jobs/{job_id} |

For existing integrations, continue using the current routes. A v2
client probes GET /v2/capabilities before submitting. An empty 404 alone
does not identify a legacy bridge. Allow legacy requests only for an
explicitly configured, trusted legacy installation reporting that route
missing. Never convert a pinned revision into an unversioned request.
If the operation requires v2, ask for a bridge upgrade. Never downgrade on
a timeout, denied origin, authentication failure, rate limit or malformed
response. Never switch protocols after submission.

## Submit a physical job

Only submit after a user chooses to print and discovery advertises `jobs`. Use a local printer. Create one key per deliberate print action and save it **before** sending the request. Keep the same key and request when recovering. This HTTP example sends a real job.

```js
async function submitLabel(token, key, ref, data) {
  return fetch("http://127.0.0.1:18032/v2/jobs", {
    method: "POST",
    redirect: "error",
    headers: {
      Authorization: "Bearer " + token,
      "Idempotency-Key": key,
      "Content-Type": "application/json",
    },
    body: JSON.stringify({ preset: ref.preset, revision: ref.revision, data }),
  });
}
```

Generate the key with `crypto.randomUUID()` when creating the action. Pass the revision from registration or preflight. For a PDF, use a `FormData` body with a `file` part and optional `metadata` JSON such as `{"settings":{"printer":"Office","copies":1}}`. Let the browser set the multipart boundary. Choose PDF fallback before submitting, never after a lost response.

When discovery advertises `pdf_equivalence`, optional multipart metadata `expected_pages` enables the [SDK fallback checks](../../sdk/README.md#optional-pdf-fallback). Supply a local printer and fixed paper size in `settings`. Each PDF page must match that paper within 0.5 mm and the document must contain exactly the requested number of pages before copies. A failed check prevents submission.

If the response is lost, call `GET /v2/jobs/by-key` with the same Authorization and Idempotency-Key headers. With a known ID, call `GET /v2/jobs/{job_id}`. Access is scoped to the paired origin or manual token.

| Result | Next action |
| --- | --- |
| 200 `submitted` | The OS accepted the job. Paper output remains unconfirmed. |
| 202 `processing` | Poll the lookup endpoint. Lookups return HTTP 200 with the current status. |
| 409 `idempotency_conflict` | Check the original input. The key already belongs to another request. |
| 409 `outcome_unknown`, lookup `unknown` or 404 | Check History and the printer queue before deciding whether to print again. |
| 422 `job_failed` | Check History, printer settings and the document. |

Matching requests reuse the first job for 24 hours, even if the active design or default printer changes. Expired keys remain blocked. A new print requires an explicit decision and a new key. Never retry automatically with a new key or switch to the legacy endpoint.

## Simulate a label without a printer

Serve [simulate-label.mjs](../../examples/simulate-label.mjs),
[register-preset.mjs](../../examples/register-preset.mjs) and
[starter-label.json](../../examples/starter-label.json) together on localhost
or HTTPS. With the local bridge running, call this from a button in your
browser module. The sample pairs once per page and registers the starter
design on demand. It never calls a print endpoint.

```js
import { simulateLabel } from "./simulate-label.mjs";

const { pdf, report } = await simulateLabel([{ sku: "DEMO-A" }, { sku: "DEMO-B" }]);
previewFrame.src = URL.createObjectURL(pdf);
```

Use an iframe element as `previewFrame`. Revoke the object URL when replacing
or closing the preview. Expect two 60 × 40 mm pages, one SKU per page.
The report counts records. A list design may fit several records on one page.

For HTTP clients, send the same preset, revision, data and optional header
to **POST /v2/preflight** and **POST /v2/preview**. If you start with only a
name, pin the revision returned by preflight before requesting the PDF.
Both endpoints always simulate. They validate data and render the design
without checking device availability, printer calibration or driver settings.
The PDF contains one copy regardless of the requested copy count.
A printer named `ix.print Test` is an ordinary device. Never use a printer
name to select simulation.

- HTTP 422 includes `fields` for validation errors. For example,
  `data[1].sku` refers to the second record. Unversioned messages still
  number records from one.
- HTTP 503 with `simulation_unavailable` means the PDF engine is unavailable.
  Preflight still works. Never fall back to `/print` or `/v2/jobs`.
- HTTP 404 means the app cannot resolve the requested preset or revision.
  Check its registration and the active credential.

## Local browser pairing

Call this example from a button on an HTTPS page or an HTTP localhost
development server. Use the default local bridge on the same computer.
The browser may ask for local network access separately. Check the scheme,
host and port in the ix.print dialog before approving. You do not need to
edit Allowed websites or copy a token.

```js
const bridge = "http://127.0.0.1:18032";
let credential;

async function request(path, options) {
  const response = await fetch(bridge + path, { ...options, redirect: "error", cache: "no-store" });
  const body = await response.json();
  if (!response.ok) throw new Error(body.message || "Check the local bridge.");
  return body;
}

async function listLocalPrinters() {
  if (!credential) {
    const { challenge, features } = await request("/v2/capabilities");
    if (!challenge || !features.includes("pairing")) throw new Error("Local pairing unavailable.");
    const result = await request("/v2/pairings", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ challenge }),
    });
    credential = result.access_token;
  }
  return request("/v2/printers", { headers: { Authorization: "Bearer " + credential } });
}
```

This example keeps the credential in memory for the page lifetime. Never
include it in a URL, shared source or logs. Reuse it for subsequent calls.
Pairing again rotates the credential for that exact origin, including other
tabs. Revoke it in **Settings → API → Connected apps**. A denied origin or
revocation may appear as a browser network error. Check ix.print before
starting a new connection. Never auto-loop prompts.

The challenge is single-use for 60 seconds. The native prompt has a separate
60-second deadline. Close an expired dialog before trying again. Only one
dialog may be open and prompts are spaced at least 10 seconds apart.
The bridge stores only the credential hash and origin. LAN clients still
need the existing manual setup. Pairing does not enable LAN access.

Discovery also advertises `revisions` for app-owned designs.
A paired credential cannot be sent to the original print endpoints. Keep
using the existing print integration until discovery advertises jobs.

## Register a label design

Copy [starter-label.json](../../examples/starter-label.json) and
[register-preset.mjs](../../examples/register-preset.mjs) next to your
browser module. After calling `listLocalPrinters()` from the previous example,
reuse the credential in that module. No SDK or extra packages are needed.

```js
import { registerPreset } from "./register-preset.mjs";

const bundle = await fetch("./starter-label.json").then(response => response.json());
const ref = await registerPreset(bundle, "starter-label", credential);
```

The helper hashes only the design and sends `{design}` to
`PUT /v2/presets/{name}/revisions/{hash}`. Use lowercase SHA-256 hex over
UTF-8 RFC 8785 canonical JSON. The starter label is 60 × 40 mm and requires
a synthetic `sku`. Its revision is
`4ad7f9f135b070c0465e06761c1e015b6441586ae270bac2a67ab4f00ca89119`.

Keep the returned `{preset, revision}` together. A new hash becomes active
for that name. Repeating a known hash leaves the active revision untouched.
`GET /v2/presets` returns only active references for this origin or manual
token ID. No local preset is overwritten. Media changes require desktop
approval. On `preset_changed`, refresh the active reference before retrying.
On `revision_mismatch`, check the design bytes and hash. Do not auto-retry
a denied prompt.

The request limit is 5 MiB. The local `app-presets.json` catalog retains
old revisions across restarts, including after app revocation. A full
32 MiB catalog rejects new writes with 507 instead of evicting revisions.
Do not bundle real customer data in sample fields.

### Maintaining the contracts

Update the relevant spec and [shared examples](http-fixtures.json) with
each wire change. From the repository root, in a Python 3.12 virtual environment,
run the same contract checks as CI and the in-process HTTP tests.

```sh
python -m pip install openapi-spec-validator==0.7.2 PyYAML==6.0.2
python scripts/check-http-contract.py
cargo test --manifest-path src-tauri/Cargo.toml --lib interfaces::http::tests
```

The Python checks model protocol selection with a stub. The Rust tests
exercise the current handlers using test devices. Neither sends paper to
a real printer.

## Supported topologies

1. **HTTPS web app → ix.print on the user's computer or LAN.** The browser calls
   the bridge directly. Configure the web app's exact origin in **Settings →
   API → Allowed websites** and allow Local Network Access in the browser when
   prompted. The browser token is visible to that web app, so use a dedicated,
   revocable API token and protect the app origin against script injection.
2. **Application server on the same LAN → ix.print on the LAN.** The server
   calls the bridge directly with a bearer token. CORS and website origin
   allowlisting apply to browser requests; server-to-server requests without an
   `Origin` header are not subject to that allowlist.
3. **Cloud application server → customer's private network.** This is not
   automatic. A cloud host cannot route to a customer's private IP unless the
   customer provides a separate network path such as a VPN or managed relay.
   ix.print does not create that path.

The bridge must be enabled. For LAN access, enable LAN access in ix.print and
use the computer's current LAN address and configured port (default `18032`).
Allow that port through the host firewall only on the trusted private network.
If the bridge is loopback-only, a remote browser or LAN server cannot reach it.
The standard bridge uses HTTP; use a trusted LAN or a TLS reverse proxy where
the network is not trusted. Use `Authorization: Bearer <token>` for new
integrations. The `?token=` query form remains accepted for compatibility, but
avoid it: URLs can be exposed through browser history, copied links, or
intermediary logs. Do not include real API tokens in examples or source control.

## Browser origin, token, and Local Network Access

The allowlist entry is an **origin**: scheme, host, and port, with no path. For
the local example below, enter exactly `https://localhost:4173`. A deployed app
must use its own HTTPS origin, for example `https://orders.example.com`.
Requests from a different origin are refused before reaching the handler.

Current browser documentation describes Local Network Access (LNA) as a
permission separate from CORS. Chrome introduced its permission prompt in
Chrome 142; Microsoft Edge began enabling LNA restrictions by default in Edge
143. Both require a secure context for the permission flow. The prompt and
mixed-content behavior depend on browser version, destination address, and
network topology. Users should grant access to the intended application origin
through the browser's normal permission UI. Do not instruct them to disable
browser protections. See [Chrome's LNA guide](https://developer.chrome.com/blog/local-network-access)
and [Microsoft Edge's LNA guide](https://learn.microsoft.com/en-us/deployedge/ms-edge-local-network-access).

The version notes above describe rollout milestones, not a supported-browser
claim. Record the actual stable Chrome and Edge versions and test against a
deployed HTTPS origin before claiming compatibility; see the
[verification matrix](../release-readiness/verification-matrix.md).

## Submit, retry, and interpret status

Call `POST /preflight` with the same designed-preset JSON that will be printed.
Only call `POST /print` if the HTTP request succeeds and the response says
`valid: true`. For each deliberate logical print, use one unique
`Idempotency-Key` (1–128 visible ASCII characters). On timeout or a lost
response, retry the same payload and settings with the **same key**. A changed
payload or settings with that key returns HTTP 409 fingerprint conflict. Keys
are retained for 24 hours and scoped to the API token (or client IP when tokens
are optional). Make a new key only when the user deliberately requests a new
print.

| Response | Meaning and client action |
|---|---|
| `202` | The matching logical job is still active. Keep the key and inspect `job_id`/`/job-status`; do not submit a second job. |
| `409` with the fingerprint-conflict message | The key was already used for different content/settings. Fix the client key/payload pairing; do not retry altered content with the old key. |
| `409`, `code: "outcome_unknown"` | ix.print cannot establish the final result. Check History and the printer queue before deciding whether to create a new job. ix.print will not automatically resubmit it. |
| `429` | Repeated invalid-token attempts temporarily locked the client IP (currently five minutes after ten failures in one minute). Correct the token and wait before retrying; do not loop requests. |

An initial success means ix.print accepted the job from the API request and
submitted it to the operating-system print service. Queue state `completed`
means the spooler reports completion; it still does not prove paper was
physically produced. A queue job can disappear with unknown outcome, and
printer, paper, media, or driver failures can occur after submission.

Callbacks may be delivered more than once. Deduplicate callback handling on
`job_id` + `event`, and return a 2xx response for a delivery already applied.
If a request times out, preserve its idempotency key while resolving the
outcome; never silently turn an uncertain retry into a new print.

## Runnable examples

### Browser from an HTTPS origin

Requires Node.js and [`mkcert`](https://github.com/FiloSottile/mkcert) for a
locally trusted development certificate. From the repository root:

```sh
cd examples/browser-https
mkcert -install
mkcert -cert-file localhost.pem -key-file localhost-key.pem localhost 127.0.0.1 ::1
node server.mjs
```

Open `https://localhost:4173`, add that exact origin to ix.print's website
allowlist, enter an API token and a published designed-preset payload, then
run preflight and print. The token stays in the page's memory. The logical job
key stays in the current tab's session storage; retain it when repeating the
same request. The **Start a new logical job** button creates a different print
identity, so do not use it to recover an unknown result before checking History
and the queue. Localhost development is not a substitute for testing from the
real deployed HTTPS origin.

### Application server on the LAN

Requires Node.js 18 or newer. Edit `examples/server-lan/payload.json` to match
a published designed preset on the target ix.print. In a terminal on the LAN
server:

```sh
export IXPRINT_URL='http://192.168.1.20:18032'
export IXPRINT_TOKEN='your-token-from-ix.print-settings'
export IXPRINT_KEY='order-1234-label-1'
node examples/server-lan/print.mjs examples/server-lan/payload.json
```

Use the exact same `IXPRINT_KEY` and input file to retry that logical job. Set
a new key only for a deliberate new print. The example runs preflight first,
prints HTTP errors, and exits with a distinct status for an unknown outcome.
It does not retry automatically. Restrict token access to the application
server and use TLS or a trusted LAN.

## Troubleshooting checklist

- **Bridge off:** enable Application bridge in ix.print and verify the configured port.
- **Wrong address or port:** test `GET /` from the same network and confirm the ix.print host address did not change.
- **Firewall:** allow the configured port for the trusted private network; do not expose it to the public internet.
- **Browser CORS:** add the exact HTTPS origin under Allowed websites, including non-default port if present.
- **Browser LNA:** use the browser's site permission UI for the intended origin; a CORS allowlist does not grant this permission.
- **Printer offline, out of paper, or driver error:** inspect `/queue`, the OS spooler, printer display, and ix.print History. Resolve the device condition before creating a new logical job.
- **HTTP 401/429:** verify the dedicated token. After the documented lockout, wait before the next attempt; do not keep retrying a bad credential.
- **HTTP 409 unknown:** inspect History and the OS queue. Keep the old key attached to the old logical job while investigating.
