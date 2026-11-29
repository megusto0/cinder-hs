use bg_state_engine::RecruitTimer;
use eframe::egui;

pub fn show(ui: &mut egui::Ui, timer: RecruitTimer, remaining_ms: u32) {
    let label = if remaining_ms == 0 {
        "Recruit estimate expired".to_owned()
    } else {
        format!("Recruit estimate  {}s", remaining_ms.div_ceil(1000))
    };
    let fraction = remaining_ms as f32 / (f32::from(timer.seconds) * 1000.0).max(1.0);
    ui.add(
        egui::ProgressBar::new(fraction)
            .desired_width(270.0)
            .text(label),
    );
}

#[cfg(any(windows, test))]
mod alerts {
    use bg_state_engine::{Phase, Snapshot, elapsed_clock_ms};

    #[derive(Default)]
    pub struct PhaseAlerts {
        last_phase: Option<(u32, u32, Phase, u32)>,
        rope_armed: bool,
    }

    impl PhaseAlerts {
        pub fn observe(
            &mut self,
            snapshot: Option<&Snapshot>,
            now: u32,
            remaining: Option<u32>,
        ) -> bool {
            let phase = snapshot.and_then(|s| {
                s.phase_clock_ms
                    .map(|ms| (s.match_number, s.round, s.phase, ms))
            });
            self.observe_clock(phase, now, remaining)
        }

        fn observe_clock(
            &mut self,
            phase: Option<(u32, u32, Phase, u32)>,
            now: u32,
            remaining: Option<u32>,
        ) -> bool {
            const ROPE_MS: u32 = 15_000;
            if phase != self.last_phase {
                self.last_phase = phase;
                self.rope_armed = remaining.is_some_and(|ms| ms > ROPE_MS);
                return phase.is_some_and(|(_, _, phase, clock)| {
                    matches!(phase, Phase::HeroSelect | Phase::Recruit)
                        && elapsed_clock_ms(clock, now) < 3000
                });
            }
            if self.rope_armed && remaining.is_some_and(|ms| ms <= ROPE_MS) {
                self.rope_armed = false;
                return remaining.is_some_and(|ms| ms > 0);
            }
            false
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn alerts_once_per_phase_and_once_for_crossing_rope_threshold() {
            let mut detector = PhaseAlerts::default();
            assert!(!detector.observe(None, 60_000, None));
            let recruit = Some((1, 2, Phase::Recruit, 60_000));
            assert!(detector.observe_clock(recruit, 60_050, Some(45_000)));
            assert!(!detector.observe_clock(recruit, 60_400, Some(44_650)));
            assert!(detector.observe_clock(recruit, 90_050, Some(15_000)));
            assert!(!detector.observe_clock(recruit, 91_050, Some(14_000)));
            assert!(!detector.observe_clock(
                Some((1, 3, Phase::Recruit, 120_000)),
                155_000,
                Some(9000)
            ));
            assert!(!detector.observe_clock(None, 155_000, None));
        }
    }
}

#[cfg(windows)]
pub use alerts::PhaseAlerts;
