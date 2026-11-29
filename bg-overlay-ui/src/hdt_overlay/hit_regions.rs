use eframe::egui::{Pos2, Rect};

/// Collects every interactive overlay rectangle emitted during the current frame
/// (Top Odds Bar, Right Rail / Collapsed Tab, Filter & Lobby Popovers, Left Leaderboard hover zones).
///
/// The live Win32 overlay queries `hit_regions.contains(cursor_pos)` to toggle `WS_EX_TRANSPARENT`
/// cleanly—passing clicks straight through to Hearthstone everywhere outside active overlay regions.
#[derive(Clone, Debug, Default)]
pub struct OverlayHitRegions {
    pub regions: Vec<Rect>,
}

impl OverlayHitRegions {
    pub fn new() -> Self {
        Self {
            regions: Vec::with_capacity(16),
        }
    }

    pub fn push(&mut self, rect: Rect) {
        if rect.width() > 0.0 && rect.height() > 0.0 {
            self.regions.push(rect);
        }
    }

    pub fn contains(&self, pos: Pos2) -> bool {
        self.regions.iter().any(|r| r.contains(pos))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Rect> {
        self.regions.iter()
    }
}
