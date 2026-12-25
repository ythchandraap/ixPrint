import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const header =
  "ID|Jalur|Instalasi desktop|Pertama|Ulang|Izin ix.print awal + ulang|Prompt browser|Input jaringan manual|Bantuan|Job OS|Kedua PDF benar|Lulus";
const ids = ["N1", "N2", "N3", "N4", "J1", "J2", "J3", "J4"];
const seconds = /^\d+([.,]\d+)?$/;
const integer = /^\d+$/;
const boolean = /^(ya|tidak)$/;
const fields = [
  /^(tidak diukur|\d+([.,]\d+)?)$/,
  seconds,
  seconds,
  /^\d+\s*\+\s*\d+$/,
  integer,
  integer,
  boolean,
  integer,
  boolean,
];

export function assess(markdown) {
  const rows = markdown.split(/\r?\n/).map((line) =>
    line
      .trim()
      .slice(1, -1)
      .split("|")
      .map((value) => value.trim()),
  );
  const start = rows.findIndex((row) => row.join("|") === header);
  if (start < 0) throw Error("Gunakan tabel sesi asli dengan urutan kolom yang sama.");
  const sessions = new Map();
  for (const row of rows.slice(start + 2)) {
    if (row.length === 1) break;
    const [id, path, ...values] = row;
    if (!ids.includes(id) || sessions.has(id) || row.length !== 12 || path !== (id.startsWith("N") ? "npm" : "Script"))
      throw Error("Periksa ID unik N1–N4 dan J1–J4, jalur, serta jumlah kolom.");
    sessions.set(id, values);
  }
  const incomplete = [],
    blocked = [],
    missed = [];
  const passed = { npm: 0, script: 0 };
  for (const id of ids) {
    const values = sessions.get(id);
    if (!values) {
      incomplete.push(id);
      continue;
    }
    let complete = true;
    fields.forEach((pattern, i) => {
      const value = values[i];
      if (!value || value === "—") {
        complete = false;
        return;
      }
      if (!pattern.test(value)) throw Error(`${id} · periksa kolom ${header.split("|")[i + 2]}.`);
    });
    const [, first, , consent, , manual, help, jobs, correct] = values;
    if (Number(jobs) > 0) blocked.push(id + " · job OS saat simulasi");
    if (Number(manual) > 0) blocked.push(id + " · konfigurasi manual");
    if (consent.includes("+") && consent.replace(/\s/g, "") !== "1+0") blocked.push(id + " · persetujuan");
    if (correct === "tidak") blocked.push(id + " · hasil PDF salah");
    if (!complete) {
      incomplete.push(id);
      continue;
    }
    if (Number(first.replace(",", ".")) >= 300 || help === "ya" || correct !== "ya") missed.push(id);
    else passed[id.startsWith("N") ? "npm" : "script"]++;
  }
  const total = passed.npm + passed.script;
  const status = blocked.length
    ? "TERBLOKIR"
    : incomplete.length
      ? "BELUM LENGKAP"
      : total >= 7 && passed.npm >= 3 && passed.script >= 3
        ? "TARGET SIMULASI TERCAPAI"
        : "TARGET BELUM TERCAPAI";
  return { status, passed, total, incomplete, blocked, missed };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const report = assess(readFileSync(process.argv[2] ?? "docs/release-readiness/first-preview-sessions.md", "utf8"));
    const { status, passed, total, incomplete, blocked, missed } = report;
    console.log(status);
    console.log(
      `Sesi lengkap ${8 - incomplete.length}/8 · mandiri <300 detik ${total}/8 · npm ${passed.npm}/4 · script ${passed.script}/4`,
    );
    if (incomplete.length) console.log("Belum lengkap", incomplete.join(", "));
    if (missed.length) console.log("Periksa log kegagalan dan uji ulang", missed.join(", "));
    for (const reason of blocked) console.log(reason);
    console.log("Keputusan rilis tetap memerlukan tinjauan log, installer, dan hasil perangkat fisik.");
    if (status !== "TARGET SIMULASI TERCAPAI") process.exitCode = 1;
  } catch (error) {
    console.error(error.message);
    process.exitCode = 2;
  }
}
