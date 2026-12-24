import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";

const SCRIPT = fileURLToPath(new URL("handy-reuniones.mjs", import.meta.url));
const now = Math.floor(Date.now() / 1000);
let dir;

const run = (...args) =>
  execFileSync(process.execPath, ["--no-warnings", SCRIPT, ...args], {
    env: { ...process.env, HANDY_DATA: dir },
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
const pending = () => JSON.parse(run("pending"));
const ids = (list) => list.map((m) => m.handy_id);

const sql = (statement, ...args) => {
  const db = new DatabaseSync(join(dir, "meetings.db"));
  db.prepare(statement).run(...args);
  db.close();
};

before(() => {
  dir = mkdtempSync(join(tmpdir(), "handy-reuniones-"));
  sql(`CREATE TABLE meetings (id INTEGER PRIMARY KEY, started_at, ended_at, name,
    utterances_json, speaker_names_json, source_history_id, diarized_at, raw_text, claude_excluded)`);
  const add = (id, at, name, excluded, raw) =>
    sql(
      "INSERT INTO meetings VALUES (?,?,?,?,?,?,?,?,?,?)",
      id,
      at,
      at + 600,
      name,
      JSON.stringify([
        { speaker: 1, start: 1, end: 2, text: "Hola" },
        { speaker: 2, start: 62, end: 65, text: "Buenas" },
      ]),
      JSON.stringify({ 1: "Ana" }),
      null,
      at,
      raw,
      excluded,
    );
  add(1, now - 30 * 86400, "Vieja", 0, null);
  add(2, now, "Weekly", 0, "hola buenas");
  add(3, now, "Privada", 1, null);
});
after(() => rmSync(dir, { recursive: true, force: true }));

test("separates new, older and excluded meetings", () => {
  const p = pending();
  assert.deepEqual(ids(p.nuevas), [2]);
  assert.deepEqual(ids(p.anteriores), [1]);
  assert.equal(p.excluidas, 1);
  assert.deepEqual(p.nuevas[0].hablantes, ["Ana", "Hablante 2"]);
  assert.equal(p.nuevas[0].sin_identificar, 1);
});

test("shows both transcripts", () => {
  const text = run("show", "2");
  assert.match(text, /handy_id: 2/);
  assert.match(text, /\*\*\[01:02\] Hablante 2:\*\* Buenas/);
  assert.match(text, /sin diarizar\)\n\nhola buenas/);
  assert.match(run("show", "1"), /No disponible/);
});

test("refuses excluded and unknown meetings", () => {
  assert.throws(() => run("show", "3"), /No enviar a Claude/);
  assert.throws(() => run("mark", "99"), /No existe/);
});

test("a marked meeting returns only when it changes", () => {
  run("mark", "2");
  assert.deepEqual(ids(pending().nuevas), []);
  assert.deepEqual(ids(pending().cambiadas), []);
  sql(
    "UPDATE meetings SET speaker_names_json = ? WHERE id = 2",
    JSON.stringify({ 1: "Ana", 2: "Luis" }),
  );
  assert.deepEqual(ids(pending().cambiadas), [2]);
});
