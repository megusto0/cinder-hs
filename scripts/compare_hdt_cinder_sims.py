#!/usr/bin/env python3
"""Compare HDT Bob's Buddy combat simulations against Cinder's simulations side-by-side.

Parses HDT's `hdt_log*.txt` files (including exact Duration=ms, iterations,
win/tie/loss/lethal rates, simulation input boards, and actual combat results)
and joins them against Cinder's `live_sim_bench.jsonl` (exact runtime/ms) and
`cinder_matches.sqlite3` (historical DB fallback).
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import re
import sqlite3
import statistics
import sys
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any


TIME_PREFIX_RE = re.compile(r"^(\d{1,2}:\d{2}:\d{2}(?:\s*[AP]M)?)\|([^|]+)\|(.+)$")
KEY_TURN_RE = re.compile(r"^([0-9a-fA-F-]{8,})_(\d+)(?:\s|$)")
ITER_CFG_RE = re.compile(r"MaxIterations=(\d+).*ThreadCount=(\d+)")
OUTPUT_RE = re.compile(
    r"Duration=([\d.]+)ms,\s*ExitCondition=([^,]+),\s*Iterations=(\d+)"
)
RATES_RE = re.compile(
    r"WinRate=([\d.]+)%\s*\(Lethal=([\d.]+)%\),\s*"
    r"TieRate=([\d.]+)%,\s*"
    r"LossRate=([\d.]+)%\s*\(Lethal=([\d.]+)%\)"
)
VALIDATE_RE = re.compile(r"result=([^,\s]+),\s*lethalResult=(\S+)")


@dataclass
class HdtSim:
    log_file: str
    ts: dt.datetime | None
    time_str: str
    match_guid: str | None
    turn: int | None
    duration_ms: float
    iterations: int
    exit_condition: str
    max_iterations: int | None
    thread_count: int | None
    win_pct: float
    lethal_pct: float
    tie_pct: float
    loss_pct: float
    death_pct: float
    actual_result: str | None = None
    actual_lethal: str | None = None
    player_hp: str | None = None
    opponent_hp: str | None = None
    input_lines: list[str] = field(default_factory=list)


def _parse_tod(time_str: str) -> dt.time | None:
    s = " ".join(time_str.strip().split())
    for fmt in ("%I:%M:%S %p", "%H:%M:%S"):
        try:
            return dt.datetime.strptime(s, fmt).time()
        except ValueError:
            continue
    return None


def parse_hdt_log_file(path: Path) -> list[HdtSim]:
    """Parse all BobsBuddyInvoker.RunSimulation blocks in one HDT log file."""
    try:
        raw_lines = path.read_text(encoding="utf-8-sig", errors="replace").splitlines()
    except OSError:
        return []

    # First pass: collect raw time-of-day on each line so we can resolve midnight rollover.
    parsed_lines: list[tuple[dt.time | None, str, str, str]] = []
    rollover_offsets: list[int] = []
    day_offset = 0
    prev_sec: int | None = None

    for line in raw_lines:
        m = TIME_PREFIX_RE.match(line)
        if m:
            t_str, _lvl, msg = m.group(1).strip(), m.group(2).strip(), m.group(3)
            tod = _parse_tod(t_str)
            if tod is not None:
                cur_sec = tod.hour * 3600 + tod.minute * 60 + tod.second
                if prev_sec is not None and cur_sec + 6 * 3600 < prev_sec:
                    day_offset += 1
                prev_sec = cur_sec
            parsed_lines.append((tod, t_str, msg, line))
            rollover_offsets.append(day_offset)
        else:
            parsed_lines.append((None, "", line, line))
            rollover_offsets.append(day_offset)

    # Anchor the last timestamp's day so it matches the file's local mtime date.
    mtime_local = dt.datetime.fromtimestamp(path.stat().st_mtime)
    last_tod = next((t for (t, _, _, _) in reversed(parsed_lines) if t is not None), None)
    max_offset = rollover_offsets[-1] if rollover_offsets else 0
    end_date = mtime_local.date()
    if last_tod is not None:
        candidate_end = dt.datetime.combine(end_date, last_tod)
        if candidate_end - mtime_local > dt.timedelta(hours=12):
            end_date -= dt.timedelta(days=1)

    def resolve_ts(idx: int) -> dt.datetime | None:
        tod = parsed_lines[idx][0]
        if tod is None:
            return None
        days_back = max_offset - rollover_offsets[idx]
        return dt.datetime.combine(end_date - dt.timedelta(days=days_back), tod)

    sims: list[HdtSim] = []
    cur_guid: str | None = None
    cur_turn: int | None = None
    collecting_input = False
    cur_input: list[str] = []
    max_iters: int | None = None
    threads: int | None = None
    pending_out: dict[str, Any] | None = None
    last_sim: HdtSim | None = None

    for idx, (_tod, t_str, msg, _orig) in enumerate(parsed_lines):
        if "BobsBuddyInvoker.StartCombat >> " in msg:
            tail = msg.split("BobsBuddyInvoker.StartCombat >> ", 1)[1].strip()
            km = KEY_TURN_RE.match(tail)
            if km:
                cur_guid = km.group(1)
                cur_turn = int(km.group(2))
            continue

        if "BobsBuddyInvoker.StartShoppingAsync >> " in msg:
            tail = msg.split("BobsBuddyInvoker.StartShoppingAsync >> ", 1)[1].strip()
            km = KEY_TURN_RE.match(tail)
            if km:
                g, t = km.group(1), int(km.group(2))
                if last_sim is not None and last_sim.turn is None:
                    last_sim.match_guid = g
                    last_sim.turn = t
                cur_guid, cur_turn = g, t
            continue

        if "BobsBuddyInvoker.ValidateSimulationResultAsync >> " in msg:
            vm = VALIDATE_RE.search(msg)
            if vm and last_sim is not None and last_sim.actual_result is None:
                last_sim.actual_result = vm.group(1)
                last_sim.actual_lethal = vm.group(2)
            continue

        marker = "BobsBuddyInvoker.RunSimulation >> "
        if marker not in msg:
            if collecting_input:
                # Multi-line input continuation if any
                if "----- End of Input -----" in msg:
                    collecting_input = False
                else:
                    cur_input.append(msg.strip())
            continue

        body = msg.split(marker, 1)[1].rstrip()
        if body == "----- Simulation Input -----":
            collecting_input = True
            cur_input = []
            continue
        if body == "----- End of Input -----":
            collecting_input = False
            continue
        if collecting_input:
            cur_input.append(body)
            continue

        if body.startswith("Running simulations"):
            im = ITER_CFG_RE.search(body)
            if im:
                max_iters = int(im.group(1))
                threads = int(im.group(2))
            else:
                max_iters = None
                threads = None
            continue

        if body == "----- Simulation Output -----":
            pending_out = {}
            continue

        if pending_out is not None:
            om = OUTPUT_RE.search(body)
            if om:
                pending_out["duration_ms"] = float(om.group(1))
                pending_out["exit_condition"] = om.group(2).strip()
                pending_out["iterations"] = int(om.group(3))
                continue
            rm = RATES_RE.search(body)
            if rm:
                pending_out["win_pct"] = float(rm.group(1))
                pending_out["lethal_pct"] = float(rm.group(2))
                pending_out["tie_pct"] = float(rm.group(3))
                pending_out["loss_pct"] = float(rm.group(4))
                pending_out["death_pct"] = float(rm.group(5))
                continue
            if body == "----- End of Output -----":
                if "duration_ms" in pending_out and "win_pct" in pending_out:
                    p_hp = None
                    o_hp = None
                    for il in cur_input:
                        if il.startswith("Player: heroPower="):
                            p_hp = il.split("Player: heroPower=", 1)[1].split(",", 1)[0].strip()
                        elif il.startswith("Opponent: heroPower="):
                            o_hp = il.split("Opponent: heroPower=", 1)[1].split(",", 1)[0].strip()
                    sim = HdtSim(
                        log_file=path.name,
                        ts=resolve_ts(idx),
                        time_str=t_str,
                        match_guid=cur_guid,
                        turn=cur_turn,
                        duration_ms=pending_out["duration_ms"],
                        iterations=pending_out["iterations"],
                        exit_condition=pending_out["exit_condition"],
                        max_iterations=max_iters,
                        thread_count=threads,
                        win_pct=pending_out["win_pct"],
                        lethal_pct=pending_out["lethal_pct"],
                        tie_pct=pending_out["tie_pct"],
                        loss_pct=pending_out["loss_pct"],
                        death_pct=pending_out["death_pct"],
                        player_hp=p_hp,
                        opponent_hp=o_hp,
                        input_lines=list(cur_input),
                    )
                    sims.append(sim)
                    last_sim = sim
                pending_out = None

    return sims


def load_all_hdt_sims(paths: list[Path]) -> list[HdtSim]:
    all_sims: list[HdtSim] = []
    seen: set[tuple[Any, ...]] = set()
    # Process chronologically by mtime so duplicate entries across rotated logs keep stable order
    for p in sorted(paths, key=lambda x: x.stat().st_mtime):
        for sim in parse_hdt_log_file(p):
            key = (
                sim.ts.isoformat() if sim.ts else sim.time_str,
                sim.match_guid,
                sim.turn,
                round(sim.duration_ms, 4),
                sim.iterations,
            )
            if key in seen:
                continue
            seen.add(key)
            all_sims.append(sim)
    all_sims.sort(key=lambda s: s.ts or dt.datetime.min)
    return all_sims


def load_cinder_bench(path: Path) -> list[dict[str, Any]]:
    if not path.is_file():
        return []
    rows: list[dict[str, Any]] = []
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            obj = json.loads(line)
            ts_ms = obj.get("ts_unix_ms")
            if ts_ms is not None:
                obj["_ts"] = dt.datetime.fromtimestamp(ts_ms / 1000.0)
            rows.append(obj)
        except json.JSONDecodeError:
            continue
    return rows


def load_cinder_db(path: Path) -> list[dict[str, Any]]:
    if not path.is_file():
        return []
    uri = f"file:{path.resolve().as_posix()}?mode=ro"
    con = sqlite3.connect(uri, uri=True, timeout=2.0)
    con.row_factory = sqlite3.Row
    try:
        matches = {
            r["id"]: dict(r)
            for r in con.execute(
                "SELECT id, session, match_number, imported_at, rounds, duration_secs, hero_card "
                "FROM matches ORDER BY imported_at ASC"
            )
        }
        round_rows: dict[tuple[int, int], dict[str, Any]] = {
            (r["match_id"], r["round"]): dict(r)
            for r in con.execute(
                "SELECT match_id, round, opponent_hero, friendly_hero_power, opponent_hero_power, "
                "friendly_tier, opponent_tier, actual_damage "
                "FROM match_rounds"
            )
        }
        odds_rows: list[dict[str, Any]] = []
        for r in con.execute(
            "SELECT match_id, round, win_pct, tie_pct, loss_pct, lethal_pct, death_pct, "
            "avg_dmg_dealt, avg_dmg_taken, pre_combat, partial_effects, omitted_summary "
            "FROM match_round_odds ORDER BY match_id ASC, round ASC"
        ):
            d = dict(r)
            m = matches.get(d["match_id"], {})
            mr = round_rows.get((d["match_id"], d["round"]), {})
            imp = m.get("imported_at") or 0
            dur = m.get("duration_secs") or 1800
            d["_match_start"] = dt.datetime.fromtimestamp(imp - dur)
            d["_match_end"] = dt.datetime.fromtimestamp(imp)
            d["_total_rounds"] = m.get("rounds") or d["round"]
            d["opponent_hero"] = mr.get("opponent_hero")
            d["friendly_hero_power"] = mr.get("friendly_hero_power")
            d["opponent_hero_power"] = mr.get("opponent_hero_power")
            d["actual_damage"] = mr.get("actual_damage")
            odds_rows.append(d)
        return odds_rows
    finally:
        con.close()


def match_cinder_entry(
    hdt: HdtSim,
    bench_rows: list[dict[str, Any]],
    db_rows: list[dict[str, Any]],
) -> tuple[str, dict[str, Any]] | None:
    if hdt.turn is None or hdt.ts is None:
        return None

    # 1. Prefer exact runtime match in live_sim_bench.jsonl within +/-120s
    bench_candidates = [
        b
        for b in bench_rows
        if b.get("round") == hdt.turn
        and b.get("_ts") is not None
        and abs((b["_ts"] - hdt.ts).total_seconds()) <= 120.0
    ]
    if bench_candidates:
        best = min(
            bench_candidates,
            key=lambda b: (
                0 if b.get("is_current", True) else 1,
                abs((b["_ts"] - hdt.ts).total_seconds()),
            ),
        )
        return ("jsonl", best)

    # 2. Fallback to cinder_matches.sqlite3 (hero power + round + proximity window)
    db_candidates = []
    for row in db_rows:
        if row["round"] != hdt.turn:
            continue
        tot = max(row["_total_rounds"], 1)
        frac = min(max(hdt.turn / tot, 0.0), 1.0)
        est_ts = row["_match_start"] + (row["_match_end"] - row["_match_start"]) * frac
        time_diff = abs((est_ts - hdt.ts).total_seconds())
        hp_mismatch = 0
        if hdt.player_hp and row.get("friendly_hero_power"):
            if hdt.player_hp != row["friendly_hero_power"]:
                hp_mismatch += 2
        if hdt.opponent_hp and row.get("opponent_hero_power"):
            if hdt.opponent_hp != row["opponent_hero_power"]:
                hp_mismatch += 2
        if hp_mismatch == 0 and time_diff <= 3 * 3600:
            db_candidates.append((0, time_diff, row))
        else:
            start = row["_match_start"] - dt.timedelta(minutes=5)
            end = row["_match_end"] + dt.timedelta(minutes=3)
            if start <= hdt.ts <= end and hp_mismatch == 0:
                db_candidates.append((1, time_diff, row))
    if db_candidates:
        db_candidates.sort(key=lambda x: (x[0], x[1]))
        return ("sqlite", db_candidates[0][2])

    return None


def fmt_wtl(w: float, t: float, l: float, lth: float) -> str:
    lth_str = f" ({lth:4.1f})" if lth >= 0.05 else "       "
    return f"{w:5.1f}/{t:5.1f}/{l:5.1f}{lth_str}"


def main() -> int:
    ap = argparse.ArgumentParser(description="Compare HDT Bob's Buddy vs Cinder simulations.")
    ap.add_argument(
        "--hdt-logs-dir",
        type=Path,
        default=Path(os.path.expandvars(r"%APPDATA%\HearthstoneDeckTracker\Logs")),
        help="Directory containing hdt_log*.txt files",
    )
    ap.add_argument("--hdt-log", type=Path, help="Optional single HDT log file instead of directory")
    ap.add_argument(
        "--cinder-bench",
        type=Path,
        default=Path(os.path.expandvars(r"%LOCALAPPDATA%\TavernTrace\live_sim_bench.jsonl")),
        help="Path to Cinder live_sim_bench.jsonl",
    )
    ap.add_argument(
        "--cinder-db",
        type=Path,
        default=Path(os.path.expandvars(r"%LOCALAPPDATA%\TavernTrace\cinder_matches.sqlite3")),
        help="Path to Cinder SQLite database",
    )
    ap.add_argument(
        "--diff-threshold",
        type=float,
        default=3.0,
        help="Percentage-point threshold to flag W/T/L differences (default: 3.0)",
    )
    ap.add_argument("--limit", type=int, default=0, help="Show only last N HDT simulations")
    ap.add_argument(
        "--show-inputs",
        action="store_true",
        help="Print HDT simulation inputs even for fights within threshold",
    )
    ap.add_argument(
        "--unmatched",
        action="store_true",
        help="Also print HDT simulations that had no matching Cinder record",
    )
    ap.add_argument("--export-json", type=Path, help="Optional output JSON report path")
    args = ap.parse_args()

    if args.hdt_log:
        log_files = [args.hdt_log] if args.hdt_log.is_file() else []
    else:
        log_files = sorted(args.hdt_logs_dir.glob("hdt_log*.txt"))

    if not log_files:
        print(f"No HDT log files found at {args.hdt_log or args.hdt_logs_dir}", file=sys.stderr)
        return 1

    hdt_sims = load_all_hdt_sims(log_files)
    bench_rows = load_cinder_bench(args.cinder_bench)
    db_rows = load_cinder_db(args.cinder_db)

    if args.limit > 0:
        hdt_sims = hdt_sims[-args.limit :]

    print(
        f"Parsed {len(hdt_sims)} HDT sims from {len(log_files)} file(s) | "
        f"Cinder JSONL rows: {len(bench_rows)} | Cinder DB round_odds: {len(db_rows)}"
    )
    if not bench_rows:
        print(
            f"[info] {args.cinder_bench} does not exist yet — matching historical odds from SQLite "
            "(Cinder elapsed_ms shows as '-' until a live game is played with the new build)."
        )
    print()

    hdr = (
        f"{'Time':19} {'T':>2} {'Src':6} "
        f"{'HDT W / T / L (Lth)':24} {'Cinder W / T / L (Lth)':24} "
        f"{'dW':>6} {'dT':>6} {'dL':>6} "
        f"{'HDT ms':>9} {'Cin ms':>8} {'Spd':>6}  Note"
    )
    print(hdr)
    print("-" * len(hdr))

    matched_count = 0
    jsonl_count = 0
    db_count = 0
    abs_dw: list[float] = []
    abs_dl: list[float] = []
    hdt_ms_all: list[float] = []
    hdt_ms_paired: list[float] = []
    cin_ms_paired: list[float] = []
    flagged: list[tuple[HdtSim, str, dict[str, Any], float]] = []
    export_rows: list[dict[str, Any]] = []

    for hdt in hdt_sims:
        hdt_ms_all.append(hdt.duration_ms)
        ts_lbl = hdt.ts.strftime("%Y-%m-%d %H:%M:%S") if hdt.ts else hdt.time_str
        turn_lbl = str(hdt.turn) if hdt.turn is not None else "?"
        match = match_cinder_entry(hdt, bench_rows, db_rows)
        if match is None:
            if args.unmatched:
                print(
                    f"{ts_lbl:19} {turn_lbl:>2} {'--':6} "
                    f"{fmt_wtl(hdt.win_pct, hdt.tie_pct, hdt.loss_pct, hdt.lethal_pct):24} "
                    f"{'(no cinder match)':24} "
                    f"{'':>6} {'':>6} {'':>6} "
                    f"{hdt.duration_ms:9.1f} {'-':>8} {'-':>6}  {hdt.actual_result or ''}"
                )
            continue

        src, c = match
        matched_count += 1
        if src == "jsonl":
            jsonl_count += 1
        else:
            db_count += 1

        cw = float(c["win_pct"])
        ct = float(c["tie_pct"])
        cl = float(c["loss_pct"])
        clth = float(c.get("lethal_pct", 0.0))
        dw = cw - hdt.win_pct
        dt_diff = ct - hdt.tie_pct
        dl = cl - hdt.loss_pct
        max_diff = max(abs(dw), abs(dt_diff), abs(dl))

        abs_dw.append(abs(dw))
        abs_dl.append(abs(dl))

        cin_ms = c.get("elapsed_ms")
        if cin_ms is not None and float(cin_ms) > 0:
            cin_ms_f = float(cin_ms)
            hdt_ms_paired.append(hdt.duration_ms)
            cin_ms_paired.append(cin_ms_f)
            cin_ms_str = f"{cin_ms_f:8.1f}"
            spd_str = f"{hdt.duration_ms / cin_ms_f:5.1f}x"
        else:
            cin_ms_str = f"{'-':>8}"
            spd_str = f"{'-':>6}"

        notes: list[str] = []
        if max_diff >= args.diff_threshold:
            notes.append(f"DIFF>{args.diff_threshold:.1f}%")
            flagged.append((hdt, src, c, max_diff))
        elif args.show_inputs:
            flagged.append((hdt, src, c, max_diff))
        if c.get("partial_effects"):
            notes.append(f"partial={c['partial_effects']}")
        if c.get("omitted_summary"):
            notes.append(str(c["omitted_summary"]))
        if hdt.actual_result:
            notes.append(f"act={hdt.actual_result}")

        print(
            f"{ts_lbl:19} {turn_lbl:>2} {src:6} "
            f"{fmt_wtl(hdt.win_pct, hdt.tie_pct, hdt.loss_pct, hdt.lethal_pct):24} "
            f"{fmt_wtl(cw, ct, cl, clth):24} "
            f"{dw:+6.1f} {dt_diff:+6.1f} {dl:+6.1f} "
            f"{hdt.duration_ms:9.1f} {cin_ms_str} {spd_str}  {' | '.join(notes)}"
        )

        if args.export_json:
            export_rows.append(
                {
                    "timestamp": ts_lbl,
                    "match_guid": hdt.match_guid,
                    "turn": hdt.turn,
                    "source": src,
                    "hdt": {
                        "win_pct": hdt.win_pct,
                        "tie_pct": hdt.tie_pct,
                        "loss_pct": hdt.loss_pct,
                        "lethal_pct": hdt.lethal_pct,
                        "death_pct": hdt.death_pct,
                        "duration_ms": hdt.duration_ms,
                        "iterations": hdt.iterations,
                        "actual_result": hdt.actual_result,
                        "input": hdt.input_lines,
                    },
                    "cinder": {
                        k: v for k, v in c.items() if not k.startswith("_")
                    },
                    "delta": {"win": dw, "tie": dt_diff, "loss": dl},
                }
            )

    print()
    print("=== SUMMARY ===")
    print(f"Matched fights : {matched_count} (jsonl={jsonl_count}, sqlite={db_count})")
    if hdt_ms_all:
        s_hdt = sorted(hdt_ms_all)
        p95 = s_hdt[min(len(s_hdt) - 1, int(0.95 * len(s_hdt)))]
        print(
            f"HDT calc ms    : median={statistics.median(s_hdt):.1f}ms, "
            f"mean={statistics.mean(s_hdt):.1f}ms, p95={p95:.1f}ms, max={max(s_hdt):.1f}ms "
            f"(n={len(s_hdt)})"
        )
    if cin_ms_paired:
        s_cin = sorted(cin_ms_paired)
        p95_c = s_cin[min(len(s_cin) - 1, int(0.95 * len(s_cin)))]
        ratios = [h / c for h, c in zip(hdt_ms_paired, cin_ms_paired) if c > 0]
        print(
            f"Cinder calc ms : median={statistics.median(s_cin):.1f}ms, "
            f"mean={statistics.mean(s_cin):.1f}ms, p95={p95_c:.1f}ms, max={max(s_cin):.1f}ms "
            f"(n={len(s_cin)}, median speedup={statistics.median(ratios):.1f}x)"
        )
    if abs_dw:
        diff_n = sum(1 for d in flagged if d[3] >= args.diff_threshold)
        print(
            f"Accuracy delta : mean |dWin|={statistics.mean(abs_dw):.2f}%, "
            f"max |dWin|={max(abs_dw):.1f}%, mean |dLoss|={statistics.mean(abs_dl):.2f}%, "
            f"flagged (>={args.diff_threshold:.1f}%)={diff_n}"
        )

    if flagged:
        print()
        print("=== FLAGGED / INSPECTED FIGHT INPUTS ===")
        for hdt, src, c, max_diff in flagged:
            ts_lbl = hdt.ts.strftime("%Y-%m-%d %H:%M:%S") if hdt.ts else hdt.time_str
            print(
                f"\n[{ts_lbl}] Turn {hdt.turn} ({src}) max_diff={max_diff:.1f}% | "
                f"HDT={hdt.win_pct:.1f}/{hdt.tie_pct:.1f}/{hdt.loss_pct:.1f} ({hdt.duration_ms:.1f}ms) vs "
                f"Cinder={float(c['win_pct']):.1f}/{float(c['tie_pct']):.1f}/{float(c['loss_pct']):.1f} "
                f"(omitted={c.get('omitted_summary') or 'none'})"
            )
            for line in hdt.input_lines:
                print(f"  {line}")

    if args.export_json:
        args.export_json.parent.mkdir(parents=True, exist_ok=True)
        args.export_json.write_text(json.dumps(export_rows, indent=2), encoding="utf-8")
        print(f"\nExported {len(export_rows)} matched fights to {args.export_json}")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
