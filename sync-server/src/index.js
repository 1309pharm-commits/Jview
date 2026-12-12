// DejaView's own sync server, a Cloudflare Worker over a D1 database.
//
// It does what the test cloud in the app does (src/sync/transport/mock.rs), which the sync
// engine's tests define: records with change tags, a change log a device fetches from, and one
// zone that can be deleted. The app's HttpTransport (src/sync/transport/http.rs) is its only
// client. One person, one account: every device holds the same token.
//
// Endpoints, all under /v1 and all needing `Authorization: Bearer <SYNC_TOKEN>`:
//   GET    /v1/account                  -> {user_hash}
//   POST   /v1/zone                     -> {}            (make the zone if it is gone)
//   DELETE /v1/zone                     -> {}            (delete every record)
//   POST   /v1/send   {device, changes} -> {saved, deleted, failed}
//   GET    /v1/fetch?since&device&limit -> {records, deletions, next, more, zone_event}

const MAX_LIMIT = 500;

export default {
  async fetch(request, env) {
    try {
      return await route(request, env);
    } catch (error) {
      return json({ error: String(error && error.message ? error.message : error) }, 500);
    }
  },
};

async function route(request, env) {
  const url = new URL(request.url);
  if (url.pathname === "/" || url.pathname === "/health") {
    return json({ ok: true, service: "dejaview-sync" });
  }
  if (!(await authorized(request, env))) {
    return json({ error: "unauthorized" }, 401);
  }
  const route = `${request.method} ${url.pathname}`;
  switch (route) {
    case "GET /v1/account":
      return json({ user_hash: await sha256Hex(`dejaview-account:${env.ACCOUNT || "me"}`) });
    case "POST /v1/zone":
      await env.DB.prepare("UPDATE meta SET value = 1 WHERE key = 'zone_exists'").run();
      return json({});
    case "DELETE /v1/zone":
      await deleteZone(env.DB);
      return json({});
    case "POST /v1/send":
      return json(await send(env.DB, await request.json()));
    case "GET /v1/fetch":
      return json(
        await fetchChanges(
          env.DB,
          Number(url.searchParams.get("since") || 0),
          url.searchParams.get("device") || "",
          Math.min(Number(url.searchParams.get("limit") || 200), MAX_LIMIT),
        ),
      );
    default:
      return json({ error: "not found" }, 404);
  }
}

/// Compares the bearer token with the secret in constant time.
async function authorized(request, env) {
  const header = request.headers.get("authorization") || "";
  const given = header.startsWith("Bearer ") ? header.slice(7) : "";
  if (!env.SYNC_TOKEN || !given) return false;
  const [a, b] = await Promise.all([sha256Hex(given), sha256Hex(env.SYNC_TOKEN)]);
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

/// Every record goes, every change before it is forgotten, and a fetch is told once.
async function deleteZone(db) {
  await db.batch([
    db.prepare("DELETE FROM records"),
    db.prepare("DELETE FROM changes"),
    db.prepare("INSERT INTO changes (kind, name, writer) VALUES ('zone_deleted', NULL, NULL)"),
    db.prepare("UPDATE meta SET value = 0 WHERE key = 'zone_exists'"),
  ]);
}

async function meta(db, key) {
  const row = await db.prepare("SELECT value FROM meta WHERE key = ?").bind(key).first();
  return row ? Number(row.value) : 0;
}

/// Saves and deletes one staged batch. A save must name the tag of the version it was based on:
/// one that does not fails with ServerRecordChanged and the server's version, for the engine to
/// merge; one that names a version of a record that is gone fails with UnknownItem. What passes
/// is written in one D1 batch.
async function send(db, body) {
  const device = String(body.device || "");
  const changes = Array.isArray(body.changes) ? body.changes : [];
  const saved = [];
  const deleted = [];
  const failed = [];
  if (!(await meta(db, "zone_exists"))) {
    for (const change of changes) {
      failed.push({ seq: change.seq, name: change.name, kind: "ZoneNotFound" });
    }
    return { saved, deleted, failed };
  }
  const known = new Map();
  for (const change of changes) {
    if (known.has(change.name)) continue;
    const row = await db.prepare("SELECT * FROM records WHERE name = ?").bind(change.name).first();
    known.set(change.name, row || null);
  }
  let nextTag = await meta(db, "next_tag");
  const writes = [];
  for (const change of changes) {
    const name = String(change.name);
    if (change.op === "delete") {
      writes.push(db.prepare("DELETE FROM records WHERE name = ?").bind(name));
      writes.push(
        db.prepare("INSERT INTO changes (kind, name, writer) VALUES ('deleted', ?, ?)").bind(name, device),
      );
      known.set(name, null);
      deleted.push({ seq: change.seq, name });
      continue;
    }
    const server = known.get(name);
    const held = change.tag === null || change.tag === undefined ? null : Number(change.tag);
    if (server && held !== Number(server.tag)) {
      failed.push({ seq: change.seq, name, kind: "ServerRecordChanged", record: wire(server) });
      continue;
    }
    if (!server && held !== null) {
      failed.push({ seq: change.seq, name, kind: "UnknownItem" });
      continue;
    }
    const record = change.record || {};
    nextTag += 1;
    const tag = nextTag;
    const payload = fromBase64(record.payload || "");
    writes.push(
      db
        .prepare(
          `INSERT INTO records (name, schema_version, revision, origin_device, modified_ms, payload, tag)
           VALUES (?, ?, ?, ?, ?, ?, ?)
           ON CONFLICT(name) DO UPDATE SET schema_version = excluded.schema_version,
             revision = excluded.revision, origin_device = excluded.origin_device,
             modified_ms = excluded.modified_ms, payload = excluded.payload, tag = excluded.tag`,
        )
        .bind(
          name,
          Number(record.schema_version || 0),
          Number(record.revision || 0),
          String(record.origin_device || ""),
          Number(record.modified_ms || 0),
          payload,
          tag,
        ),
    );
    writes.push(
      db.prepare("INSERT INTO changes (kind, name, writer) VALUES ('saved', ?, ?)").bind(name, device),
    );
    known.set(name, { name, tag });
    saved.push({ seq: change.seq, name, tag });
  }
  if (writes.length) {
    writes.push(db.prepare("UPDATE meta SET value = ? WHERE key = 'next_tag'").bind(nextTag));
    await db.batch(writes);
  }
  return { saved, deleted, failed };
}

/// What changed after `since`, a page of `limit` log entries at a time: each changed record as it
/// is now, or its name when it is gone. A device that has fetched before is not told about its own
/// changes; one fetching from the start is told everything. `zone_event` is "deleted" when the zone
/// was deleted after `since` and nothing has been saved since.
async function fetchChanges(db, since, device, limit) {
  const page = await db
    .prepare("SELECT seq, kind, name, writer FROM changes WHERE seq > ? ORDER BY seq LIMIT ?")
    .bind(since, limit + 1)
    .all();
  const rows = page.results || [];
  const more = rows.length > limit;
  const taken = more ? rows.slice(0, limit) : rows;
  const order = [];
  for (const row of taken) {
    if (row.kind !== "saved" && row.kind !== "deleted") continue;
    if (since > 0 && row.writer === device) continue;
    if (!order.includes(row.name)) order.push(row.name);
  }
  const records = [];
  const deletions = [];
  for (const name of order) {
    const row = await db.prepare("SELECT * FROM records WHERE name = ?").bind(name).first();
    if (row) records.push(wire(row));
    else deletions.push(name);
  }
  let zoneEvent = null;
  const lastDelete = await db
    .prepare("SELECT MAX(seq) AS seq FROM changes WHERE seq > ? AND kind = 'zone_deleted'")
    .bind(since)
    .first();
  if (lastDelete && lastDelete.seq !== null) {
    const savedAfter = await db
      .prepare("SELECT 1 AS one FROM changes WHERE seq > ? AND kind = 'saved' LIMIT 1")
      .bind(lastDelete.seq)
      .first();
    if (!savedAfter) zoneEvent = "deleted";
  }
  let next = since;
  if (taken.length) next = taken[taken.length - 1].seq;
  else {
    const last = await db.prepare("SELECT MAX(seq) AS seq FROM changes").first();
    next = Math.max(since, Number((last && last.seq) || 0));
  }
  return { records, deletions, next, more, zone_event: zoneEvent };
}

function wire(row) {
  return {
    name: row.name,
    schema_version: Number(row.schema_version),
    revision: Number(row.revision),
    origin_device: row.origin_device,
    modified_ms: Number(row.modified_ms),
    payload: toBase64(row.payload),
    tag: Number(row.tag),
  };
}

function json(value, status = 200) {
  return new Response(JSON.stringify(value), {
    status,
    headers: { "content-type": "application/json" },
  });
}

async function sha256Hex(text) {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function fromBase64(text) {
  const binary = atob(text);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

function toBase64(value) {
  const bytes = value instanceof Uint8Array ? value : new Uint8Array(value || []);
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}
