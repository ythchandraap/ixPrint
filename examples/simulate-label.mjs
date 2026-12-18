import { registerPreset } from "./register-preset.mjs";

const bridge = "http://127.0.0.1:18032";
let credential;

async function request(path, body) {
  const headers = {};
  if (body) headers["Content-Type"] = "application/json";
  if (credential) headers.Authorization = "Bearer " + credential;
  const response = await fetch(bridge + path, {
    method: body ? "POST" : "GET",
    headers,
    body: JSON.stringify(body),
    cache: "no-store",
    redirect: "error",
  });
  if (!response.ok) {
    const problem = await response.json().catch(() => ({}));
    throw Object.assign(new Error(problem.message || "Check the local ix.print bridge."), {
      code: problem.code || "simulation_unavailable",
      fields: problem.fields,
    });
  }
  if (path !== "/v2/preview") return response.json();
  if (response.headers.get("content-type")?.split(";")[0] !== "application/pdf") {
    throw new Error("Expected a PDF preview from ix.print.");
  }
  return response.blob();
}

export async function simulateLabel(data) {
  const bundle = await fetch(new URL("./starter-label.json", import.meta.url)).then((response) => response.json());
  if (!credential) {
    const { challenge, features } = await request("/v2/capabilities");
    if (
      !challenge ||
      !["pairing", "revisions", "preflight", "preview"].every((feature) => features?.includes(feature))
    ) {
      throw new Error("This bridge does not support local label simulation.");
    }
    const pairing = await request("/v2/pairings", { challenge });
    credential = pairing.access_token;
  }
  const ref = await registerPreset(bundle, "starter-label", credential);
  const input = { ...ref, data, simulate: true };
  const report = await request("/v2/preflight", input);
  const pdf = await request("/v2/preview", input);
  return { pdf, report };
}
