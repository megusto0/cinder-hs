import csv
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import analyze  # noqa: E402


def _write_pm2_csv(
    path: Path,
    frame_times_ms: list[float],
    present_mode: str = "Hardware: Independent Flip",
    disp_lat_ms: float = 10.0,
    tracker_proc: str = "",
    tracker_presents: int = 0,
    qpc_mode: bool = False,
) -> None:
    cols = [
        "Application",
        "PresentMode",
        "FrameTime",
        "MsBetweenDisplayChange",
        "DisplayLatency",
        "GPUBusy",
        "QPCTime" if qpc_mode else "TimeInSeconds",
        "Dropped",
    ]
    with path.open("w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(cols)
        t_s = 0.0
        qpc = 1_000_000_000
        for idx, ft in enumerate(frame_times_ms):
            mode = present_mode
            if present_mode == "FLAP" and idx % 5 == 0:
                mode = "Composed: Flip"
            elif present_mode == "FLAP":
                mode = "Hardware: Independent Flip"
            w.writerow([
                "Hearthstone.exe",
                mode,
                f"{ft:.3f}",
                f"{ft:.3f}",
                f"{disp_lat_ms:.2f}",
                f"{ft * 0.4:.3f}",
                str(qpc) if qpc_mode else f"{t_s:.4f}",
                "0",
            ])
            t_s += ft / 1000.0
            qpc += int(ft * 10_000)
        for j in range(tracker_presents):
            w.writerow([
                tracker_proc,
                "Composed: Flip",
                "16.667",
                "16.667",
                "16.667",
                "0.5",
                str(1_000_000_000 + j * 10_000_000) if qpc_mode else f"{j * 1.0:.4f}",
                "0",
            ])


def _write_sys_csv(path: Path, cpu_vals: list[float], ram_vals: list[float]) -> None:
    with path.open("w", encoding="utf-8", newline="") as f:
        w = csv.writer(f)
        w.writerow(["elapsed_s", "hs_cpu_pct", "hs_ram_mb", "tracker_cpu_pct", "tracker_ram_mb", "tracker_priv_mb", "tracker_threads"])
        for i, (c, r) in enumerate(zip(cpu_vals, ram_vals), start=1):
            w.writerow([str(i), "25.0", "1400.0", f"{c:.2f}", f"{r:.1f}", f"{r:.1f}", "8"])


class AnalyzeTests(unittest.TestCase):
    def test_parses_pm1_legacy_columns(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "baseline_run1.csv"
            with p.open("w", encoding="utf-8", newline="") as f:
                w = csv.writer(f)
                w.writerow(["Application", "PresentMode", "MsBetweenPresents", "MsBetweenDisplayChange", "MsUntilDisplayed", "TimeInSeconds", "Dropped"])
                for i in range(100):
                    w.writerow(["Hearthstone.exe", "Hardware: Independent Flip", "10.0", "10.0", "11.5", f"{i * 0.01:.3f}", "0"])
            m = analyze.parse_presentmon_run(p)
            self.assertEqual(m.tracker, "baseline")
            self.assertAlmostEqual(m.avg_fps, 100.0, delta=0.5)
            self.assertAlmostEqual(m.indep_flip_pct, 100.0, delta=0.1)
            self.assertAlmostEqual(m.disp_lat_med_ms or 0.0, 11.5, delta=0.1)
            self.assertIsNone(m.tracker_presents_per_s)

    def test_baseline_vs_cinder_vs_hdt_comparison_and_perf_attribution(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            # 120 frames at 10.0 ms = 100 FPS baseline (over ~1.2s, scaled clearly)
            base_ft = [10.0] * 200
            _write_pm2_csv(d / "baseline_bg_run1.presentmon.csv", base_ft, "Hardware: Independent Flip", 9.0)
            (d / "baseline_bg_run1.meta.json").write_text(json.dumps({"scenario": "baseline_bg", "tracker": "baseline", "duration_s": 2.0}), encoding="utf-8")

            # Cinder: matches baseline FPS, 0 idle presents, 0.15% CPU, 65 MB RAM
            cinder_ft = [10.0] * 199 + [25.0]  # 1 stutter > 2x median
            _write_pm2_csv(d / "cinder_bg_run1.presentmon.csv", cinder_ft, "Hardware: Independent Flip", 9.1, tracker_proc="cinder.exe", tracker_presents=0, qpc_mode=True)
            (d / "cinder_bg_run1.meta.json").write_text(json.dumps({"scenario": "cinder_bg", "tracker": "cinder", "duration_s": 2.0, "qpc_frequency": 10_000_000}), encoding="utf-8")
            _write_sys_csv(d / "cinder_bg_run1.sys.csv", [0.10, 0.20], [64.0, 66.0])

            # HDT: composed flip flapping, lower 1% lows, higher presents/s, 8.5% CPU, 380 MB RAM
            hdt_ft = [10.5] * 180 + [28.0] * 20
            _write_pm2_csv(d / "hdt_bg_run1.presentmon.csv", hdt_ft, "FLAP", 18.0, tracker_proc="HearthstoneDeckTracker.exe", tracker_presents=60)
            (d / "hdt_bg_run1.meta.json").write_text(json.dumps({"scenario": "hdt_bg", "tracker": "hdt", "duration_s": 2.0}), encoding="utf-8")
            _write_sys_csv(d / "hdt_bg_run1.sys.csv", [6.0, 11.0], [360.0, 400.0])

            csvs = analyze.discover_csvs([str(d)])
            self.assertEqual(len(csvs), 3)
            runs = [analyze.parse_presentmon_run(c) for c in csvs]

            by_trk = {r.tracker: r for r in runs}
            self.assertAlmostEqual(by_trk["baseline"].avg_fps, 100.0, delta=0.5)
            self.assertEqual(by_trk["cinder"].tracker_presents_per_s, 0.0)
            self.assertAlmostEqual(by_trk["cinder"].tracker_cpu_med_pct or 0.0, 0.15, delta=0.02)
            self.assertGreater(by_trk["hdt"].tracker_presents_per_s or 0.0, 20.0)
            self.assertGreater(by_trk["hdt"].mode_transitions_per_min, 100.0)

            # Verify QPC perf-log attribution hits the 25ms frame at index 199
            stutter_qpc = by_trk["cinder"].qpc_frame_starts[-1][0]
            perf_log = d / "perf.log"
            perf_log.write_text(f"{stutter_qpc + 1000}, sim_start, 12.0, threads=8\n", encoding="utf-8")
            events = analyze.parse_perf_log(perf_log)
            report = analyze.build_markdown_report(runs, perf_events=events)
            self.assertIn("baseline_bg", report)
            self.assertIn("cinder_bg", report)
            self.assertIn("hdt_bg", report)
            self.assertIn("sim_start", report)
            self.assertIn("65 / 66 MB", report)

    def test_parses_locale_decimal_commas_in_sys_csv(self) -> None:
        self.assertAlmostEqual(analyze._parse_float("208,7") or 0.0, 208.7)
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            _write_pm2_csv(
                d / "cinder_static_run1.presentmon.csv",
                [10.0] * 20,
                tracker_proc="cinder.exe",
                tracker_presents=0,
            )
            (d / "cinder_static_run1.meta.json").write_text(
                json.dumps({"scenario": "cinder_static", "tracker": "cinder", "duration_s": 2.0}),
                encoding="utf-8",
            )
            with (d / "cinder_static_run1.sys.csv").open("w", encoding="utf-8", newline="") as f:
                w = csv.writer(f)
                w.writerow(["elapsed_s", "hs_cpu_pct", "hs_ram_mb", "tracker_cpu_pct", "tracker_ram_mb", "tracker_priv_mb", "tracker_threads"])
                w.writerow(["1", "", "2025,24", "", "205,9", "761,43", "60"])
                w.writerow(["2,04", "239,91", "2025,73", "10,5", "208,7", "763,68", "61"])
            run = analyze.parse_presentmon_run(d / "cinder_static_run1.presentmon.csv")
            self.assertAlmostEqual(run.tracker_cpu_med_pct or 0.0, 10.5, delta=0.01)
            self.assertAlmostEqual(run.tracker_ram_med_mb or 0.0, 207.3, delta=0.01)
            self.assertAlmostEqual(run.tracker_ram_peak_mb or 0.0, 208.7, delta=0.01)


if __name__ == "__main__":
    unittest.main()
