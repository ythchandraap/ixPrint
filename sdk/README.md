# First label with ix.print

Start the desktop build that includes HTTP v2 and PDF simulation. Leave the default bridge settings in place. Serve your web app on localhost or HTTPS. You do not need a printer, token, IP address or allowlist entry.

**Use the simulation examples below first.** Omitting `simulate: true` sends a physical job in SDK 0.2.0.

## Installation

Use the local files from the same build. From a source checkout, run `bun install --frozen-lockfile` and `bun run pack:sdk` to produce both files in `sdk/dist`. The package is not on the public npm registry.

Choose one path.

- **npm** – Copy `ixprint-sdk-0.2.0.tgz` into your browser project and run the command below. Use a bundler that supports ES modules.
- **Plain JavaScript** – Copy `ixprint.min.js` next to your HTML file. No package manager or build step is required.

```sh
npm install --offline ./ixprint-sdk-0.2.0.tgz
```

## Preview a label

Add these elements to a blank page. The input contains synthetic data. Keep the page open for the second preview.

```html
<label>Sample SKU <input id="sku" value="DEMO-001"></label>
<button id="simulate" type="button">Preview label</button>
<iframe id="preview" title="Label preview" width="100%" height="400"></iframe>
```

### npm

Load your entry point after the elements.

```html
<script type="module" src="./main.js"></script>
```

Paste this into `main.js`.

```js
import { ixprint } from "@ixprint/sdk";

document.querySelector("#simulate").onclick = async () => {
  document.querySelector("#preview").src = URL.createObjectURL(
    await ixprint.print(ixprint.starterLabel, { sku: document.querySelector("#sku").value }, { simulate: true })
      .then(({ pdf }) => pdf)
      .catch(error => new Blob([error.message], { type: "text/plain;charset=utf-8" }))
  );
};
```

### Plain JavaScript

Load the scripts after the elements, in this order.

```html
<script src="./ixprint.min.js"></script>
<script src="./main.js"></script>
```

Paste this into `main.js`.

```js
document.querySelector("#simulate").onclick = async () => {
  document.querySelector("#preview").src = URL.createObjectURL(
    await ixprint.print(ixprint.starterLabel, { sku: document.querySelector("#sku").value }, { simulate: true })
      .then(({ pdf }) => pdf)
      .catch(error => new Blob([error.message], { type: "text/plain;charset=utf-8" }))
  );
};
```

## Check the result

Click **Preview label**. If the browser requests local network access, verify the site first. Approve the matching origin in ix.print. Expect one 60 × 40 mm page showing **DEMO-001**. Change the SKU to **DEMO-002** and click again. The same page should show the new value without another ix.print prompt. The first request registers the starter bundle. The second reuses the installed revision.

In a long-lived app, revoke each old object URL when its viewer closes. If your browser downloads PDFs instead of embedding them, inspect the downloaded PDF. Neither example submits a job.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| No preview | Check the preview area and browser console. Verify the script paths, local network permission and whether the page is on localhost or HTTPS. |
| `pairing_denied` or `pairing_expired` | Check the origin in the desktop prompt. Wait at least ten seconds, then initiate a new preview if you trust the site. |
| `validation_failed` | Inspect `error.fields`. For example, `data[0].sku` means the first record needs a nonempty SKU. Correct the value and preview again. The preview area displays the error instead of the previous PDF. |
| `bridge_unreachable` | Open ix.print and check **Settings → Application bridge**. Check browser permissions. An unreachable bridge does not establish that the app is missing. |
| `simulation_unavailable` or `upgrade_required` | Check the desktop version and PDF engine. Keep simulation enabled. |

For an HTTP integration, see [pairing and consent](../docs/integrations/http-api.md#local-browser-pairing), [preset registration](../docs/integrations/http-api.md#register-a-label-design) and the [simulator example](../examples/simulate-label.mjs) in the source repository.

The client keeps the credential in memory and reuses it for later calls. Reloading the page loses the credential. Pairing again rotates access for other tabs on the same origin. Revoke access in **Settings → API → Connected apps**.

The SDK registers the design, validates the data and pins the revision for preview. For a bundle with several designs, call `const ref = await ixprint.register(bundle, "label")` and pass `ref` as the first argument. A name alone selects the active revision.

- `status()` checks the bridge without prompting. If unreachable, `connected` is false and `installed` is null. Check the bridge port and browser permissions.
- `validate(ref, data)` returns a report. `preview(ref, data)` returns a PDF Blob.
- `printers()` and `presets()` list printers and revisions available to the caller.
- `job(id)` requires the bridge to advertise jobs. Preview errors never trigger physical printing.

Catch `IxPrintError` and use `code`, `message`, optional HTTP `status`, `fields` and `jobId` to guide recovery. After a denial or revocation, let the user initiate reconnection. Avoid automatic retries.

Use `createIxPrint({ port: 18032 })` for a custom local client. Trusted integrations can supply an existing token at runtime with `createIxPrint({ token })`. Never embed credentials in distributed JavaScript, URLs or logs.

## Direct print in 0.2.0

**Omitting `simulate: true` now sends a physical job.** Keep simulation explicit in demos and tests. Call one of these examples from a deliberate print action. Each call creates a new key by default.

```js
// One record with automatic registration
const job = await ixprint.print(ixprint.starterLabel, { sku: "A-1" });
```

```js
// A batch using the active revision of an existing preset
const batch = await ixprint.print("starter-label", [{ sku: "A-1" }, { sku: "A-2" }], {
  printer: "Office",
  copies: 2,
});
```

```js
// A PDF File or Blob with MIME type application/pdf
const documentJob = await ixprint.print(pdfFile, { printer: "Office", paper: "A4" });
```

A string always names a preset. The SDK pins the preflight revision, including when another tab publishes an update. Set `printer` when the destination matters. Otherwise the bridge resolves local settings. A bridge without jobs returns `upgrade_required`. The SDK never switches to the legacy print route.

### Recover a lost response

For recovery across reloads, store an opaque key with the action before submitting. Disable the button while the action is pending. Never put personal data or credentials in a key.

```js
const key = crypto.randomUUID();
sessionStorage.setItem("pendingPrint", key);
const job = await ixprint.print("starter-label", { sku: "A-1" }, { idempotencyKey: key });
if (job.status === "submitted") sessionStorage.removeItem("pendingPrint");
```

After a reload, use a separate status action. This example assumes one pending action per tab.

```js
const pending = sessionStorage.getItem("pendingPrint");
if (pending) {
  const job = await ixprint.jobByKey(pending);
  if (job.status === "submitted") sessionStorage.removeItem("pendingPrint");
}
```

A lost submission response triggers a lookup with the original key. The SDK polls a processing job by ID up to three times. If it still returns `processing`, check `ixprint.job(job.jobId)` later. `submitted` means the OS accepted the job. It does not confirm paper output.

A physical print result includes `jobId`, `status`, `printer` when known, `replayed` and `idempotencyKey`. On a submission error, retain `error.idempotencyKey` and `error.jobId` when available. For `idempotency_conflict`, inspect the original action. For `outcome_unknown`, a missing lookup or an expired key, check History and the printer queue. Never automatically create another job. Replay is available for 24 hours.

### Optional PDF fallback

Use this only for a fixed-size label with one page per record. For a named preset, the developer declares the required fields and exact media because the missing design cannot supply them. For a bundle, match its dimensions in millimetres and include all its required fields. The application supplies the PDF generator.

```js
const job = await ixprint.print("shipping", [{ sku: "A-1" }, { sku: "A-2" }], {
  printer: "Office",
  paper: "60x40mm",
  copies: 2,
  requiredFields: ["sku"],
  fallback: async ({ data, paper, pages }) => makeShippingPdf(data, paper, pages),
});
```

Return one `application/pdf` Blob with two pages for this example. The bridge applies the two copies. The generator is responsible for equivalent label content. The bridge checks the local printer, page count and each page's dimensions within 0.5 mm before submission.

Only a preflight response of `preset_missing` or `preset_unpublished` can trigger the callback. A bridge must advertise `pdf_equivalence`. Missing fields, denied access, an offline or unknown printer, registration errors and uncertain submissions stop the flow. The SDK never sends a fallback after a job POST.
