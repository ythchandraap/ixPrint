import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { assess } from "../../scripts/check-preview-sessions.mjs";

const blank = readFileSync("docs/release-readiness/first-preview-sessions.md", "utf8");
const completed = blank.replace(
  /^(\| [NJ]\d \| (?:npm|Script) \|).*$/gm,
  "$1 60 | 299,9 | 5 | 1 + 0 | 2 | 0 | tidak | 0 | ya | — |",
);
test("missing observations are never counted as completed", () => {
  assert.equal(assess(blank).incomplete.length, 8);
  assert.equal(assess(completed.replace("299,9", "—")).status, "BELUM LENGKAP");
});
test("strict five minute limit, independent completion and per-path threshold", () => {
  const seven = completed.replace("299,9", "300");
  assert.equal(assess(seven).status, "TARGET SIMULASI TERCAPAI");
  assert.deepEqual(assess(seven).passed, { npm: 3, script: 4 });
  assert.equal(assess(seven.replace("299,9", "300")).status, "TARGET BELUM TERCAPAI");
  assert.equal(assess(completed.replace("| tidak |", "| ya |")).total, 7);
});
test("consent, network settings, wrong output and OS jobs override timing", () => {
  for (const input of [
    completed.replace("1 + 0", "1 + 1"),
    completed.replace("2 | 0", "2 | 1"),
    completed.replace("0 | ya", "0 | tidak"),
    completed.replace("0 | ya", "1 | ya").replace("299,9", "—"),
  ]) {
    assert.equal(assess(input).status, "TERBLOKIR");
  }
});
test("reject duplicate identities, switched paths and invalid timings", () => {
  for (const input of [
    completed.replace("N1", "N2"),
    completed.replace("N1 | npm", "N1 | Script"),
    completed.replace("299,9", "-1"),
  ])
    assert.throws(() => assess(input));
});
