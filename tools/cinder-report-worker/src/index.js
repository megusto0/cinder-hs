const ALLOWED_KINDS = new Set([
  "outcome_impossible",
  "lethal_impossible",
  "outcome_and_lethal_impossible",
  "test_ping",
]);

const ALLOWED_OUTCOMES = new Set(["win", "tie", "loss"]);
const TELEGRAM_CAPTION_LIMIT = 1024;
const DEFAULT_MAX_BODY_BYTES = 524_288;
const DEFAULT_RATE_LIMIT_PER_HOUR = 15;
const DEDUPE_TTL_SECONDS = 24 * 60 * 60;

function jsonResponse(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "content-type": "application/json; charset=utf-8",
      "cache-control": "no-store",
    },
  });
}

function constantTimeEqual(a, b) {
  if (typeof a !== "string" || typeof b !== "string") return false;
  const enc = new TextEncoder();
  const ab = enc.encode(a);
  const bb = enc.encode(b);
  if (ab.length !== bb.length) return false;
  let diff = 0;
  for (let i = 0; i < ab.length; i++) {
    diff |= ab[i] ^ bb[i];
  }
  return diff === 0;
}

export function escapeHtml(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

function formatNum(value, digits = 1) {
  const num = Number(value);
  return Number.isFinite(num) ? num.toFixed(digits) : "?";
}

function formatSigned(value) {
  const num = Number(value);
  if (!Number.isFinite(num)) return "?";
  return num > 0 ? `+${num}` : String(num);
}

function formatKindLabel(kind) {
  switch (kind) {
    case "outcome_impossible":
      return "0% Outcome Happened";
    case "lethal_impossible":
      return "0% Lethal Happened";
    case "outcome_and_lethal_impossible":
      return "0% Outcome & Lethal Happened";
    case "test_ping":
      return "Test Ping";
    default:
      return String(kind ?? "Unknown");
  }
}

export function validatePayload(payload) {
  if (!payload || typeof payload !== "object" || Array.isArray(payload)) {
    return { ok: false, error: "Payload must be a JSON object" };
  }
  if (payload.schema_version !== 1) {
    return { ok: false, error: "Unsupported schema_version" };
  }
  if (!ALLOWED_KINDS.has(payload.kind)) {
    return { ok: false, error: "Unsupported report kind" };
  }
  if (typeof payload.app_version !== "string" || payload.app_version.trim() === "") {
    return { ok: false, error: "Missing app_version" };
  }
  if (payload.kind === "test_ping") {
    return { ok: true };
  }
  if (!Number.isInteger(payload.round) || payload.round < 1) {
    return { ok: false, error: "Invalid round" };
  }
  if (!ALLOWED_OUTCOMES.has(payload.actual_outcome)) {
    return { ok: false, error: "Invalid actual_outcome" };
  }
  if (!Number.isInteger(payload.observed_damage)) {
    return { ok: false, error: "Invalid observed_damage" };
  }
  const pred = payload.predicted;
  if (!pred || typeof pred !== "object" || Array.isArray(pred)) {
    return { ok: false, error: "Missing predicted summary" };
  }
  for (const key of ["win_pct", "tie_pct", "loss_pct", "completed"]) {
    if (typeof pred[key] !== "number" || !Number.isFinite(pred[key])) {
      return { ok: false, error: `Invalid predicted.${key}` };
    }
  }
  if (!payload.combat || typeof payload.combat !== "object" || Array.isArray(payload.combat)) {
    return { ok: false, error: "Missing combat snapshot" };
  }
  return { ok: true };
}

function formatBoardLine(label, board) {
  if (!Array.isArray(board) || board.length === 0) {
    return `<b>${label}:</b> (empty)`;
  }
  const items = board.slice(0, 7).map((entry) => escapeHtml(String(entry)));
  return `<b>${label}:</b> ${items.join(", ")}`;
}

export function formatTelegramCaption(payload) {
  const version = escapeHtml(payload.app_version ?? "?");
  const sha = escapeHtml(payload.git_sha ?? "dev");
  const kindLabel = escapeHtml(formatKindLabel(payload.kind));
  const mode = payload.pre_combat ? "PreCombat" : "FirstAttack";
  const heroF = escapeHtml(payload.friendly_hero ?? "Friendly");
  const heroO = escapeHtml(payload.opponent_hero ?? "Opponent");
  const pred = payload.predicted ?? {};
  const rangeMin = pred.min_damage;
  const rangeMax = pred.max_damage;
  const dmgRange =
    Number.isFinite(rangeMin) && Number.isFinite(rangeMax)
      ? ` · Dmg ${formatSigned(rangeMin)}..${formatSigned(rangeMax)}`
      : "";
  const killPct = Number.isFinite(pred.lethal_pct) ? formatNum(pred.lethal_pct) : "?";
  const diePct = Number.isFinite(pred.death_pct) ? formatNum(pred.death_pct) : "?";
  const actualOutcome = escapeHtml(String(payload.actual_outcome ?? "?").toUpperCase());
  const ehpF = payload.friendly_ehp ?? "?";
  const ehpO = payload.opponent_ehp ?? "?";

  const lines = [
    `<b>⚠️ Cinder Unexpected Outcome</b>`,
    `<b>Kind:</b> ${kindLabel} · <code>v${version} (${sha})</code>`,
    `<b>Round ${payload.round}</b> (${mode}) · ${heroF} vs ${heroO}`,
    `<b>Predicted:</b> Win ${formatNum(pred.win_pct)}% / Tie ${formatNum(pred.tie_pct)}% / Loss ${formatNum(pred.loss_pct)}%`,
    `<b>Lethal:</b> Kill ${killPct}% / Die ${diePct}% · ${pred.completed} trials${dmgRange}`,
    `<b>Actual:</b> ${actualOutcome} (${formatSigned(payload.observed_damage)}) · EHP ${escapeHtml(ehpF)} vs ${escapeHtml(ehpO)}`,
  ];

  const fBoard = formatBoardLine("F", payload.friendly_board);
  const oBoard = formatBoardLine("O", payload.opponent_board);

  for (const extra of [fBoard, oBoard]) {
    const candidate = `${lines.join("\n")}\n${extra}`;
    if (candidate.length <= TELEGRAM_CAPTION_LIMIT) {
      lines.push(extra);
    } else {
      const remaining = TELEGRAM_CAPTION_LIMIT - lines.join("\n").length - 4;
      if (remaining > 20) {
        lines.push(`${extra.slice(0, remaining)}...`);
      }
      break;
    }
  }

  const out = lines.join("\n");
  if (out.length <= TELEGRAM_CAPTION_LIMIT) {
    return out;
  }
  return `${out.slice(0, TELEGRAM_CAPTION_LIMIT - 3)}...`;
}

export function buildReportFilename(payload) {
  const round = Number.isInteger(payload?.round) ? payload.round : 0;
  const ts =
    typeof payload?.ts_unix_ms === "number" && Number.isFinite(payload.ts_unix_ms)
      ? Math.trunc(payload.ts_unix_ms)
      : Date.now();
  return `cinder_unexpected_r${round}_${ts}.json`;
}

export async function computeFingerprint(payload) {
  const canonical = JSON.stringify({
    kind: payload.kind,
    round: payload.round,
    actual_outcome: payload.actual_outcome,
    observed_damage: payload.observed_damage,
    combat: payload.combat,
  });
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(canonical));
  const bytes = new Uint8Array(digest);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

function getDefaultCache() {
  try {
    return typeof caches !== "undefined" && caches?.default ? caches.default : null;
  } catch {
    return null;
  }
}

async function checkAndIncrementRateLimit(request, env) {
  const cache = getDefaultCache();
  if (!cache) return true;
  const rawLimit = Number.parseInt(env?.RATE_LIMIT_PER_HOUR ?? "", 10);
  const limit =
    Number.isFinite(rawLimit) && rawLimit > 0 ? rawLimit : DEFAULT_RATE_LIMIT_PER_HOUR;
  const ip = request.headers.get("cf-connecting-ip") || "unknown";
  const hourBucket = Math.floor(Date.now() / 3_600_000);
  const keyUrl = `https://cinder-rate-limit.internal/${encodeURIComponent(ip)}/${hourBucket}`;
  const req = new Request(keyUrl, { method: "GET" });
  const existing = await cache.match(req);
  let count = 0;
  if (existing) {
    const parsed = Number.parseInt(await existing.text(), 10);
    if (Number.isFinite(parsed)) count = parsed;
  }
  if (count >= limit) {
    return false;
  }
  await cache.put(
    req,
    new Response(String(count + 1), {
      headers: { "cache-control": "max-age=3600" },
    })
  );
  return true;
}

async function isDuplicateAndMark(fingerprint) {
  const cache = getDefaultCache();
  if (!cache) return false;
  const req = new Request(`https://cinder-dedupe.internal/${fingerprint}`, { method: "GET" });
  const existing = await cache.match(req);
  if (existing) {
    return true;
  }
  await cache.put(
    req,
    new Response("1", {
      headers: { "cache-control": `max-age=${DEDUPE_TTL_SECONDS}` },
    })
  );
  return false;
}

async function readBodyWithinLimit(request, maxBytes) {
  const contentLength = request.headers.get("content-length");
  if (contentLength) {
    const len = Number.parseInt(contentLength, 10);
    if (Number.isFinite(len) && len > maxBytes) {
      return { tooLarge: true };
    }
  }
  if (!request.body) {
    const text = await request.text();
    const size = new TextEncoder().encode(text).byteLength;
    if (size > maxBytes) return { tooLarge: true };
    return { tooLarge: false, text };
  }
  const reader = request.body.getReader();
  const chunks = [];
  let total = 0;
  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    total += value.byteLength;
    if (total > maxBytes) {
      await reader.cancel();
      return { tooLarge: true };
    }
    chunks.push(value);
  }
  const merged = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    merged.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return { tooLarge: false, text: new TextDecoder().decode(merged) };
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const path = url.pathname;

    if (request.method === "GET" && path === "/health") {
      return jsonResponse({ ok: true, service: "cinder-report-worker" }, 200);
    }

    if (path !== "/" && path !== "/report") {
      return jsonResponse({ ok: false, error: "Not found" }, 404);
    }

    if (request.method !== "POST") {
      return jsonResponse({ ok: false, error: "Method not allowed" }, 405);
    }

    if (typeof env?.REPORT_TOKEN === "string" && env.REPORT_TOKEN.length > 0) {
      const provided = request.headers.get("x-cinder-token") ?? "";
      if (!constantTimeEqual(provided, env.REPORT_TOKEN)) {
        return jsonResponse({ ok: false, error: "Unauthorized" }, 401);
      }
    }

    const rawMaxBytes = Number.parseInt(env?.MAX_BODY_BYTES ?? "", 10);
    const maxBytes =
      Number.isFinite(rawMaxBytes) && rawMaxBytes > 0 ? rawMaxBytes : DEFAULT_MAX_BODY_BYTES;

    const bodyResult = await readBodyWithinLimit(request, maxBytes);
    if (bodyResult.tooLarge) {
      return jsonResponse({ ok: false, error: "Payload too large" }, 413);
    }

    let payload;
    try {
      payload = JSON.parse(bodyResult.text);
    } catch {
      return jsonResponse({ ok: false, error: "Malformed JSON" }, 400);
    }

    const validation = validatePayload(payload);
    if (!validation.ok) {
      return jsonResponse({ ok: false, error: validation.error }, 400);
    }

    const allowed = await checkAndIncrementRateLimit(request, env);
    if (!allowed) {
      return jsonResponse({ ok: false, error: "Rate limit exceeded" }, 429);
    }

    const botToken = env?.TELEGRAM_BOT_TOKEN;
    const chatId = env?.TELEGRAM_CHAT_ID;
    if (!botToken || !chatId) {
      return jsonResponse({ ok: false, error: "Worker secrets not configured" }, 500);
    }

    if (payload.kind === "test_ping") {
      const text = `✅ Cinder report relay test OK (<code>v${escapeHtml(payload.app_version)}</code>)`;
      const tgResp = await fetch(`https://api.telegram.org/bot${botToken}/sendMessage`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          chat_id: chatId,
          text,
          parse_mode: "HTML",
        }),
      });
      if (!tgResp.ok) {
        return jsonResponse({ ok: false, error: "Telegram delivery failed" }, 502);
      }
      const tgJson = await tgResp.json().catch(() => null);
      if (!tgJson?.ok) {
        return jsonResponse({ ok: false, error: "Telegram delivery failed" }, 502);
      }
      return jsonResponse({ ok: true, delivered: true }, 200);
    }

    const fingerprint = await computeFingerprint(payload);
    if (await isDuplicateAndMark(fingerprint)) {
      return jsonResponse({ ok: true, deduped: true }, 200);
    }

    const caption = formatTelegramCaption(payload);
    const filename = buildReportFilename(payload);
    const form = new FormData();
    form.append("chat_id", String(chatId));
    form.append("parse_mode", "HTML");
    form.append("caption", caption);
    form.append(
      "document",
      new Blob([JSON.stringify(payload, null, 2)], { type: "application/json" }),
      filename
    );

    const tgResp = await fetch(`https://api.telegram.org/bot${botToken}/sendDocument`, {
      method: "POST",
      body: form,
    });
    if (!tgResp.ok) {
      return jsonResponse({ ok: false, error: "Telegram delivery failed" }, 502);
    }
    const tgJson = await tgResp.json().catch(() => null);
    if (!tgJson?.ok) {
      return jsonResponse({ ok: false, error: "Telegram delivery failed" }, 502);
    }

    return jsonResponse({ ok: true, delivered: true }, 200);
  },
};
