import assert from "node:assert/strict";
import test from "node:test";
import worker, {
  buildReportFilename,
  formatTelegramCaption,
  validatePayload,
} from "../src/index.js";

function installMockCaches() {
  const store = new Map();
  globalThis.caches = {
    default: {
      async match(req) {
        const val = store.get(req.url);
        return val ? new Response(val.body, { headers: val.headers }) : undefined;
      },
      async put(req, res) {
        const body = await res.text();
        store.set(req.url, { body, headers: res.headers });
      },
    },
  };
  return store;
}

function sampleReportPayload(overrides = {}) {
  return {
    schema_version: 1,
    ts_unix_ms: 1_796_130_000_000,
    app_version: "0.1.0-beta.3",
    git_sha: "abc1234",
    kind: "outcome_impossible",
    summary: "Expected 100.0% win, observed loss (-9)",
    round: 8,
    pre_combat: true,
    observed_damage: -9,
    actual_outcome: "loss",
    friendly_ehp: 32,
    opponent_ehp: 28,
    friendly_hero: "Patches <Test>",
    opponent_hero: "Onyxia",
    friendly_board: ["Annihilan Battlemaster (10/20)", "Brann <3/4>"],
    opponent_board: ["Goldrinn (6/6)"],
    predicted: {
      win_pct: 100.0,
      tie_pct: 0.0,
      loss_pct: 0.0,
      lethal_pct: 0.0,
      death_pct: 0.0,
      completed: 10000,
      min_damage: 4,
      max_damage: 14,
    },
    combat: {
      round: 8,
      observed_damage: -9,
      friendly: [],
      opposing: [],
    },
    ...overrides,
  };
}

function baseEnv(overrides = {}) {
  return {
    TELEGRAM_BOT_TOKEN: "123456:TEST_TOKEN",
    TELEGRAM_CHAT_ID: "-100999888",
    MAX_BODY_BYTES: "524288",
    RATE_LIMIT_PER_HOUR: "15",
    ...overrides,
  };
}

test("GET /health returns 200 ok", async () => {
  const res = await worker.fetch(new Request("https://worker.example/health"), baseEnv());
  assert.equal(res.status, 200);
  assert.deepEqual(await res.json(), { ok: true, service: "cinder-report-worker" });
});

test("rejects wrong method, malformed JSON, invalid schema, and oversized bodies", async () => {
  installMockCaches();

  const methodRes = await worker.fetch(
    new Request("https://worker.example/report", { method: "GET" }),
    baseEnv()
  );
  assert.equal(methodRes.status, 405);

  const badJsonRes = await worker.fetch(
    new Request("https://worker.example/report", {
      method: "POST",
      body: "{bad",
    }),
    baseEnv()
  );
  assert.equal(badJsonRes.status, 400);

  const missingCombat = sampleReportPayload();
  delete missingCombat.combat;
  assert.equal(validatePayload(missingCombat).ok, false);

  const invalidRes = await worker.fetch(
    new Request("https://worker.example/report", {
      method: "POST",
      body: JSON.stringify(missingCombat),
    }),
    baseEnv()
  );
  assert.equal(invalidRes.status, 400);

  const bigRes = await worker.fetch(
    new Request("https://worker.example/report", {
      method: "POST",
      body: "x".repeat(2048),
    }),
    baseEnv({ MAX_BODY_BYTES: "1024" })
  );
  assert.equal(bigRes.status, 413);
});

test("enforces optional REPORT_TOKEN header when configured", async () => {
  installMockCaches();
  const res = await worker.fetch(
    new Request("https://worker.example/report", {
      method: "POST",
      headers: { "x-cinder-token": "wrong" },
      body: JSON.stringify(sampleReportPayload()),
    }),
    baseEnv({ REPORT_TOKEN: "expected-secret" })
  );
  assert.equal(res.status, 401);
});

test("test_ping sends Telegram message without attachment", async () => {
  installMockCaches();
  const calls = [];
  const prevFetch = globalThis.fetch;
  globalThis.fetch = async (url, init) => {
    calls.push({ url, init });
    return new Response(JSON.stringify({ ok: true, result: { message_id: 1 } }), { status: 200 });
  };
  try {
    const res = await worker.fetch(
      new Request("https://worker.example/report", {
        method: "POST",
        headers: { "cf-connecting-ip": "1.2.3.4", "x-cinder-token": "ok-secret" },
        body: JSON.stringify({
          schema_version: 1,
          kind: "test_ping",
          app_version: "0.1.0-beta.3",
        }),
      }),
      baseEnv({ REPORT_TOKEN: "ok-secret" })
    );
    assert.equal(res.status, 200);
    assert.deepEqual(await res.json(), { ok: true, delivered: true });
    assert.equal(calls.length, 1);
    assert.match(calls[0].url, /\/sendMessage$/);
  } finally {
    globalThis.fetch = prevFetch;
  }
});

test("valid unexpected-outcome report posts escaped HTML caption + JSON document and deduplicates repeats", async () => {
  installMockCaches();
  const calls = [];
  const prevFetch = globalThis.fetch;
  globalThis.fetch = async (url, init) => {
    calls.push({ url, init });
    return new Response(JSON.stringify({ ok: true, result: { message_id: 42 } }), { status: 200 });
  };

  try {
    const payload = sampleReportPayload();
    const caption = formatTelegramCaption(payload);
    assert.ok(caption.length <= 1024);
    assert.ok(caption.includes("Patches &lt;Test&gt;"));
    assert.equal(buildReportFilename(payload), "cinder_unexpected_r8_1796130000000.json");

    const req1 = new Request("https://worker.example/report", {
      method: "POST",
      headers: { "cf-connecting-ip": "5.6.7.8" },
      body: JSON.stringify(payload),
    });
    const res1 = await worker.fetch(req1, baseEnv());
    assert.equal(res1.status, 200);
    assert.deepEqual(await res1.json(), { ok: true, delivered: true });
    assert.equal(calls.length, 1);
    assert.match(calls[0].url, /\/sendDocument$/);
    const form = calls[0].init.body;
    assert.ok(form instanceof FormData);
    assert.equal(form.get("chat_id"), "-100999888");
    const doc = form.get("document");
    assert.equal(doc.name, "cinder_unexpected_r8_1796130000000.json");
    const parsedDoc = JSON.parse(await doc.text());
    assert.equal(parsedDoc.round, 8);

    const req2 = new Request("https://worker.example/report", {
      method: "POST",
      headers: { "cf-connecting-ip": "5.6.7.8" },
      body: JSON.stringify(payload),
    });
    const res2 = await worker.fetch(req2, baseEnv());
    assert.equal(res2.status, 200);
    assert.deepEqual(await res2.json(), { ok: true, deduped: true });
    assert.equal(calls.length, 1);
  } finally {
    globalThis.fetch = prevFetch;
  }
});

test("rate limit returns 429 once RATE_LIMIT_PER_HOUR is exceeded", async () => {
  installMockCaches();
  const prevFetch = globalThis.fetch;
  globalThis.fetch = async () =>
    new Response(JSON.stringify({ ok: true, result: { message_id: 1 } }), { status: 200 });

  try {
    const env = baseEnv({ RATE_LIMIT_PER_HOUR: "2" });
    for (let i = 0; i < 2; i++) {
      const res = await worker.fetch(
        new Request("https://worker.example/report", {
          method: "POST",
          headers: { "cf-connecting-ip": "9.9.9.9" },
          body: JSON.stringify({
            schema_version: 1,
            kind: "test_ping",
            app_version: `0.1.0-${i}`,
          }),
        }),
        env
      );
      assert.equal(res.status, 200);
    }

    const limited = await worker.fetch(
      new Request("https://worker.example/report", {
        method: "POST",
        headers: { "cf-connecting-ip": "9.9.9.9" },
        body: JSON.stringify({
          schema_version: 1,
          kind: "test_ping",
          app_version: "0.1.0-over",
        }),
      }),
      env
    );
    assert.equal(limited.status, 429);
  } finally {
    globalThis.fetch = prevFetch;
  }
});
