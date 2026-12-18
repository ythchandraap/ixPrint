import starter from "../../examples/starter-label.json";

export type PrintRecord = Record<string, string | number | boolean | null>;
export type PrintData = PrintRecord | readonly PrintRecord[];
export interface Bundle {
  format: string;
  version: number;
  presets: Record<string, { design?: object }>;
}
export interface PresetRef {
  preset: string;
  revision: string;
}
export interface Report extends PresetRef {
  records: number;
  printer: string | null;
  media: string;
}
export interface Simulation {
  pdf: Blob;
  report: Report;
}
export interface Printer {
  name: string;
  status?: string;
}
export interface Job {
  jobId: string;
  status: "processing" | "submitted" | "completed" | "failed" | "unknown";
  printer?: string;
  replayed: boolean;
}
export interface PreviewOptions {
  header?: PrintRecord;
  printer?: string;
  copies?: number;
  paper?: string;
}
export interface PdfOptions {
  printer?: string;
  copies?: number;
  paper?: string;
  idempotencyKey?: string;
  simulate?: never;
}
export interface FallbackContext {
  data: PrintData;
  header?: PrintRecord;
  printer: string;
  paper: string;
  copies: number;
  pages: number;
}
export type PrintOptions = PdfOptions & { header?: PrintRecord } & (
    | { fallback?: never; requiredFields?: never }
    | {
        printer: string;
        paper: string;
        requiredFields: readonly string[];
        fallback: (input: FallbackContext) => Promise<Blob>;
      }
  );
export type PrintResult = Job & { idempotencyKey: string };
export type SimulateOptions = PreviewOptions & { simulate: true };
export type Preset = string | Bundle | PresetRef;
export const starterLabel: Bundle = starter;

export class IxPrintError extends Error {
  readonly name = "IxPrintError";
  constructor(
    public readonly code: string,
    message: string,
    public readonly status?: number,
    public readonly fields?: Record<string, string>,
    public readonly jobId?: string,
    public readonly idempotencyKey?: string,
  ) {
    super(message);
  }
}

function invalid(message: string): never {
  throw new IxPrintError("invalid_input", message);
}
function malformed(): never {
  throw new IxPrintError("invalid_response", "Unexpected ix.print response. Check the bridge version and port.");
}
function object(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
function segment(name: string) {
  if (typeof name !== "string" || !name.trim() || name === "." || name === ".." || /[\\/\x00-\x1f]/.test(name)) {
    invalid("Use a non-empty preset name or job ID without path separators.");
  }
  return encodeURIComponent(name);
}
function snapshot<T>(input: T): T {
  try {
    return JSON.parse(
      JSON.stringify(input, (_, value) => {
        if (typeof value === "number" && !Number.isFinite(value)) invalid("Use finite numbers in JSON.");
        return value;
      }),
    );
  } catch {
    return invalid("Provide JSON data without cycles, BigInt or non-finite numbers.");
  }
}

function canonical(value: unknown): string {
  if (Array.isArray(value)) return "[" + value.map(canonical).join(",") + "]";
  if (!object(value)) return JSON.stringify(value);
  return (
    "{" +
    Object.keys(value)
      .sort()
      .map((k) => JSON.stringify(k) + ":" + canonical(value[k]))
      .join(",") +
    "}"
  );
}
async function revision(design: object) {
  if (!globalThis.crypto?.subtle)
    throw new IxPrintError("secure_context_required", "Use HTTPS or localhost for design registration.");
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(canonical(design)));
  return Array.from(new Uint8Array(digest), (n) => n.toString(16).padStart(2, "0")).join("");
}

interface Capabilities {
  protocol: 2;
  features: string[];
  challenge?: string;
}
function requireFeatures(info: Capabilities, features: string[]) {
  for (const feature of features) {
    if (!info.features.includes(feature)) {
      throw new IxPrintError(
        feature === "preview"
          ? "simulation_unavailable"
          : ["jobs", "pdf_equivalence"].includes(feature)
            ? "upgrade_required"
            : "unsupported_feature",
        `This bridge does not advertise ${feature}. Update ix.print before continuing.`,
      );
    }
  }
}

export function createIxPrint(options: { port?: number; token?: string } = {}) {
  const port = options.port ?? 18032;
  if (!Number.isInteger(port) || port < 1024 || port > 65535) invalid("Choose a local port from 1024 to 65535.");
  const base = `http://127.0.0.1:${port}/v2/`;
  let token = options.token;
  const manual = token !== undefined;
  if (manual && (typeof token !== "string" || !token.trim() || /\s/.test(token)))
    invalid("Provide a valid Bearer credential.");
  let capabilities: Capabilities | undefined;
  let connecting: Promise<Capabilities> | undefined;

  async function request(path: string, method = "GET", body?: unknown, pdf = false, key?: string) {
    const headers: Record<string, string> = {};
    if (key) headers["Idempotency-Key"] = key;
    const multipart = typeof FormData !== "undefined" && body instanceof FormData;
    if (!multipart && body !== undefined) headers["Content-Type"] = "application/json";
    const sent = path !== "capabilities" && path !== "pairings" ? token : undefined;
    if (sent) headers.Authorization = "Bearer " + sent;
    const controller = new AbortController();
    const timeout = setTimeout(() => controller.abort(), method === "GET" ? 5000 : 70000);
    try {
      const response = await fetch(base + path, {
        method,
        headers,
        body: multipart ? body : JSON.stringify(body),
        cache: "no-store",
        credentials: "omit",
        redirect: "error",
        referrerPolicy: "no-referrer",
        signal: controller.signal,
      });
      if (!response.ok) {
        if (response.status === 401 && sent === token && !manual) {
          token = undefined;
          capabilities = undefined;
        }
        const problem = await response.json().catch(() => null);
        let message =
          typeof problem?.message === "string"
            ? problem.message
            : `Bridge returned HTTP ${response.status}. Check ix.print and its API version.`;
        if (problem?.code === "validation_failed" && object(problem.fields)) {
          const path = Object.keys(problem.fields).find((field) => /^data\[\d+\]\.[a-zA-Z0-9_.-]+$/.test(field));
          if (path && problem.fields[path] === "Required") {
            const [record, field] = path.slice(5).split("].");
            message = `Record ${Number(record) + 1} requires "${field}". Enter a value and try again.`;
          }
        }
        throw new IxPrintError(
          typeof problem?.code === "string" ? problem.code : "http_error",
          message,
          response.status,
          problem?.fields,
          problem?.job_id,
          key,
        );
      }
      if (pdf) {
        if (response.headers.get("content-type")?.split(";")[0] !== "application/pdf") malformed();
        const blob = await response.blob();
        if ((await blob.slice(0, 5).text()) !== "%PDF-") malformed();
        return blob;
      }
      return await response.json();
    } catch (e) {
      if (e instanceof IxPrintError) throw e;
      if (controller.signal.aborted)
        throw new IxPrintError("timeout", "ix.print did not respond in time. Check the desktop prompt and bridge.");
      if (e instanceof SyntaxError) malformed();
      throw new IxPrintError(
        "bridge_unreachable",
        "Check that ix.print is running and the browser allows local network access.",
      );
    } finally {
      clearTimeout(timeout);
    }
  }

  async function discover(): Promise<Capabilities> {
    const info = await request("capabilities").catch((error) => {
      if (error instanceof IxPrintError && error.status === 404)
        throw new IxPrintError(
          "upgrade_required",
          "This endpoint lacks v2 discovery. Check the port or update ix.print.",
          404,
        );
      throw error;
    });
    if (info?.protocol === 1) throw new IxPrintError("upgrade_required", "Update ix.print to use HTTP v2.");
    if (
      info?.protocol !== 2 ||
      !Array.isArray(info.features) ||
      !info.features.every((f: unknown) => typeof f === "string")
    )
      malformed();
    return info;
  }

  async function authorize(features: string[]) {
    const info = await discover();
    requireFeatures(info, features);
    if (!token) {
      requireFeatures(info, ["pairing"]);
      if (typeof info.challenge !== "string" || !info.challenge) malformed();
      const result = await request("pairings", "POST", { challenge: info.challenge });
      if (typeof result?.access_token !== "string" || !result.access_token) malformed();
      token = result.access_token;
    }
    capabilities = info;
    return info;
  }

  async function ready(...features: string[]) {
    if (capabilities) return requireFeatures(capabilities, features);
    connecting ??= authorize(features).finally(() => {
      connecting = undefined;
    });
    requireFeatures(await connecting, features);
  }

  async function status() {
    try {
      const info = await discover();
      return { installed: true, connected: true, protocol: info.protocol, features: [...info.features] } as const;
    } catch (e) {
      if (!(e instanceof IxPrintError)) throw e;
      return { installed: null, connected: false, error: e } as const;
    }
  }

  async function registerDesign(bundle: Bundle, name?: string, features: string[] = []): Promise<PresetRef> {
    if (bundle?.format !== "ixprint-presets" || bundle.version !== 2 || !object(bundle.presets))
      invalid("Use an ix.print v2 preset bundle.");
    const names = Object.keys(bundle.presets);
    const preset = name ?? (names.length === 1 ? names[0] : invalid("Select a preset with register(bundle, name)."));
    const encoded = segment(preset);
    const design = Object.prototype.hasOwnProperty.call(bundle.presets, preset) && bundle.presets[preset]?.design;
    if (!object(design)) invalid("Select a preset containing a published design.");
    const copy = snapshot(design);
    const hash = await revision(copy);
    await ready("revisions", ...features);
    const result = await request(`presets/${encoded}/revisions/${hash}`, "PUT", { design: copy });
    if (result?.preset !== preset || result.revision !== hash) malformed();
    return { preset, revision: hash };
  }

  function register(bundle: Bundle, name?: string) {
    return registerDesign(bundle, name);
  }

  async function resolvePreset(source: Preset, features: string[]) {
    let ref: { preset: string; revision?: string };
    if (typeof source === "string") {
      segment(source);
      ref = { preset: source };
    } else if (source && typeof source === "object" && "presets" in source) {
      ref = await registerDesign(source, undefined, features);
    } else {
      if (!source || typeof source.revision !== "string" || !/^[a-f0-9]{64}$/.test(source.revision))
        invalid("Provide a preset name, revision or design bundle.");
      segment(source.preset);
      ref = { preset: source.preset, revision: source.revision };
    }
    await ready(...features);
    return ref;
  }

  async function preflight(
    ref: { preset: string; revision?: string },
    payload: { data: PrintData; header?: PrintRecord; settings: PreviewOptions; simulate: true },
  ) {
    const report = await request("preflight", "POST", { ...payload, preset: ref.preset, revision: ref.revision });
    if (
      report?.preset !== ref.preset ||
      typeof report.revision !== "string" ||
      !/^[a-f0-9]{64}$/.test(report.revision) ||
      (ref.revision !== undefined && ref.revision !== report.revision) ||
      !Number.isInteger(report.records) ||
      report.records < 1 ||
      typeof report.media !== "string" ||
      !(report.printer === null || typeof report.printer === "string")
    )
      malformed();
    return { report: report as Report, input: { ...payload, preset: ref.preset, revision: report.revision } };
  }

  function payloadFor(data: PrintData, options: PreviewOptions) {
    if (!object(data) && !(Array.isArray(data) && data.length && data.every(object)))
      invalid("Provide a record or a non-empty array of records.");
    const { header, printer, copies, paper } = options;
    return snapshot({ data: data as PrintData, header, settings: { printer, copies, paper }, simulate: true as const });
  }
  async function prepare(preset: Preset, data: PrintData, options: PreviewOptions, render: boolean) {
    const payload = payloadFor(data, options);
    const ref = await resolvePreset(preset, render ? ["preflight", "preview"] : ["preflight"]);
    return preflight(ref, payload);
  }

  async function validate(preset: Preset, data: PrintData, options: PreviewOptions = {}) {
    return (await prepare(preset, data, options, false)).report;
  }
  async function simulate(preset: Preset, data: PrintData, options: PreviewOptions): Promise<Simulation> {
    const { report, input } = await prepare(preset, data, options, true);
    const pdf: Blob = await request("preview", "POST", input, true);
    return { report, pdf };
  }
  async function preview(preset: Preset, data: PrintData, options: PreviewOptions = {}) {
    return (await simulate(preset, data, options)).pdf;
  }
  function checkKey(key: string) {
    if (typeof key !== "string" || !/^[!-~]{1,128}$/.test(key))
      invalid("Use an opaque key of 1 to 128 visible ASCII characters.");
    return key;
  }
  function parseJob(result: unknown, id?: string): Job {
    if (
      !object(result) ||
      typeof result.job_id !== "string" ||
      !result.job_id ||
      (id !== undefined && result.job_id !== id) ||
      typeof result.status !== "string" ||
      !["processing", "submitted", "completed", "failed", "unknown"].includes(result.status) ||
      typeof result.replayed !== "boolean" ||
      (result.printer !== undefined && typeof result.printer !== "string")
    )
      malformed();
    return {
      jobId: result.job_id,
      status: result.status as Job["status"],
      printer: result.printer,
      replayed: result.replayed,
    };
  }
  async function jobByKey(key: string): Promise<PrintResult> {
    checkKey(key);
    await ready("jobs");
    return { ...parseJob(await request("jobs/by-key", "GET", undefined, false, key)), idempotencyKey: key };
  }

  async function submit(body: unknown, key: string): Promise<PrintResult> {
    let current: Job | undefined;
    try {
      try {
        current = parseJob(await request("jobs", "POST", body, false, key));
      } catch (e) {
        if (e instanceof IxPrintError && e.status && e.status < 500) throw e;
        current = await jobByKey(key);
      }
      for (const delay of [250, 500, 1000]) {
        if (current.status !== "processing") break;
        await new Promise((resolve) => setTimeout(resolve, delay));
        current = await job(current.jobId);
      }
    } catch (e) {
      if (e instanceof IxPrintError && e.idempotencyKey === key && e.status && e.status < 500 && e.status !== 404)
        throw e;
      throw new IxPrintError(
        "outcome_unknown",
        "Check jobByKey with the original key and History before printing again.",
        undefined,
        undefined,
        current?.jobId,
        key,
      );
    }
    if (current.status === "unknown")
      throw new IxPrintError(
        "outcome_unknown",
        "Check History and the printer queue.",
        undefined,
        undefined,
        current.jobId,
        key,
      );
    if (current.status === "failed")
      throw new IxPrintError(
        "job_failed",
        "Check the document and printer in History.",
        undefined,
        undefined,
        current.jobId,
        key,
      );
    return { ...current, idempotencyKey: key };
  }

  async function pdfBody(file: Blob, settings: PreviewOptions, pages?: number) {
    if (
      !(file instanceof Blob) ||
      file.type !== "application/pdf" ||
      file.size > 200 * 1024 * 1024 ||
      (await file.slice(0, 5).text()) !== "%PDF-"
    )
      invalid("Provide an application/pdf Blob or File up to 200 MiB.");
    const form = new FormData();
    form.append("file", file, "document.pdf");
    form.append("metadata", JSON.stringify({ settings, expected_pages: pages }));
    return form;
  }

  async function fallbackBody(
    options: PrintOptions,
    payload: ReturnType<typeof payloadFor>,
    key: string,
    design?: object,
  ) {
    const { printer, paper, copies = 1 } = payload.settings;
    const { data, header } = payload;
    const rows = Array.isArray(data) ? data : [data];
    const { fallback, requiredFields } = options;
    const standard = /^(A[3-6]|B5|F4|Letter|Legal)$/i.test(paper ?? "");
    const dimensions = /^([0-9]+(?:\.[0-9]+)?)x([0-9]+(?:\.[0-9]+)?)mm$/i
      .exec(paper ?? "")
      ?.slice(1)
      .map(Number);
    if (
      typeof fallback !== "function" ||
      !printer ||
      !paper ||
      !Array.isArray(requiredFields) ||
      (!standard && !dimensions?.every((mm) => mm >= 10 && mm <= 2000))
    )
      throw new IxPrintError(
        "unsafe_fallback",
        "Specify the printer, fixed paper size and requiredFields for PDF fallback.",
      );
    if (design) {
      if (
        !object(design) ||
        !dimensions ||
        design.width_mm !== dimensions[0] ||
        design.height_mm !== dimensions[1] ||
        (design.layout !== undefined && (!object(design.layout) || design.layout.mode !== "label"))
      )
        throw new IxPrintError(
          "unsafe_fallback",
          "Use a one-page label and the bundle's exact width and height in mm.",
        );
      if (
        Array.isArray(design.required_fields) &&
        design.required_fields.some((field) => !requiredFields.includes(field))
      )
        throw new IxPrintError("unsafe_fallback", "Include all bundle requirements in requiredFields.");
    }
    for (const field of requiredFields) {
      if (
        typeof field !== "string" ||
        !field.trim() ||
        rows.some((row) => !Object.prototype.hasOwnProperty.call(row, field) || !String(row[field] ?? "").trim())
      )
        throw new IxPrintError("validation_failed", "Supply every required field before generating a PDF.");
    }
    await ready("pdf_equivalence", "printers");
    const target = (await printers()).find((p) => p.name === printer);
    if (!target || !["Normal", "Ready", "Printing"].includes(target.status ?? ""))
      throw new IxPrintError("printer_unavailable", "Check the selected printer and its status.");
    const previous = await jobByKey(key).catch((e) => {
      if (e instanceof IxPrintError && e.status === 404 && e.code === "job_not_found") return null;
      throw e;
    });
    if (previous)
      throw new IxPrintError(
        "idempotency_conflict",
        "This key already has a job. Inspect it before printing again.",
        409,
        undefined,
        previous.jobId,
        key,
      );
    let file: Blob;
    try {
      file = await fallback({ data, header, printer, paper, copies, pages: rows.length });
    } catch {
      throw new IxPrintError("fallback_failed", "PDF generation failed. No job was submitted.");
    }
    return pdfBody(file, { printer, paper, copies }, rows.length);
  }

  async function print(preset: Preset, data: PrintData, options: SimulateOptions): Promise<Simulation>;
  async function print(preset: Preset, data: PrintData, options?: PrintOptions): Promise<PrintResult>;
  async function print(file: Blob, options?: PdfOptions): Promise<PrintResult>;
  async function print(
    source: Preset | Blob,
    data?: PrintData | PdfOptions,
    options?: SimulateOptions | PrintOptions,
  ): Promise<Simulation | PrintResult> {
    const file = source instanceof Blob;
    if (!file && options?.simulate === true) return simulate(source, data as PrintData, options);
    const opts = (file ? data : options) ?? {};
    if (
      !object(opts) ||
      (file && options !== undefined) ||
      Object.keys(opts).some(
        (k) =>
          ![
            "printer",
            "copies",
            "paper",
            "idempotencyKey",
            ...(file ? [] : ["header", "fallback", "requiredFields"]),
          ].includes(k),
      )
    )
      invalid("Check print options. Use { simulate: true } only with a preset.");
    const physical = { ...opts } as PrintOptions;
    if (physical.requiredFields !== undefined) physical.requiredFields = snapshot(physical.requiredFields);
    const { printer, paper, copies, idempotencyKey } = physical;
    if (
      (printer !== undefined && (typeof printer !== "string" || !printer.trim())) ||
      (paper !== undefined && (typeof paper !== "string" || !paper.trim())) ||
      (copies !== undefined && (!Number.isInteger(copies) || copies < 1 || copies > 999))
    )
      invalid("Check printer, paper and copies (1–999).");
    if (idempotencyKey === undefined && !globalThis.crypto?.randomUUID)
      throw new IxPrintError("secure_context_required", "Use HTTPS or localhost to generate a print key.");
    const key = checkKey(idempotencyKey === undefined ? crypto.randomUUID() : idempotencyKey);
    if (file) {
      const form = await pdfBody(source, { printer, paper, copies });
      await ready("jobs");
      return submit(form, key);
    }
    const payload = payloadFor(data as PrintData, physical);
    const rows = Array.isArray(payload.data) ? payload.data : [payload.data];
    if (
      rows.length > 500 ||
      [...rows, payload.header ?? {}].some(
        (row) => !object(row) || Object.values(row).some((v) => v !== null && typeof v === "object"),
      )
    )
      invalid("Send up to 500 records with scalar values.");
    const preset = physical.fallback ? snapshot(source) : source;
    const ref = await resolvePreset(preset, ["jobs", "preflight"]);
    let prepared;
    try {
      prepared = await preflight(ref, payload);
    } catch (e) {
      if (
        !(e instanceof IxPrintError) ||
        !physical.fallback ||
        e.fields ||
        ![404, 422].includes(e.status ?? 0) ||
        !["preset_missing", "preset_unpublished"].includes(e.code)
      )
        throw e;
      const design = typeof preset !== "string" && "presets" in preset ? preset.presets[ref.preset].design : undefined;
      const form = await fallbackBody(physical, payload, key, design);
      return submit(form, key);
    }
    if (prepared.report.records !== rows.length || (printer !== undefined && prepared.report.printer !== printer))
      malformed();
    const { simulate: _, ...body } = prepared.input;
    return submit(body, key);
  }
  async function presets(): Promise<PresetRef[]> {
    await ready("revisions");
    const list = await request("presets");
    if (
      !Array.isArray(list) ||
      !list.every((item) => typeof item?.preset === "string" && typeof item.revision === "string")
    )
      malformed();
    return list;
  }
  async function printers(): Promise<Printer[]> {
    await ready("printers");
    const list = await request("printers");
    if (!Array.isArray(list) || !list.every((item) => typeof item?.name === "string")) malformed();
    return list;
  }
  async function job(id: string): Promise<Job> {
    const key = segment(id);
    if (key === "by-key") invalid("Use a job ID, not a reserved route.");
    await ready("jobs");
    return parseJob(await request("jobs/" + key), id);
  }

  return {
    starterLabel,
    print,
    validate,
    preview,
    printers,
    presets,
    status,
    job,
    jobByKey,
    register,
    connect: () => ready(),
  };
}

export const ixprint = createIxPrint();
