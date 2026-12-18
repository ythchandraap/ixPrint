// Accept JSON data only. Sorting an object's keys before JSON.stringify
// would still reorder integer-like keys such as "10" and "2".
function canonicalJson(value) {
  if (Array.isArray(value)) return "[" + value.map(canonicalJson).join(",") + "]";
  if (value && typeof value === "object") {
    const entries = Object.keys(value)
      .sort()
      .map((key) => JSON.stringify(key) + ":" + canonicalJson(value[key]));
    return "{" + entries.join(",") + "}";
  }
  return JSON.stringify(value);
}

export async function designRevision(design) {
  const bytes = new TextEncoder().encode(canonicalJson(design));
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export async function registerPreset(bundle, name, credential) {
  const design = bundle.presets?.[name]?.design;
  if (!design || !credential) throw new Error("Select a design and connect to ix.print first.");
  const hash = await designRevision(design);
  const path = "/v2/presets/" + encodeURIComponent(name) + "/revisions/" + hash;
  const response = await fetch("http://127.0.0.1:18032" + path, {
    method: "PUT",
    redirect: "error",
    headers: { Authorization: "Bearer " + credential, "Content-Type": "application/json" },
    body: JSON.stringify({ design }),
  });
  const result = await response.json();
  if (!response.ok) throw Object.assign(new Error(result.message), { code: result.code });
  return result;
}
