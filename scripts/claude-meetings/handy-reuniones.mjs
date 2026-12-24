// Lector de las reuniones de Handy para la ingesta diaria con Claude.
//
//   node handy-reuniones.mjs pending     reuniones nuevas, cambiadas y anteriores (JSON)
//   node handy-reuniones.mjs show <id>   la reunión completa, lista para ingerir
//   node handy-reuniones.mjs mark <id>   registrarla como ingerida (solo al terminar)
//
// Abre las bases de Handy en solo lectura. Lo único que escribe es el control
// `claude-ingest.json`, junto a ellas. HANDY_DATA cambia la carpeta de datos.
import { createHash } from "node:crypto";
import { existsSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath, pathToFileURL } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));

export const dataDir = () =>
  process.env.HANDY_DATA ?? join(HERE, "..", "..", "Programa", "Data");

const pad = (n) => String(n).padStart(2, "0");

const localDate = (unix) => {
  const d = new Date(unix * 1000);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
};

const clock = (secs) => {
  const s = Math.max(0, Math.floor(secs));
  const hours = Math.floor(s / 3600);
  const rest = `${pad(Math.floor(s / 60) % 60)}:${pad(s % 60)}`;
  return hours ? `${hours}:${rest}` : rest;
};

const label = (meeting, speaker) =>
  meeting.names[speaker] ??
  (speaker > 0 ? `Hablante ${speaker}` : "Hablante ?");

/** Changes whenever the title, the speaker names or the text do. */
export const signature = (m) =>
  createHash("sha256")
    .update(
      JSON.stringify([
        m.name,
        Object.entries(m.names).sort(([a], [b]) => a.localeCompare(b)),
        m.utterances.map((u) => [u.speaker, u.text]),
      ]),
    )
    .digest("hex");

const columns = (db) =>
  new Set(
    db
      .prepare("SELECT name FROM pragma_table_info('meetings')")
      .all()
      .map((c) => c.name),
  );

export const readMeetings = (dir) => {
  const db = new DatabaseSync(join(dir, "meetings.db"), { readOnly: true });
  try {
    // Installed versions of Handy may predate the newest columns.
    const has = columns(db);
    const optional = (name, fallback) =>
      has.has(name) ? name : `${fallback} AS ${name}`;
    return db
      .prepare(
        `SELECT id, started_at, ended_at, name, utterances_json, speaker_names_json,
                source_history_id, diarized_at,
                ${optional("raw_text", "NULL")}, ${optional("claude_excluded", "0")}
         FROM meetings ORDER BY started_at`,
      )
      .all()
      .map((r) => ({
        id: r.id,
        startedAt: r.started_at,
        endedAt: r.ended_at,
        createdAt: r.diarized_at ?? r.ended_at,
        name: r.name,
        utterances: JSON.parse(r.utterances_json),
        names: JSON.parse(r.speaker_names_json),
        historyId: r.source_history_id,
        rawText: r.raw_text,
        excluded: Boolean(r.claude_excluded),
      }));
  } finally {
    db.close();
  }
};

const LEDGER = "claude-ingest.json";

const startOfToday = () => {
  const d = new Date();
  return Math.floor(
    new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() / 1000,
  );
};

export const readLedger = (dir) => {
  const path = join(dir, LEDGER);
  if (!existsSync(path)) return { activatedAt: startOfToday(), ingested: {} };
  return JSON.parse(readFileSync(path, "utf8"));
};

const writeLedger = (dir, ledger) => {
  const path = join(dir, LEDGER);
  writeFileSync(`${path}.tmp`, `${JSON.stringify(ledger, null, 2)}\n`);
  renameSync(`${path}.tmp`, path);
};

const brief = (m) => {
  const speakers = [...new Set(m.utterances.map((u) => u.speaker))].sort(
    (a, b) => a - b,
  );
  return {
    handy_id: m.id,
    titulo: m.name || "(sin título)",
    fecha: localDate(m.startedAt),
    minutos: Math.round((m.endedAt - m.startedAt) / 60),
    hablantes: [...new Set(speakers.map((s) => label(m, s)))],
    sin_identificar: speakers.filter((s) => !m.names[s]).length,
  };
};

/** Sorts meetings into what the daily run must do with each. */
export const pending = (meetings, ledger) => {
  const out = { nuevas: [], cambiadas: [], anteriores: [], excluidas: 0 };
  for (const m of meetings) {
    const done = ledger.ingested[m.id];
    if (m.excluded) out.excluidas += 1;
    else if (done) {
      if (done.signature !== signature(m)) out.cambiadas.push(brief(m));
    } else if (m.utterances.length === 0) continue;
    else if (m.createdAt >= ledger.activatedAt) out.nuevas.push(brief(m));
    else out.anteriores.push(brief(m));
  }
  return out;
};

const historyText = (dir, historyId) => {
  const path = join(dir, "history.db");
  if (historyId == null || !existsSync(path)) return null;
  const db = new DatabaseSync(path, { readOnly: true });
  try {
    const row = db
      .prepare(
        "SELECT transcription_text AS text FROM transcription_history WHERE id = ?",
      )
      .get(historyId);
    return row?.text ?? null;
  } finally {
    db.close();
  }
};

export const document = (m, raw) => {
  const info = brief(m);
  const diarized = m.utterances
    .map((u) => `**[${clock(u.start)}] ${label(m, u.speaker)}:** ${u.text}`)
    .join("\n\n");
  return `# ${info.titulo}

- handy_id: ${info.handy_id}
- Fecha: ${info.fecha}
- Duración: ${info.minutos} min
- Hablantes: ${info.hablantes.join(", ")}

## Transcripción diarizada

${diarized}

## Transcripción original (sin diarizar)

${raw?.trim() || "(No disponible: Handy ya no conserva el texto original de esta reunión.)"}
`;
};

const main = ([command, idText]) => {
  const dir = dataDir();
  const meetings = readMeetings(dir);
  const ledger = readLedger(dir);
  if (command === "pending") {
    // The first run fixes the starting point.
    if (!existsSync(join(dir, LEDGER))) writeLedger(dir, ledger);
    console.log(JSON.stringify(pending(meetings, ledger), null, 2));
    return;
  }
  const id = Number(idText);
  const meeting = meetings.find((m) => m.id === id);
  if (!["show", "mark"].includes(command) || !idText) {
    throw new Error("Uso: handy-reuniones.mjs pending | show <id> | mark <id>");
  }
  if (!meeting) throw new Error(`No existe la reunión ${idText}`);
  if (meeting.excluded) {
    throw new Error(`La reunión ${id} está marcada «No enviar a Claude»`);
  }
  if (command === "show") {
    const raw = historyText(dir, meeting.historyId)?.trim() || meeting.rawText;
    console.log(document(meeting, raw));
    return;
  }
  ledger.ingested[id] = {
    signature: signature(meeting),
    at: new Date().toISOString(),
  };
  writeLedger(dir, ledger);
  console.log(`Reunión ${id} registrada como ingerida.`);
};

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(process.argv[1]).href
) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
