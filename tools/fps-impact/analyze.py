#!/usr/bin/env python3
"""
Analyze PresentMon CSVs + resource logs for Baseline vs Cinder vs HDT vs Firestone FPS impact.

Implements GAME_FPS_IMPACT_SPEC.md (§1 budgets, §4 metrics & QPC perf-log attribution).
Uses Python 3 standard library only.
"""

from __future__ import annotations

import argparse
import csv
import glob
import json
import math
import os
import statistics
import sys
from dataclasses import dataclass, field
from pathlib import Path
from typing import Dict, Iterable, List, Optional, Tuple


DEFAULT_QPC_FREQ = 10_000_000


def _pick_col(header: List[str], candidates: Iterable[str]) -> Optional[str]:
    lower_map = {c.strip().lower(): c for c in header}
    for cand in candidates:
        hit = lower_map.get(cand.lower())
        if hit is not None:
            return hit
    return None


def _parse_float(raw: Optional[str]) -> Optional[float]:
    if raw is None:
        return None
    s = raw.strip()
    if not s or s.upper() in ("NA", "N/A", "NAN", "INF", "-INF"):
        return None
    if "," in s and "." not in s:
        s = s.replace(",", ".")
    try:
        v = float(s)
        return v if math.isfinite(v) else None
    except ValueError:
        return None


def _parse_bool(raw: Optional[str]) -> bool:
    if not raw:
        return False
    return raw.strip().lower() in ("1", "true", "yes")


def percentile(sorted_vals: List[float], q: float) -> float:
    """Linear-interpolated quantile q in [0, 1] over pre-sorted non-empty list."""
    if not sorted_vals:
        return 0.0
    if len(sorted_vals) == 1:
        return sorted_vals[0]
    pos = q * (len(sorted_vals) - 1)
    lo = int(math.floor(pos))
    hi = int(math.ceil(pos))
    if lo == hi:
        return sorted_vals[lo]
    frac = pos - lo
    return sorted_vals[lo] * (1.0 - frac) + sorted_vals[hi] * frac


def _classify_process(name: str) -> Optional[str]:
    low = os.path.basename(name.strip().strip('"')).lower()
    if "hearthstonedecktracker" in low or "hearthstone deck tracker" in low:
        return "hdt"
    if "firestone" in low or "overwolf" in low:
        return "firestone"
    if low == "cinder.exe" or low == "cinder":
        return "cinder"
    if "hearthstone" in low:
        return "hearthstone"
    return None


@dataclass
class RunMetrics:
    run_id: str
    scenario: str
    tracker: str
    duration_s: float
    hs_frames: int
    avg_fps: float
    low_1_fps: float
    low_0_1_fps: float
    median_ms: float
    p95_ms: float
    p99_ms: float
    stutters_gt_2x: int
    stutters_per_min: float
    gpu_busy_med_ms: Optional[float]
    disp_lat_med_ms: Optional[float]
    disp_lat_p95_ms: Optional[float]
    indep_flip_pct: float
    mode_transitions_per_min: float
    tracker_presents_per_s: Optional[float]
    tracker_cpu_med_pct: Optional[float]
    tracker_cpu_p95_pct: Optional[float]
    tracker_ram_med_mb: Optional[float]
    tracker_ram_peak_mb: Optional[float]
    qpc_frame_starts: List[Tuple[int, int, float]] = field(default_factory=list)


@dataclass
class PerfEvent:
    qpc_ts: int
    event: str
    duration_ms: float
    detail: str


def _parse_sys_csv(sys_path: Path) -> Tuple[Optional[float], Optional[float], Optional[float], Optional[float]]:
    if not sys_path.exists():
        return (None, None, None, None)
    cpus: List[float] = []
    rams: List[float] = []
    with sys_path.open("r", encoding="utf-8-sig", newline="") as f:
        reader = csv.DictReader(f)
        for row in reader:
            c = _parse_float(row.get("tracker_cpu_pct"))
            r = _parse_float(row.get("tracker_ram_mb"))
            if c is not None:
                cpus.append(c)
            if r is not None:
                rams.append(r)
    cpus.sort()
    rams.sort()
    cpu_med = percentile(cpus, 0.5) if cpus else None
    cpu_p95 = percentile(cpus, 0.95) if cpus else None
    ram_med = percentile(rams, 0.5) if rams else None
    ram_peak = max(rams) if rams else None
    return (cpu_med, cpu_p95, ram_med, ram_peak)


def _infer_scenario_and_tracker(stem: str, meta: dict, tracker_seen: Optional[str]) -> Tuple[str, str]:
    clean_stem = stem[:-11] if stem.endswith(".presentmon") else stem
    if meta:
        scen = str(meta.get("scenario") or "").strip()
        trk = str(meta.get("tracker") or "").strip().lower()
        if scen and trk:
            return scen, trk
    # Strip trailing _runN or _N
    parts = clean_stem.split("_")
    if parts and (parts[-1].startswith("run") or parts[-1].isdigit()):
        base = "_".join(parts[:-1]) or clean_stem
    else:
        base = clean_stem
    low = base.lower()
    if tracker_seen in ("cinder", "hdt", "firestone"):
        trk = tracker_seen
    elif "hdt" in low:
        trk = "hdt"
    elif "firestone" in low:
        trk = "firestone"
    elif "cinder" in low:
        trk = "cinder"
    else:
        trk = "baseline"
    scen = base if base else trk
    return scen, trk


def parse_presentmon_run(csv_path: Path) -> RunMetrics:
    base_name = csv_path.name
    stem_base = base_name[:-len(".presentmon.csv")] if base_name.endswith(".presentmon.csv") else csv_path.stem
    meta_path = csv_path.with_name(f"{stem_base}.meta.json")
    sys_path = csv_path.with_name(f"{stem_base}.sys.csv")
    meta: dict = {}
    if meta_path.exists():
        try:
            meta = json.loads(meta_path.read_text(encoding="utf-8"))
        except Exception:
            meta = {}
    qpc_freq = int((meta.get("hardware") or {}).get("qpc_frequency") or meta.get("qpc_frequency") or DEFAULT_QPC_FREQ)

    hs_frame_ms: List[float] = []
    hs_gpu_ms: List[float] = []
    hs_disp_lat_ms: List[float] = []
    hs_modes: List[str] = []
    hs_times_s: List[float] = []
    qpc_frames: List[Tuple[int, int, float]] = []

    tracker_presents = 0
    tracker_seen: Optional[str] = None

    with csv_path.open("r", encoding="utf-8-sig", newline="") as f:
        reader = csv.DictReader(f)
        if not reader.fieldnames:
            raise ValueError(f"Empty PresentMon CSV header: {csv_path}")
        hdr = reader.fieldnames
        c_proc = _pick_col(hdr, ["Application", "ProcessName", "Name"])
        c_ft = _pick_col(hdr, ["FrameTime", "MsBetweenPresents"])
        c_dc = _pick_col(hdr, ["MsBetweenDisplayChange", "DisplayTime"])
        c_lat = _pick_col(hdr, ["DisplayLatency", "MsUntilDisplayed", "ClickToPhotonLatency", "AllInputToPhotonLatency"])
        c_gpu = _pick_col(hdr, ["GPUBusy", "MsGPUBusy"])
        c_mode = _pick_col(hdr, ["PresentMode"])
        c_time = _pick_col(hdr, ["TimeInSeconds", "CPUStartTime", "CPUStartTimeInMs", "QPCTime"])
        c_dropped = _pick_col(hdr, ["Dropped"])

        if c_proc is None or c_ft is None:
            raise ValueError(f"Missing Application/FrameTime columns in {csv_path}: {hdr}")

        time_is_ms = c_time is not None and "inms" in c_time.lower()
        time_is_qpc = c_time is not None and "qpc" in c_time.lower()

        for row in reader:
            role = _classify_process(row.get(c_proc, ""))
            if role in ("cinder", "hdt", "firestone"):
                tracker_seen = role
                tracker_presents += 1
                continue
            if role != "hearthstone":
                continue

            ft = _parse_float(row.get(c_ft))
            if ft is None or ft <= 0.0:
                continue
            hs_frame_ms.append(ft)

            if c_gpu:
                gv = _parse_float(row.get(c_gpu))
                if gv is not None and gv >= 0.0:
                    hs_gpu_ms.append(gv)

            dropped = _parse_bool(row.get(c_dropped)) if c_dropped else False
            if c_lat and not dropped:
                lv = _parse_float(row.get(c_lat))
                if lv is not None and lv >= 0.0:
                    hs_disp_lat_ms.append(lv)
            elif c_dc and not dropped:
                dv = _parse_float(row.get(c_dc))
                if dv is not None and dv >= 0.0:
                    pass

            if c_mode:
                mode_val = (row.get(c_mode) or "").strip()
                if mode_val:
                    hs_modes.append(mode_val)

            if c_time:
                tv = _parse_float(row.get(c_time))
                if tv is not None:
                    if time_is_qpc:
                        t_s = tv / qpc_freq
                        hs_times_s.append(t_s)
                        qpc_int = int(round(tv))
                        dur_ticks = int(round((ft / 1000.0) * qpc_freq))
                        qpc_frames.append((qpc_int, qpc_int + dur_ticks, ft))
                    elif time_is_ms:
                        hs_times_s.append(tv / 1000.0)
                    else:
                        hs_times_s.append(tv)

    if not hs_frame_ms:
        raise ValueError(f"No Hearthstone.exe frame rows found in {csv_path}")

    duration_s = float(meta.get("duration_s") or 0.0)
    if len(hs_times_s) >= 2 and (hs_times_s[-1] - hs_times_s[0]) > 1.0:
        duration_s = hs_times_s[-1] - hs_times_s[0]
    elif duration_s <= 0.0:
        duration_s = sum(hs_frame_ms) / 1000.0
    duration_min = max(duration_s / 60.0, 1e-6)

    total_time_ms = sum(hs_frame_ms)
    avg_fps = (len(hs_frame_ms) * 1000.0) / total_time_ms if total_time_ms > 0.0 else 0.0

    sorted_ft = sorted(hs_frame_ms)
    median_ms = percentile(sorted_ft, 0.50)
    p95_ms = percentile(sorted_ft, 0.95)
    p99_ms = percentile(sorted_ft, 0.99)

    n_1 = max(1, int(math.ceil(len(sorted_ft) * 0.01)))
    slow_1 = sorted_ft[-n_1:]
    low_1_fps = 1000.0 / (sum(slow_1) / len(slow_1))

    n_0_1 = max(1, int(math.ceil(len(sorted_ft) * 0.001)))
    slow_0_1 = sorted_ft[-n_0_1:]
    low_0_1_fps = 1000.0 / (sum(slow_0_1) / len(slow_0_1))

    stutter_thresh = median_ms * 2.0
    stutters = sum(1 for ft in hs_frame_ms if ft > stutter_thresh)
    stutters_per_min = stutters / duration_min

    indep_count = sum(1 for m in hs_modes if "independent flip" in m.lower())
    indep_pct = (indep_count * 100.0 / len(hs_modes)) if hs_modes else 0.0
    transitions = sum(1 for a, b in zip(hs_modes, hs_modes[1:]) if a != b)
    transitions_per_min = transitions / duration_min

    hs_gpu_sorted = sorted(hs_gpu_ms)
    gpu_med = percentile(hs_gpu_sorted, 0.50) if hs_gpu_sorted else None

    hs_lat_sorted = sorted(hs_disp_lat_ms)
    lat_med = percentile(hs_lat_sorted, 0.50) if hs_lat_sorted else None
    lat_p95 = percentile(hs_lat_sorted, 0.95) if hs_lat_sorted else None

    scenario, tracker = _infer_scenario_and_tracker(stem_base, meta, tracker_seen)
    cpu_med, cpu_p95, ram_med, ram_peak = _parse_sys_csv(sys_path)

    tracker_pres_s: Optional[float] = None
    if tracker in ("cinder", "hdt", "firestone"):
        tracker_pres_s = tracker_presents / max(duration_s, 1e-6)

    return RunMetrics(
        run_id=stem_base,
        scenario=scenario,
        tracker=tracker,
        duration_s=duration_s,
        hs_frames=len(hs_frame_ms),
        avg_fps=avg_fps,
        low_1_fps=low_1_fps,
        low_0_1_fps=low_0_1_fps,
        median_ms=median_ms,
        p95_ms=p95_ms,
        p99_ms=p99_ms,
        stutters_gt_2x=stutters,
        stutters_per_min=stutters_per_min,
        gpu_busy_med_ms=gpu_med,
        disp_lat_med_ms=lat_med,
        disp_lat_p95_ms=lat_p95,
        indep_flip_pct=indep_pct,
        mode_transitions_per_min=transitions_per_min,
        tracker_presents_per_s=tracker_pres_s,
        tracker_cpu_med_pct=cpu_med,
        tracker_cpu_p95_pct=cpu_p95,
        tracker_ram_med_mb=ram_med,
        tracker_ram_peak_mb=ram_peak,
        qpc_frame_starts=qpc_frames,
    )


def _median_opt(vals: List[Optional[float]]) -> Optional[float]:
    clean = [v for v in vals if v is not None]
    return statistics.median(clean) if clean else None


def _fmt_num(val: Optional[float], fmt: str = "{:.1f}", fallback: str = "—") -> str:
    return fmt.format(val) if val is not None else fallback


def _fmt_delta_pct(val: float, base: float) -> str:
    if base <= 0.0:
        return "—"
    pct = (val - base) * 100.0 / base
    return f"{pct:+.2f}%"


def parse_perf_log(perf_path: Path) -> List[PerfEvent]:
    events: List[PerfEvent] = []
    if not perf_path.exists():
        return events
    with perf_path.open("r", encoding="utf-8", errors="replace") as f:
        for line in f:
            s = line.strip()
            if not s or s.startswith("#"):
                continue
            parts = [p.strip() for p in s.split(",")]
            if len(parts) < 3:
                continue
            try:
                qpc = int(parts[0])
                dur = float(parts[2])
            except ValueError:
                continue
            detail = ",".join(parts[3:]) if len(parts) > 3 else ""
            events.append(PerfEvent(qpc_ts=qpc, event=parts[1], duration_ms=dur, detail=detail))
    events.sort(key=lambda e: e.qpc_ts)
    return events


def attribute_stutters(run: RunMetrics, events: List[PerfEvent], qpc_freq: int = DEFAULT_QPC_FREQ) -> List[Tuple[float, PerfEvent]]:
    if not run.qpc_frame_starts or not events:
        return []
    thresh = run.median_ms * 2.0
    hits: List[Tuple[float, PerfEvent]] = []
    ev_idx = 0
    for f_start, f_end, ft in run.qpc_frame_starts:
        if ft <= thresh:
            continue
        while ev_idx < len(events) and events[ev_idx].qpc_ts + int(events[ev_idx].duration_ms * qpc_freq / 1000.0) < f_start:
            ev_idx += 1
        j = ev_idx
        while j < len(events) and events[j].qpc_ts <= f_end:
            hits.append((ft, events[j]))
            j += 1
    return hits


def build_markdown_report(runs: List[RunMetrics], perf_events: Optional[List[PerfEvent]] = None) -> str:
    by_scen: Dict[str, List[RunMetrics]] = {}
    for r in runs:
        by_scen.setdefault(r.scenario, []).append(r)

    order_rank = {"baseline": 0, "cinder": 1, "hdt": 2, "firestone": 3}
    scenarios = sorted(
        by_scen.keys(),
        key=lambda sc: (order_rank.get(by_scen[sc][0].tracker, 9), sc),
    )

    # Pick baseline scenario matching tag if possible, else first baseline
    baselines = [sc for sc in scenarios if by_scen[sc][0].tracker == "baseline"]
    base_avg: Optional[float] = None
    base_1pct: Optional[float] = None
    base_p99: Optional[float] = None
    if baselines:
        b_runs = by_scen[baselines[0]]
        base_avg = statistics.median([r.avg_fps for r in b_runs])
        base_1pct = statistics.median([r.low_1_fps for r in b_runs])
        base_p99 = statistics.median([r.p99_ms for r in b_runs])

    lines: List[str] = []
    lines.append("## Game FPS Impact Comparison (Medians Across Runs)")
    lines.append("")
    lines.append(
        "| Scenario | Runs | Avg FPS (Δ vs Base) | 1% Low (Δ) | 0.1% Low | p99 ms (Δ) | "
        "Stutters/min | Indep Flip % | Mode Flaps/min | Latency med/p95 ms | "
        "Overlay Pres/s | Tracker CPU med/p95 | Tracker RAM med/peak |"
    )
    lines.append("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")

    for sc in scenarios:
        sruns = by_scen[sc]
        trk = sruns[0].tracker
        avg_m = statistics.median([r.avg_fps for r in sruns])
        l1_m = statistics.median([r.low_1_fps for r in sruns])
        l01_m = statistics.median([r.low_0_1_fps for r in sruns])
        p99_m = statistics.median([r.p99_ms for r in sruns])
        stut_m = statistics.median([r.stutters_per_min for r in sruns])
        iflip_m = statistics.median([r.indep_flip_pct for r in sruns])
        flap_m = statistics.median([r.mode_transitions_per_min for r in sruns])
        lat_med = _median_opt([r.disp_lat_med_ms for r in sruns])
        lat_p95 = _median_opt([r.disp_lat_p95_ms for r in sruns])
        pres_m = _median_opt([r.tracker_presents_per_s for r in sruns])
        cpu_med = _median_opt([r.tracker_cpu_med_pct for r in sruns])
        cpu_p95 = _median_opt([r.tracker_cpu_p95_pct for r in sruns])
        ram_med = _median_opt([r.tracker_ram_med_mb for r in sruns])
        ram_peak = _median_opt([r.tracker_ram_peak_mb for r in sruns])

        if trk != "baseline" and base_avg is not None and base_1pct is not None and base_p99 is not None:
            avg_col = f"{avg_m:.1f} ({_fmt_delta_pct(avg_m, base_avg)})"
            l1_col = f"{l1_m:.1f} ({_fmt_delta_pct(l1_m, base_1pct)})"
            p99_col = f"{p99_m:.2f} ({p99_m - base_p99:+.2f})"
        else:
            avg_col = f"{avg_m:.1f}"
            l1_col = f"{l1_m:.1f}"
            p99_col = f"{p99_m:.2f}"

        lat_col = f"{_fmt_num(lat_med, '{:.1f}')} / {_fmt_num(lat_p95, '{:.1f}')}"
        pres_col = _fmt_num(pres_m, "{:.2f}")
        cpu_col = (
            f"{_fmt_num(cpu_med, '{:.2f}')}% / {_fmt_num(cpu_p95, '{:.2f}')}%"
            if cpu_med is not None
            else "—"
        )
        ram_col = (
            f"{_fmt_num(ram_med, '{:.0f}')} / {_fmt_num(ram_peak, '{:.0f}')} MB"
            if ram_med is not None
            else "—"
        )

        lines.append(
            f"| {sc} | {len(sruns)} | {avg_col} | {l1_col} | {l01_m:.1f} | {p99_col} | "
            f"{stut_m:.2f} | {iflip_m:.1f}% | {flap_m:.2f} | {lat_col} | "
            f"{pres_col} | {cpu_col} | {ram_col} |"
        )

    lines.append("")
    lines.append("### Per-Run Breakdown")
    lines.append("")
    lines.append(
        "| Run | Tracker | Dur s | Frames | Avg FPS | 1% Low | med / p95 / p99 ms | "
        "Stutters | Indep Flip % | Tracker Pres/s | Tracker CPU med % | Tracker RAM MB |"
    )
    lines.append("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
    for r in sorted(runs, key=lambda x: x.run_id):
        lines.append(
            f"| {r.run_id} | {r.tracker} | {r.duration_s:.0f} | {r.hs_frames} | {r.avg_fps:.1f} | "
            f"{r.low_1_fps:.1f} | {r.median_ms:.2f} / {r.p95_ms:.2f} / {r.p99_ms:.2f} | "
            f"{r.stutters_gt_2x} | {r.indep_flip_pct:.1f}% | "
            f"{_fmt_num(r.tracker_presents_per_s, '{:.2f}')} | "
            f"{_fmt_num(r.tracker_cpu_med_pct, '{:.2f}')} | "
            f"{_fmt_num(r.tracker_ram_med_mb, '{:.0f}')} |"
        )

    if perf_events:
        lines.append("")
        lines.append("### Perf Log Spike Attribution (`CINDER_PERF_LOG=1`)")
        lines.append("")
        any_hits = False
        for r in runs:
            if r.tracker != "cinder":
                continue
            hits = attribute_stutters(r, perf_events)
            if hits:
                any_hits = True
                lines.append(f"- **{r.run_id}**: {len(hits)} stutter overlap(s)")
                for ft, ev in hits[:15]:
                    lines.append(f"  - Frame `{ft:.2f} ms` overlapped `{ev.event}` ({ev.duration_ms:.2f} ms) {ev.detail}")
        if not any_hits:
            lines.append("0 frames > 2x median overlapped recorded cinder perf events.")

    return "\n".join(lines) + "\n"


def discover_csvs(inputs: List[str]) -> List[Path]:
    found: List[Path] = []
    for item in inputs:
        p = Path(item)
        if p.is_dir():
            found.extend(sorted(p.glob("*.presentmon.csv")))
            plain = [c for c in sorted(p.glob("*.csv")) if not c.name.endswith(".sys.csv") and not c.name.endswith(".presentmon.csv")]
            found.extend(plain)
        elif p.is_file():
            found.append(p)
        else:
            for g in sorted(glob.glob(item)):
                gp = Path(g)
                if gp.is_file():
                    found.append(gp)
    seen = set()
    uniq: List[Path] = []
    for p in found:
        rp = p.resolve()
        if rp not in seen:
            seen.add(rp)
            uniq.append(p)
    return uniq


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Compare Baseline vs Cinder vs HDT vs Firestone PresentMon captures.")
    parser.add_argument(
        "inputs",
        nargs="*",
        default=["tools/fps-impact/runs"],
        help="Directories, CSV files, or globs containing PresentMon outputs (default: tools/fps-impact/runs)",
    )
    parser.add_argument("--perf-log", type=str, default="", help="Optional CINDER_PERF_LOG=1 file path for QPC attribution")
    parser.add_argument("--out", type=str, default="", help="Optional Markdown file path to write report")
    args = parser.parse_args(argv)

    csvs = discover_csvs(args.inputs)
    if not csvs:
        print(f"No PresentMon CSV files found in: {args.inputs}", file=sys.stderr)
        return 1

    runs: List[RunMetrics] = []
    for c in csvs:
        try:
            runs.append(parse_presentmon_run(c))
        except Exception as exc:
            print(f"Skipping {c}: {exc}", file=sys.stderr)

    if not runs:
        print("No valid Hearthstone runs could be parsed.", file=sys.stderr)
        return 1

    perf_events = parse_perf_log(Path(args.perf_log)) if args.perf_log else None
    report = build_markdown_report(runs, perf_events=perf_events)
    print(report)

    if args.out:
        out_path = Path(args.out)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(report, encoding="utf-8")
        print(f"Wrote report to {out_path}")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
