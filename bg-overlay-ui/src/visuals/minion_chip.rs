use super::asset_cache::{AssetCache, Layer, TIERS, is_golden};
use bg_state_engine::Minion;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Vec2};

pub struct Chip<'a> {
    pub minion: &'a Minion,
    pub name: &'a str,
    pub tier: Option<u8>,
    pub tribes: &'a [String],
}

impl Chip<'_> {
    pub fn show(&self, ui: &mut egui::Ui, width: f32, assets: &mut AssetCache) {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(width, width * 1.2), Sense::hover());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let painter = ui.painter();
        let has = |keyword: &str| self.minion.keywords.iter().any(|value| value == keyword);
        let id = self.minion.card_id.as_deref().unwrap_or("");
        let golden = self.minion.golden == Some(true) || is_golden(id);
        let point = |x, y| rect.min + egui::vec2(rect.width() * x, rect.height() * y);
        let framed = Rect::from_min_max(rect.min, point(1.0286, 1.0));
        let paint_layer = |layer, bounds| {
            let Some(texture) = assets.layer(layer) else {
                return false;
            };
            painter.image(
                texture,
                bounds,
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            true
        };

        if has("TAUNT") && !paint_layer(variant(golden, Layer::Taunt, Layer::TauntGolden), framed) {
            painter.rect_stroke(
                relative(rect, 0.14, 0.08, 0.73, 0.81),
                width * 0.16,
                Stroke::new(2.0, Color32::from_rgb(142, 130, 112)),
                egui::StrokeKind::Outside,
            );
        }
        let center = Pos2::new(
            framed.left() + framed.width() * 0.5015,
            framed.top() + framed.height() * 0.4660,
        );
        let radius = egui::vec2(framed.width() * 0.299, framed.height() * 0.346);
        if let Some(texture) = assets.portrait(id, self.name) {
            let portrait = Rect::from_min_size(point(0.07, 0.10), Vec2::splat(width * 0.85));
            painter.image(
                texture,
                portrait,
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            painter.add(Shape::ellipse_filled(
                center,
                radius,
                Color32::from_rgb(47, 40, 34),
            ));
            let initials = initials(self.name);
            painter.text(
                center,
                Align2::CENTER_CENTER,
                initials,
                FontId::proportional(width * 0.23),
                Color32::from_rgb(224, 195, 145),
            );
        }
        let paint_layer = |layer, bounds| {
            let Some(texture) = assets.layer(layer) else {
                return false;
            };
            painter.image(
                texture,
                bounds,
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            true
        };
        if !paint_layer(variant(golden, Layer::Normal, Layer::Golden), framed) {
            painter.add(Shape::ellipse_stroke(
                center,
                radius,
                Stroke::new(
                    width * 0.045,
                    if golden {
                        Color32::from_rgb(224, 174, 73)
                    } else {
                        Color32::from_rgb(185, 166, 141)
                    },
                ),
            ));
            for (x, color) in [
                (0.31, Color32::from_rgb(124, 78, 33)),
                (0.72, Color32::from_rgb(123, 46, 39)),
            ] {
                painter.circle_filled(point(x, 0.69), width * 0.12, color);
            }
        }
        if has("REBORN")
            && !paint_layer(variant(golden, Layer::Reborn, Layer::RebornGolden), framed)
        {
            painter.add(Shape::ellipse_stroke(
                center,
                radius + Vec2::splat(1.0),
                Stroke::new(1.0, Color32::LIGHT_BLUE),
            ));
        }
        if has("DIVINE_SHIELD") && !paint_layer(Layer::Shield, framed) {
            painter.add(Shape::ellipse_stroke(
                center,
                radius + Vec2::splat(3.0),
                Stroke::new(1.2, Color32::LIGHT_YELLOW),
            ));
        }
        if (has("VENOMOUS") || has("POISONOUS"))
            && !paint_layer(Layer::Venomous, relative(rect, 0.33, 0.777, 0.092, 0.14))
        {
            painter.circle_filled(point(0.376, 0.842), width * 0.055, Color32::LIGHT_GREEN);
        }
        if has("DEATHRATTLE")
            && !paint_layer(Layer::Deathrattle, relative(rect, 0.43, 0.788, 0.204, 0.13))
        {
            marker(painter, point(0.53, 0.85), "D", width);
        }
        if has("CLEAVE") {
            marker(painter, point(0.23, 0.30), "C", width);
        }
        if has("WINDFURY") {
            marker(painter, point(0.80, 0.30), "W", width);
        }
        if let Some(tier @ 1..=7) = self.tier {
            let tier_rect = relative(rect, 0.357, -0.015, 0.286, 0.245);
            if !paint_layer(TIERS[usize::from(tier - 1)], tier_rect) {
                marker(painter, tier_rect.center(), &tier.to_string(), width);
            }
        }
        if self.minion.attack != Some(0) || self.minion.health != Some(0) {
            let attack = stat(self.minion.attack, width);
            let health = stat(self.minion.health, width);
            let font_size = width
                * match attack.len().max(health.len()) {
                    0..=2 => 0.225,
                    3 => 0.19,
                    4 => 0.16,
                    _ => 0.135,
                };
            number(painter, point(0.31, 0.69), &attack, font_size);
            number(painter, point(0.72, 0.69), &health, font_size);
        }

        response.on_hover_ui(|ui| {
            ui.strong(if golden {
                format!("{} (golden)", self.name)
            } else {
                self.name.into()
            });
            ui.label(format!(
                "Attack {} · Health {}",
                self.minion
                    .attack
                    .map_or_else(|| "?".into(), |value| value.to_string()),
                self.minion
                    .health
                    .map_or_else(|| "?".into(), |value| value.to_string()),
            ));
            if let Some(tier) = self.tier {
                ui.label(format!("Tier {tier}"));
            }
            if !self.tribes.is_empty() {
                ui.weak(self.tribes.join(" · "));
            }
            if !self.minion.keywords.is_empty() {
                ui.weak(
                    self.minion
                        .keywords
                        .iter()
                        .map(|tag| label(tag))
                        .collect::<Vec<_>>()
                        .join(", "),
                );
            }
        });
    }
}

fn relative(rect: Rect, x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_size(
        rect.min + egui::vec2(rect.width() * x, rect.height() * y),
        egui::vec2(rect.width() * width, rect.height() * height),
    )
}

fn variant(golden: bool, normal: Layer, premium: Layer) -> Layer {
    if golden { premium } else { normal }
}

fn initials(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric())
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

fn marker(painter: &egui::Painter, position: Pos2, label: &str, width: f32) {
    painter.circle_filled(position, width * 0.085, Color32::from_rgb(39, 34, 36));
    painter.circle_stroke(
        position,
        width * 0.085,
        Stroke::new(1.0, Color32::from_rgb(184, 146, 88)),
    );
    number(painter, position, label, width * 0.13);
}

fn number(painter: &egui::Painter, position: Pos2, value: &str, size: f32) {
    let font = FontId::proportional(size);
    // Use a laid-out galley for the four outline marks and foreground.
    let galley = painter.layout_no_wrap(value.into(), font, Color32::PLACEHOLDER);
    let origin = position - galley.size() * 0.5;
    for offset in [
        egui::vec2(-1.0, -1.0),
        egui::vec2(1.0, -1.0),
        egui::vec2(-1.0, 1.0),
        egui::vec2(1.0, 1.0),
    ] {
        painter.galley(origin + offset, galley.clone(), Color32::BLACK);
    }
    painter.galley(origin, galley, Color32::from_rgb(251, 246, 232));
}

fn stat(value: Option<i32>, width: f32) -> String {
    let Some(value) = value else {
        return "?".into();
    };
    if value.unsigned_abs() < 1000 {
        return value.to_string();
    }
    let thousands = value as f64 / 1000.0;
    if width >= 60.0 && value.unsigned_abs() < 10_000 {
        let text = format!("{thousands:.1}");
        return format!("{}k", text.strip_suffix(".0").unwrap_or(&text));
    }
    format!("{:.0}k", thousands.round())
}

fn label(tag: &str) -> String {
    if tag == "BACON_RALLY" {
        return "Rally".into();
    }
    let mut label = String::new();
    for word in tag.split('_').filter(|s| !s.is_empty()) {
        if !label.is_empty() {
            label.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            label.extend(first.to_uppercase());
            label.extend(chars.flat_map(char::to_lowercase));
        }
    }
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_stats_for_available_space() {
        assert_eq!(stat(Some(0), 40.0), "0");
        assert_eq!(stat(None, 40.0), "?");
        assert_eq!(stat(Some(1500), 72.0), "1.5k");
        assert_eq!(stat(Some(1500), 40.0), "2k");
        assert_eq!(stat(Some(13_290), 72.0), "13k");
    }
}
