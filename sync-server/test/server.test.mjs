// The server against an in-memory SQLite standing in for D1: `node --test sync-server/test`.
// Each case is one of the behaviours MockCloud (src/sync/transport/mock.rs) gives the engine.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import worker from "../src/index.js";

const schema = readFileSync(new URL("../schema.sql", import.meta.url), "utf8");

/// The part of D1's API the server uses, over node:sqlite.
function d1() {
  const sqlite = new DatabaseSync(":memory:");
  sqlite.exec(schema);
  const statement = (sql, params = []) => ({
    bind: (...values) => statement(sql, values),
    run: async () => {
      sqlite.prepare(sql).run(...params);
      return {};
    },
    first: async () => sqlite.prepare(sql).get(...params) ?? null,
    all: async () => ({ results: sqlite.prepare(sql).all(...params) }),
    exec: () => sqlite.prepare(sql).run(...params),
  });
  return {
    prepare: (sql) => statement(sql),
    batch: async (statements) => {
      sqlite.exec("BEGIN");
      try {
        for (const s of statements) s.exec();
        sqlite.exec("COMMIT");
      } catch (error) {
        sqlite.exec("ROLLBACK");
        throw error;
      }
      return [];
    },
  };
}

function server() {
  const env = { DB: d1(), SYNC_TOKEN: "secret", ACCOUNT: "me" };
  const call = async (method, path, body, token = "secret") => {
    const response = await worker.fetch(
      new Request(`https://sync.example${path}`, {
        method,
        headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
        body: body === undefined ? undefined : JSON.stringify(body),
      }),
      env,
    );
    return { status: response.status, body: await response.json() };
  };
  return call;
}

const record = (text) => ({
  schema_version: 1,
  revision: 1,
  origin_device: "pc",
  modified_ms: 1,
  payload: Buffer.from(text).toString("base64"),
});

const save = (seq, name, text, tag = null) => ({ seq, name, op: "save", tag, record: record(text) });

test("a request without the token is refused", async () => {
  const call = server();
  assert.equal((await call("GET", "/v1/account", undefined, "wrong")).status, 401);
  assert.equal((await call("GET", "/v1/account")).status, 200);
});

test("the account is the same for every device", async () => {
  const call = server();
  const a = await call("GET", "/v1/account");
  const b = await call("GET", "/v1/account");
  assert.match(a.body.user_hash, /^[0-9a-f]{64}$/);
  assert.equal(a.body.user_hash, b.body.user_hash);
});

test("a save made from nothing is saved, and a save over it must name its tag", async () => {
  const call = server();
  const first = await call("POST", "/v1/send", { device: "pc", changes: [save(1, "watchlist.1", "a")] });
  assert.equal(first.body.saved.length, 1);
  const tag = first.body.saved[0].tag;
  // The phone, not having seen it, saves over it from nothing: conflict, with the server's copy.
  const stale = await call("POST", "/v1/send", { device: "phone", changes: [save(7, "watchlist.1", "b")] });
  assert.equal(stale.body.failed[0].kind, "ServerRecordChanged");
  assert.equal(Buffer.from(stale.body.failed[0].record.payload, "base64").toString(), "a");
  assert.equal(stale.body.failed[0].seq, 7);
  const current = await call("POST", "/v1/send", { device: "phone", changes: [save(8, "watchlist.1", "b", tag)] });
  assert.equal(current.body.saved.length, 1);
  assert.ok(current.body.saved[0].tag > tag);
});

test("a save naming a version of a record that is gone fails as unknown", async () => {
  const call = server();
  const result = await call("POST", "/v1/send", { device: "pc", changes: [save(1, "watchlist.9", "a", 3)] });
  assert.equal(result.body.failed[0].kind, "UnknownItem");
});

test("a fetch brings what others changed, not the device's own, after its first", async () => {
  const call = server();
  await call("POST", "/v1/send", { device: "pc", changes: [save(1, "watchlist.1", "a")] });
  // From the start, everything, the device's own included.
  const full = await call("GET", "/v1/fetch?since=0&device=pc");
  assert.deepEqual(full.body.records.map((r) => r.name), ["watchlist.1"]);
  const since = full.body.next;
  await call("POST", "/v1/send", { device: "pc", changes: [save(2, "watchlist.2", "b")] });
  await call("POST", "/v1/send", { device: "phone", changes: [save(3, "watchlist.3", "c")] });
  const later = await call("GET", `/v1/fetch?since=${since}&device=pc`);
  assert.deepEqual(later.body.records.map((r) => r.name), ["watchlist.3"]);
  assert.equal(later.body.more, false);
});

test("a deleted record is fetched as a deletion", async () => {
  const call = server();
  const saved = await call("POST", "/v1/send", { device: "pc", changes: [save(1, "watchlist.1", "a")] });
  const since = (await call("GET", "/v1/fetch?since=0&device=phone")).body.next;
  await call("POST", "/v1/send", { device: "pc", changes: [{ seq: 2, name: "watchlist.1", op: "delete" }] });
  const after = await call("GET", `/v1/fetch?since=${since}&device=phone`);
  assert.deepEqual(after.body.deletions, ["watchlist.1"]);
  assert.equal(after.body.records.length, 0);
  assert.ok(saved.body.saved.length);
});

test("a long log is fetched a page at a time", async () => {
  const call = server();
  for (let i = 0; i < 5; i++) {
    await call("POST", "/v1/send", { device: "pc", changes: [save(i, `watchlist.${i}`, "x")] });
  }
  const first = await call("GET", "/v1/fetch?since=0&device=phone&limit=2");
  assert.equal(first.body.records.length, 2);
  assert.equal(first.body.more, true);
  const second = await call("GET", `/v1/fetch?since=${first.body.next}&device=phone&limit=2`);
  const third = await call("GET", `/v1/fetch?since=${second.body.next}&device=phone&limit=2`);
  assert.equal(third.body.more, false);
  assert.equal(first.body.records.length + second.body.records.length + third.body.records.length, 5);
});

test("a deleted zone is reported once, refuses saves until made again, and forgets what was", async () => {
  const call = server();
  await call("POST", "/v1/send", { device: "pc", changes: [save(1, "watchlist.1", "a")] });
  const since = (await call("GET", "/v1/fetch?since=0&device=phone")).body.next;
  await call("DELETE", "/v1/zone");
  const told = await call("GET", `/v1/fetch?since=${since}&device=phone`);
  assert.equal(told.body.zone_event, "deleted");
  assert.equal(told.body.records.length, 0);
  const refused = await call("POST", "/v1/send", { device: "pc", changes: [save(2, "watchlist.2", "b")] });
  assert.equal(refused.body.failed[0].kind, "ZoneNotFound");
  await call("POST", "/v1/zone");
  await call("POST", "/v1/send", { device: "pc", changes: [save(3, "watchlist.2", "b")] });
  const fresh = await call("GET", "/v1/fetch?since=0&device=phone");
  assert.equal(fresh.body.zone_event, null);
  assert.deepEqual(fresh.body.records.map((r) => r.name), ["watchlist.2"]);
});
