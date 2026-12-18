import { ixprint, starterLabel, type Simulation, type PresetRef } from "@ixprint/sdk";

const data = { sku: "A" };
const options = { simulate: true } as const;
const result: Simulation = await ixprint.print(starterLabel, data, options);
const ref: PresetRef = result.report;
await ixprint.print(ref, [data], options);
await ixprint.print("label", data, options);
const pdf: Blob = await ixprint.preview(ref, data);
const status = await ixprint.status();
if (!status.connected) console.log(status.error.code);
const job = await ixprint.print(ref, data);
await ixprint.jobByKey(job.idempotencyKey);
await ixprint.print(starterLabel, [data, data], { printer: "Office", copies: 2 });
await ixprint.print(pdf, { idempotencyKey: "action" });
await ixprint.print("label", data, {
  printer: "Office",
  paper: "A4",
  requiredFields: ["sku"],
  fallback: async () => pdf,
});
// @ts-expect-error A fallback requires an explicit destination and field contract.
await ixprint.print("label", data, { fallback: async () => pdf });
// @ts-expect-error A PDF cannot fall back to another PDF.
await ixprint.print(pdf, { fallback: async () => pdf });
// @ts-expect-error Simulation requires explicit opt-in.
await ixprint.print(ref, data, { simulate: false });
// @ts-expect-error Records contain scalar fields.
await ixprint.validate(ref, { sku: {} });
