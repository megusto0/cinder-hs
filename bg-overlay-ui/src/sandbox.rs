use bg_card_db::Card;
use bg_sim_core::{
    Avenge, AvengeEffect, BloodGem, Deathrattle, DuoScenario, DuoTeam, DuoWarband, EternalKnight,
    Keyword, Minion, RallyEffect, Scenario, Settings, Simulation, StartOfCombat, Warband,
};
use bg_state_engine::{Combat, DamageCap, Fighter};
use eframe::egui;
use std::{
    num::NonZeroU8,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

const KEYWORDS: [(Keyword, &str); 9] = [
    (Keyword::Taunt, "Taunt"),
    (Keyword::DivineShield, "Divine Shield"),
    (Keyword::Reborn, "Reborn"),
    (Keyword::Venomous, "Venomous"),
    (Keyword::Poisonous, "Poisonous"),
    (Keyword::Windfury, "Windfury"),
    (Keyword::Stealth, "Stealth"),
    (Keyword::Resilient, "Resilient"),
    (Keyword::Cleave, "Cleave"),
    (Keyword::ImmuneWhileAttacking, "Immune while attacking"),
];

struct EditableMinion {
    name: String,
    stats: Minion,
    tier: Option<u8>,
}

#[derive(Default)]
struct Board {
    tavern_tier: u8,
    blood_gem: BloodGem,
    undead_attack_bonus: u32,
    minions: Vec<EditableMinion>,
}

impl From<DuoWarband> for Board {
    fn from(board: DuoWarband) -> Self {
        Self {
            tavern_tier: board.tavern_tier,
            blood_gem: board.blood_gem,
            undead_attack_bonus: board.undead_attack_bonus,
            minions: board
                .minions
                .into_iter()
                .map(|stats| EditableMinion {
                    name: String::new(),
                    tier: Some(stats.tier),
                    stats,
                })
                .collect(),
        }
    }
}

impl Board {
    fn inputs(&self) -> DuoWarband {
        DuoWarband {
            tavern_tier: self.tavern_tier,
            blood_gem: self.blood_gem,
            undead_attack_bonus: self.undead_attack_bonus,
            minions: self
                .minions
                .iter()
                .map(|unit| Minion {
                    tier: unit.tier.unwrap_or_default(),
                    ..unit.stats.clone()
                })
                .collect(),
        }
    }
}

#[derive(Default)]
struct Team {
    health: u16,
    boards: [Board; 2],
}

impl From<DuoTeam> for Team {
    fn from(team: DuoTeam) -> Self {
        Self {
            health: team.effective_health,
            boards: team.warbands.map(Board::from),
        }
    }
}

#[derive(Clone, Copy)]
struct DraggedMinion {
    board: usize,
    row: usize,
}

pub struct Sandbox {
    teams: [Team; 2],
    duos: bool,
    cap: Option<u8>,
    source: String,
    baseline: Option<Simulation>,
    result: Option<Simulation>,
    running: Option<Receiver<Result<Simulation, String>>>,
    issue: Option<String>,
}

impl Default for Sandbox {
    fn default() -> Self {
        let mut result = Self {
            teams: Default::default(),
            duos: false,
            cap: None,
            source: String::new(),
            baseline: None,
            result: None,
            running: None,
            issue: None,
        };
        result.sample(false);
        result
    }
}

impl Sandbox {
    fn sample(&mut self, duos: bool) {
        if duos {
            let sample: DuoScenario =
                serde_json::from_str(include_str!("../../examples/duos-showdown.json"))
                    .expect("bundled Duos scenario");
            self.teams = [sample.friendly.into(), sample.opponent.into()];
            self.cap = sample.damage_cap;
        } else {
            let sample: Scenario =
                serde_json::from_str(include_str!("../../examples/coin-flip.json"))
                    .expect("bundled Solo scenario");
            self.teams = [sample.friendly, sample.opponent].map(|board| Team {
                health: board.hero_health,
                boards: [
                    DuoWarband {
                        tavern_tier: board.tavern_tier,
                        blood_gem: board.blood_gem,
                        undead_attack_bonus: board.undead_attack_bonus,
                        minions: board.minions,
                    }
                    .into(),
                    Board::default(),
                ],
            });
            self.cap = sample.damage_cap;
        }
        self.duos = duos;
        self.source = if duos {
            "Duos example".into()
        } else {
            "Solo example".into()
        };
        self.reset_comparison();
    }

    fn reset_comparison(&mut self) {
        self.baseline = None;
        self.result = None;
        self.running = None;
        self.issue = None;
    }

    pub fn open_recorded(&mut self, combat: &Combat, cards: &[Card]) -> Result<(), String> {
        let friendly = observed_board(&combat.friendly, cards, combat.setup.friendly)?;
        let opposing = observed_board(&combat.opposing, cards, combat.setup.opposing)?;
        self.teams = [
            (friendly, combat.setup.friendly),
            (opposing, combat.setup.opposing),
        ]
        .map(|(mut board, fighter)| {
            board.tavern_tier = fighter
                .tavern_tier
                .filter(|tier| (1..=7).contains(tier))
                .unwrap_or_default();
            Team {
                health: fighter.effective_health.unwrap_or_default(),
                boards: [board, Board::default()],
            }
        });
        self.duos = false;
        self.cap = combat.setup.damage_cap.and_then(|cap| match cap {
            DamageCap::Capped(cap) => Some(cap),
            DamageCap::Uncapped => None,
        });
        self.source = format!(
            "Recorded round {} · Solo model of the first logged attack",
            combat.round
        );
        if let Some(damage) = combat.observed_damage {
            self.source
                .push_str(&format!(" · observed damage {damage:+}"));
        }
        if combat.setup.damage_cap.is_none() {
            self.source.push_str(" · damage cap unavailable in the log");
        }
        let skipped = bg_sim_core::observed::unsupported_effects(combat, &[]);
        if !skipped.is_empty() {
            let names: Vec<_> = skipped.iter().map(|effect| effect.name.as_str()).collect();
            self.source.push_str(&format!(
                " · ⚠ {} recorded effects not simulated: {}",
                skipped.len(),
                names.join(", ")
            ));
        }
        self.reset_comparison();
        Ok(())
    }

    fn reason(&self) -> Option<&'static str> {
        let size = if self.duos { 2 } else { 1 };
        if self.teams.iter().any(|team| team.health == 0) {
            Some("Enter each side's remaining Health plus Armor.")
        } else if self.teams.iter().any(|team| {
            team.boards[..size]
                .iter()
                .any(|board| board.tavern_tier == 0)
        }) {
            Some("Enter the Tavern Tier for each warband.")
        } else if self.teams.iter().any(|team| {
            team.boards[..size]
                .iter()
                .any(|board| board.minions.iter().any(|unit| unit.tier.is_none()))
        }) {
            Some("Choose a tier for each minion with an unknown tier.")
        } else {
            None
        }
    }

    fn run(&mut self, context: egui::Context) {
        let inputs = self.teams.each_ref().map(|team| DuoTeam {
            effective_health: team.health,
            warbands: team.boards.each_ref().map(Board::inputs),
        });
        let duos = self.duos;
        let cap = self.cap;
        let (send, receive) = mpsc::channel();
        self.result = None;
        self.issue = None;
        self.running = Some(receive);
        thread::spawn(move || {
            let [friendly, opponent] = inputs;
            let result = if duos {
                bg_sim_core::simulate_duos(
                    &DuoScenario {
                        friendly,
                        opponent,
                        damage_cap: cap,
                    },
                    Settings::default(),
                )
            } else {
                let solo = |team: DuoTeam| {
                    let [board, _] = team.warbands;
                    Warband {
                        hero_health: team.effective_health,
                        tavern_tier: board.tavern_tier,
                        blood_gem: board.blood_gem,
                        undead_attack_bonus: board.undead_attack_bonus,
                        minions: board.minions,
                        ..Default::default()
                    }
                };
                bg_sim_core::simulate(
                    &Scenario {
                        friendly: solo(friendly),
                        opponent: solo(opponent),
                        damage_cap: cap,
                    },
                    Settings::default(),
                )
            };
            let _ = send.send(result.map_err(|error| error.to_string()));
            context.request_repaint();
        });
    }

    fn collect_result(&mut self) {
        let Some(receiver) = &self.running else {
            return;
        };
        match receiver.try_recv() {
            Ok(Ok(result)) => self.result = Some(result),
            Ok(Err(error)) => self.issue = Some(error),
            Err(TryRecvError::Disconnected) => {
                self.issue = Some("Simulation stopped unexpectedly.".into())
            }
            Err(TryRecvError::Empty) => return,
        }
        self.running = None;
    }

    pub fn show(&mut self, ui: &mut egui::Ui, live_game: bool) {
        self.collect_result();
        ui.heading("Combat sandbox");
        let mut edited = false;
        let running = self.running.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!running, |ui| {
                if ui.button("Load Solo example").clicked() {
                    self.sample(false);
                }
                if ui.button("Load Duos example").clicked() {
                    self.sample(true);
                }
                let mut capped = self.cap.is_some();
                if ui.checkbox(&mut capped, "Damage cap").changed() {
                    self.cap = capped.then_some(15);
                    edited = true;
                }
                if let Some(cap) = &mut self.cap {
                    edited |= ui.add(egui::DragValue::new(cap).range(1..=105)).changed();
                }
            });
        });
        ui.weak(&self.source);
        ui.weak("Estimates use the stats and effects shown. Drag minions to change their order.");
        let reason = if live_game {
            Some("The sandbox runs after the current match.")
        } else {
            self.reason()
        };
        let mut run_requested = false;
        ui.horizontal_wrapped(|ui| {
            run_requested = ui
                .add_enabled(
                    !running && reason.is_none(),
                    egui::Button::new("Run simulation"),
                )
                .clicked();
            if running {
                ui.spinner();
            }
            if ui
                .add_enabled(self.result.is_some(), egui::Button::new("Keep as baseline"))
                .clicked()
            {
                self.baseline = self.result.take();
            }
            if self.baseline.is_some() && ui.button("Clear baseline").clicked() {
                self.baseline = None;
            }
        });
        if let Some(reason) = reason {
            ui.weak(reason);
        }
        if let Some(error) = &self.issue {
            ui.label(error);
        }
        match (&self.baseline, &self.result) {
            (Some(baseline), Some(result)) => ui.columns(2, |columns| {
                show_result(&mut columns[0], "Baseline", baseline);
                show_result(&mut columns[1], "Current result", result);
            }),
            (Some(baseline), None) => show_result(ui, "Baseline", baseline),
            (None, Some(result)) => show_result(ui, "Current result", result),
            (None, None) => {}
        }
        ui.separator();
        ui.add_enabled_ui(!running, |ui| {
            ui.columns(2, |columns| {
                for (side, (column, team)) in columns.iter_mut().zip(&mut self.teams).enumerate() {
                    column.heading(if side == 0 { "Your side" } else { "Opponent" });
                    edited |= column
                        .add(
                            egui::DragValue::new(&mut team.health)
                                .range(0..=u16::MAX)
                                .prefix("Health + Armor "),
                        )
                        .changed();
                    if self.duos && column.button("Swap starting and reserve").clicked() {
                        team.boards.swap(0, 1);
                        edited = true;
                    }
                    for (index, board) in team.boards[..if self.duos { 2 } else { 1 }]
                        .iter_mut()
                        .enumerate()
                    {
                        column.separator();
                        if self.duos {
                            column.strong(if index == 0 {
                                "Starting warband"
                            } else {
                                "Reserve warband"
                            });
                        }
                        edited |= edit_board(column, board, side * 2 + index);
                    }
                }
            });
        });
        if edited {
            self.result = None;
            self.issue = None;
            ui.ctx().request_repaint();
        }
        if run_requested && self.reason().is_none() {
            self.run(ui.ctx().clone());
        }
    }
}

fn observed_board(
    observed: &[bg_state_engine::Minion],
    cards: &[Card],
    fighter: Fighter,
) -> Result<Board, String> {
    let minions = bg_sim_core::observed::board_minions(observed, cards, fighter)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|unit| EditableMinion {
            name: unit.name.into(),
            tier: unit.tier,
            stats: unit.stats,
        })
        .collect();
    Ok(Board {
        minions,
        blood_gem: fighter.blood_gem.unwrap_or_default(),
        undead_attack_bonus: fighter.undead_attack_bonus.unwrap_or_default(),
        ..Board::default()
    })
}

fn edit_board(ui: &mut egui::Ui, board: &mut Board, board_id: usize) -> bool {
    ui.push_id(board_id, |ui| {
        let mut edited = ui
            .add(
                egui::DragValue::new(&mut board.tavern_tier)
                    .range(0..=7)
                    .prefix("Tavern Tier "),
            )
            .changed();
        let len = board.minions.len();
        edited |= ui.add(egui::DragValue::new(&mut board.undead_attack_bonus)
            .prefix("Undead Attack bonus "))
            .on_hover_text("Applies to summons and Reborn. Enter current minion Attack with the bonus included.")
            .changed();
        if board.minions.iter().any(|unit| {
            matches!(
                unit.stats.rally,
                Some(RallyEffect::PlayBloodGems { .. } | RallyEffect::ImproveBloodGems { .. })
            )
        }) {
            ui.horizontal_wrapped(|ui| {
                edited |= ui
                    .add(
                        egui::DragValue::new(&mut board.blood_gem.attack)
                            .prefix("Blood Gem Attack "),
                    )
                    .changed();
                edited |= ui
                    .add(
                        egui::DragValue::new(&mut board.blood_gem.health)
                            .prefix("Blood Gem Health "),
                    )
                    .changed();
            });
        }
        let mut movement = None;
        let mut removal = None;
        for (row, unit) in board.minions.iter_mut().enumerate() {
            ui.push_id(row, |ui| {
                let (_, dropped) =
                    ui.dnd_drop_zone::<DraggedMinion, _>(egui::Frame::group(ui.style()), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let title = if unit.name.is_empty() {
                                format!("Minion {}", row + 1)
                            } else {
                                unit.name.clone()
                            };
                            ui.dnd_drag_source(
                                ui.id().with("move"),
                                DraggedMinion {
                                    board: board_id,
                                    row,
                                },
                                |ui| ui.strong(title),
                            );
                            if ui
                                .add_enabled(row > 0, egui::Button::new("↑"))
                                .on_hover_text("Move left in attack order")
                                .clicked()
                            {
                                movement = Some((row, row - 1));
                            }
                            if ui
                                .add_enabled(row + 1 < len, egui::Button::new("↓"))
                                .on_hover_text("Move right in attack order")
                                .clicked()
                            {
                                movement = Some((row, row + 1));
                            }
                            if ui.small_button("Remove").clicked() {
                                removal = Some(row);
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            edited |= ui
                                .add(
                                    egui::DragValue::new(&mut unit.stats.attack)
                                        .range(0..=i32::MAX)
                                        .prefix("Attack "),
                                )
                                .changed();
                            edited |= ui
                                .add(
                                    egui::DragValue::new(&mut unit.stats.health)
                                        .range(1..=i32::MAX)
                                        .prefix("Health "),
                                )
                                .changed();
                            egui::ComboBox::from_id_salt("minion-tier")
                                .selected_text(
                                    unit.tier.map_or_else(
                                        || "Tier ?".into(),
                                        |tier| format!("Tier {tier}"),
                                    ),
                                )
                                .show_ui(ui, |ui| {
                                    for tier in 0..=7 {
                                        edited |= ui
                                            .selectable_value(
                                                &mut unit.tier,
                                                Some(tier),
                                                tier.to_string(),
                                            )
                                            .changed();
                                    }
                                });
                            ui.menu_button("Effects", |ui| {
                                edited |= edit_effects(ui, &mut unit.stats, board.undead_attack_bonus);
                            });
                        });
                    });
                if let Some(origin) = dropped.filter(|origin| origin.board == board_id) {
                    movement = Some((origin.row, row));
                }
            });
        }
        if let Some(row) = removal {
            board.minions.remove(row);
            edited = true;
        } else if let Some((from, to)) = movement {
            edited |= move_minion(&mut board.minions, from, to);
        }
        if ui
            .add_enabled(
                board.minions.len() < bg_sim_core::MAX_BOARD_SIZE,
                egui::Button::new("Add minion"),
            )
            .clicked()
        {
            board.minions.push(EditableMinion {
                name: String::new(),
                tier: Some(1),
                stats: Minion {
                    attack: 1,
                    health: 1,
                    tier: 1,
                    ..Minion::default()
                },
            });
            edited = true;
        }
        edited
    })
    .inner
}

fn edit_keywords(ui: &mut egui::Ui, keywords: &mut Vec<Keyword>) -> bool {
    let mut edited = false;
    for (keyword, name) in KEYWORDS {
        let mut enabled = keywords.contains(&keyword);
        if ui.checkbox(&mut enabled, name).changed() {
            if enabled {
                keywords.push(keyword);
            } else {
                keywords.retain(|&value| value != keyword);
            }
            edited = true;
        }
    }
    edited
}

fn edit_tribes(ui: &mut egui::Ui, tribes: &mut Vec<bg_sim_core::Tribe>) -> bool {
    let mut edited = false;
    ui.collapsing("Minion types", |ui| {
        for (tribe, name) in bg_sim_core::Tribe::ALL {
            let mut enabled = tribes.contains(&tribe);
            if ui.checkbox(&mut enabled, name).changed() {
                if enabled {
                    tribes.push(tribe);
                } else {
                    tribes.retain(|&current| current != tribe);
                }
                edited = true;
            }
        }
    });
    edited
}

fn edit_effects(ui: &mut egui::Ui, stats: &mut Minion, undead_attack_bonus: u32) -> bool {
    let mut edited = edit_keywords(ui, &mut stats.keywords);
    edited |= edit_tribes(ui, &mut stats.tribes);
    edited |= ui
        .checkbox(&mut stats.taunt_while_shielded, "Taunt while shielded")
        .changed();
    edited |= edit_avenge(ui, &mut stats.avenge);
    edited |= edit_rally(ui, &mut stats.rally);
    edited |= edit_start_of_combat(ui, &mut stats.start_of_combat);
    let mut knight = stats.eternal_knight.is_some();
    if ui.checkbox(&mut knight, "Eternal Knight scaling").changed() {
        stats.eternal_knight = knight.then(EternalKnight::default);
        edited = true;
    }
    if let Some(knight) = &mut stats.eternal_knight {
        edited |= edit_knight(ui, knight);
    }
    if stats.keywords.contains(&Keyword::Reborn)
        || stats
            .avenge
            .is_some_and(|avenge| avenge.effect.grants_reborn())
    {
        let mut custom = stats.reborn_attack.is_some();
        if ui
            .checkbox(&mut custom, "Set attack after Reborn")
            .changed()
        {
            let undead = stats.tribes.contains(&bg_sim_core::Tribe::Undead)
                || stats.tribes.contains(&bg_sim_core::Tribe::All);
            let bonus = if undead {
                i32::try_from(undead_attack_bonus).unwrap_or(i32::MAX)
            } else {
                0
            };
            stats.reborn_attack = custom.then_some(stats.attack.saturating_sub(bonus).max(0));
            edited = true;
        }
        if let Some(attack) = &mut stats.reborn_attack {
            edited |= ui
                .add(
                    egui::DragValue::new(attack)
                        .range(0..=i32::MAX)
                        .prefix("Reborn attack "),
                )
                .changed();
        }
    }
    ui.separator();
    edited |= ui
        .add(
            egui::DragValue::new(&mut stats.deathrattle_extra_triggers)
                .prefix("Extra friendly Deathrattle triggers "),
        )
        .changed();
    let label = match stats.deathrattle.as_ref() {
        Some(effect) if effect.destroy_killer => "Deathrattle destroys the killer",
        Some(effect) if effect.count == 0 => "Deathrattle affects friendly minions or Blood Gems",
        _ => "Deathrattle summons minions",
    };
    let mut summons = stats.deathrattle.is_some();
    if ui.checkbox(&mut summons, label).changed() {
        stats.deathrattle = summons.then(Deathrattle::default);
        edited = true;
    }
    if let Some(spawn) = &mut stats.deathrattle {
        edited |= edit_summon(ui, spawn);
    }
    edited
}

fn edit_start_of_combat(ui: &mut egui::Ui, effect: &mut Option<StartOfCombat>) -> bool {
    let mut edited = false;
    let label = match effect {
        None => "No Start of Combat effect",
        Some(StartOfCombat::BuffWarband { .. }) => "Buff this warband",
        Some(StartOfCombat::AttackImmediately) => "Attack immediately",
        Some(StartOfCombat::AttackMultipleTimes { .. }) => "Attack multiple times",
        Some(StartOfCombat::DamageOtherMinions { .. }) => "Damage all other minions",
    };
    egui::ComboBox::from_id_salt("start-of-combat-effect")
        .selected_text(label)
        .show_ui(ui, |ui| {
            for (label, choice) in [
                ("None", None),
                (
                    "Buff this warband",
                    Some(StartOfCombat::BuffWarband {
                        attack: 1,
                        health: 1,
                    }),
                ),
                ("Attack immediately", Some(StartOfCombat::AttackImmediately)),
                (
                    "Attack multiple times",
                    Some(StartOfCombat::AttackMultipleTimes {
                        count: NonZeroU8::new(2).unwrap(),
                    }),
                ),
                (
                    "Damage all other minions",
                    Some(StartOfCombat::DamageOtherMinions {
                        damage: 3,
                        hits: NonZeroU8::MIN,
                    }),
                ),
            ] {
                let kind = |value: Option<StartOfCombat>| {
                    value.map(|value| std::mem::discriminant(&value))
                };
                let selected = kind(*effect) == kind(choice);
                if ui.selectable_label(selected, label).clicked() && !selected {
                    *effect = choice;
                    edited = true;
                }
            }
        });
    if let Some(StartOfCombat::BuffWarband { attack, health }) = effect {
        edited |= ui
            .add(egui::DragValue::new(attack).prefix("Attack buff "))
            .changed();
        edited |= ui
            .add(egui::DragValue::new(health).prefix("Health buff "))
            .changed();
    }
    if let Some(StartOfCombat::DamageOtherMinions { damage, hits }) = effect {
        edited |= ui
            .add(egui::DragValue::new(damage).prefix("Damage "))
            .changed();
        edited |= edit_nonzero(ui, "Hits ", hits);
    }
    if let Some(StartOfCombat::AttackMultipleTimes { count }) = effect {
        edited |= edit_nonzero(ui, "Opening attacks ", count);
    }
    edited
}

fn edit_rally(ui: &mut egui::Ui, rally: &mut Option<RallyEffect>) -> bool {
    let options = [
        ("No Rally", None),
        (
            "Remove target's Taunt and Reborn",
            Some(RallyEffect::StripTauntAndReborn),
        ),
        (
            "Gain the target's Attack",
            Some(RallyEffect::GainTargetAttack {
                multiplier: NonZeroU8::MIN,
            }),
        ),
        (
            "Damage the target and adjacent minions",
            Some(RallyEffect::DamageTargetAndNeighbors {
                both_neighbors: false,
            }),
        ),
        ("Gain Attack", Some(RallyEffect::GainAttack { attack: 2 })),
        (
            "Buff other friendly minions",
            Some(RallyEffect::BuffOtherMinions {
                attack: 4,
                health: 1,
            }),
        ),
        ("Gain Divine Shield", Some(RallyEffect::GainDivineShield)),
        (
            "Give other Murlocs Venomous",
            Some(RallyEffect::GrantMurlocsVenomous {
                count: NonZeroU8::MIN,
            }),
        ),
        (
            "Play Blood Gems",
            Some(RallyEffect::PlayBloodGems {
                count: NonZeroU8::MIN,
                other_minions: false,
            }),
        ),
        (
            "Improve Blood Gems",
            Some(RallyEffect::ImproveBloodGems {
                attack: 1,
                health: 1,
            }),
        ),
        (
            "Summon 1/1 Bats",
            Some(RallyEffect::SummonBats {
                count: NonZeroU8::MIN,
            }),
        ),
    ];
    let kind = |effect: Option<RallyEffect>| effect.map(|effect| std::mem::discriminant(&effect));
    let selected = kind(*rally);
    let label = options
        .iter()
        .find(|(_, effect)| kind(*effect) == selected)
        .unwrap()
        .0;
    let mut edited = false;
    egui::ComboBox::from_id_salt("rally-effect")
        .selected_text(label)
        .show_ui(ui, |ui| {
            for (label, effect) in options {
                let active = kind(effect) == selected;
                if ui.selectable_label(active, label).clicked() && !active {
                    *rally = effect;
                    edited = true;
                }
            }
        });
    match rally {
        Some(RallyEffect::GrantMurlocsVenomous { count }) => {
            edited |= edit_nonzero(ui, "Targets ", count);
        }
        Some(RallyEffect::GainTargetAttack { multiplier }) => {
            edited |= edit_nonzero(ui, "Attack multiplier ", multiplier);
        }
        Some(RallyEffect::DamageTargetAndNeighbors { both_neighbors }) => {
            edited |= ui.checkbox(both_neighbors, "Hit both neighbors").changed();
        }
        Some(RallyEffect::GainAttack { attack }) => {
            edited |= ui
                .add(egui::DragValue::new(attack).prefix("Attack gained "))
                .changed();
        }
        Some(
            RallyEffect::BuffOtherMinions { attack, health }
            | RallyEffect::ImproveBloodGems { attack, health },
        ) => {
            edited |= ui
                .add(egui::DragValue::new(attack).prefix("Attack buff "))
                .changed();
            edited |= ui
                .add(egui::DragValue::new(health).prefix("Health buff "))
                .changed();
        }
        Some(RallyEffect::PlayBloodGems {
            count,
            other_minions,
        }) => {
            edited |= edit_nonzero(ui, "Blood Gems ", count);
            edited |= ui
                .checkbox(other_minions, "Apply to other friendly minions")
                .changed();
        }
        Some(RallyEffect::SummonBats { count }) => {
            edited |= edit_nonzero(ui, "Bats ", count);
        }
        _ => {}
    }
    edited
}

fn edit_avenge(ui: &mut egui::Ui, avenge: &mut Option<Avenge>) -> bool {
    let mut enabled = avenge.is_some();
    let mut edited = ui.checkbox(&mut enabled, "Avenge").changed();
    if edited {
        *avenge = enabled.then_some(Avenge {
            deaths: NonZeroU8::new(3).unwrap(),
            effect: AvengeEffect::DivineShield,
        });
    }
    let Some(avenge) = avenge else { return edited };
    edited |= edit_nonzero(ui, "Friendly deaths ", &mut avenge.deaths);
    let options = [
        ("Gain Divine Shield", AvengeEffect::DivineShield),
        (
            "Gain Divine Shield and attack",
            AvengeEffect::ShieldAndAttack {
                attacks: NonZeroU8::MIN,
            },
        ),
        (
            "Summon an attacking Eternal Knight",
            AvengeEffect::SummonEternalKnight(EternalKnight::default()),
        ),
        ("Gain Reborn", AvengeEffect::Reborn),
        ("Gain Taunt and Reborn", AvengeEffect::TauntAndReborn),
        (
            "Buff this minion",
            AvengeEffect::BuffSelf {
                attack: 1,
                health: 1,
            },
        ),
        (
            "Buff adjacent minions",
            AvengeEffect::BuffAdjacent {
                attack: 1,
                health: 1,
            },
        ),
        (
            "Share this minion's attack",
            AvengeEffect::ShareAttack {
                targets: NonZeroU8::new(2).unwrap(),
                repeats: NonZeroU8::MIN,
            },
        ),
    ];
    let kind = std::mem::discriminant(&avenge.effect);
    let label = options
        .iter()
        .find(|(_, effect)| std::mem::discriminant(effect) == kind)
        .unwrap()
        .0;
    egui::ComboBox::from_id_salt("avenge-effect")
        .selected_text(label)
        .show_ui(ui, |ui| {
            for (label, effect) in options {
                let selected = std::mem::discriminant(&effect) == kind;
                if ui.selectable_label(selected, label).clicked() && !selected {
                    avenge.effect = effect;
                    edited = true;
                }
            }
        });
    match &mut avenge.effect {
        AvengeEffect::BuffSelf { attack, health }
        | AvengeEffect::BuffAdjacent { attack, health } => {
            edited |= ui
                .add(egui::DragValue::new(attack).prefix("Attack buff "))
                .changed();
            edited |= ui
                .add(egui::DragValue::new(health).prefix("Health buff "))
                .changed();
        }
        AvengeEffect::ShareAttack { targets, repeats } => {
            edited |= edit_nonzero(ui, "Targets ", targets);
            edited |= edit_nonzero(ui, "Repeats ", repeats);
        }
        AvengeEffect::ShieldAndAttack { attacks } => {
            edited |= edit_nonzero(ui, "Immediate attacks ", attacks)
        }
        AvengeEffect::SummonEternalKnight(knight) => edited |= edit_knight(ui, knight),
        _ => {}
    }
    edited
}

fn edit_knight(ui: &mut egui::Ui, knight: &mut EternalKnight) -> bool {
    let count =
        ui.add(egui::DragValue::new(&mut knight.previous_deaths).prefix("Previous Knight deaths "));
    let golden = ui.checkbox(&mut knight.golden, "Golden Knight");
    let undead = ui
        .add(egui::DragValue::new(&mut knight.undead_attack_bonus).prefix("Undead Attack bonus "));
    count.changed() || golden.changed() || undead.changed()
}

fn edit_nonzero(ui: &mut egui::Ui, label: &str, value: &mut NonZeroU8) -> bool {
    let mut count = value.get();
    let edited = ui
        .add(
            egui::DragValue::new(&mut count)
                .range(1..=u8::MAX)
                .prefix(label),
        )
        .changed();
    if edited {
        *value = NonZeroU8::new(count).unwrap();
    }
    edited
}

fn edit_summon(ui: &mut egui::Ui, spawn: &mut Deathrattle) -> bool {
    if spawn.count == 0 {
        return false;
    }
    if let Some(knight) = &mut spawn.summoned_knight {
        ui.label("Summons an Eternal Knight");
        return edit_knight(ui, knight);
    }
    let mut edited = ui
        .checkbox(&mut spawn.attack_immediately, "Summons attack immediately")
        .changed();
    for (name, value, min) in [
        ("Summon attack ", &mut spawn.attack, 0),
        ("Summon health ", &mut spawn.health, 1),
    ] {
        edited |= ui
            .add(
                egui::DragValue::new(value)
                    .range(min..=i32::MAX)
                    .prefix(name),
            )
            .changed();
    }
    edited |= ui
        .add(
            egui::DragValue::new(&mut spawn.tier)
                .range(0..=7)
                .prefix("Summon tier "),
        )
        .changed();
    edited |= ui
        .add(
            egui::DragValue::new(&mut spawn.count)
                .range(1..=bg_sim_core::MAX_BOARD_SIZE as u8)
                .prefix("Summon count "),
        )
        .changed();
    edited |= ui
        .add(
            egui::DragValue::new(&mut spawn.friendly_attack_buff)
                .range(0..=i32::MAX)
                .prefix("Friendly attack buff "),
        )
        .changed();
    egui::CollapsingHeader::new("Summon keywords").show(ui, |ui| {
        edited |= edit_keywords(ui, &mut spawn.keywords);
        edited |= edit_tribes(ui, &mut spawn.tribes);
    });
    let mut chained = spawn.summoned_deathrattle.is_some();
    if ui
        .checkbox(&mut chained, "Give summons a Deathrattle")
        .changed()
    {
        spawn.summoned_deathrattle = chained.then(|| Box::new(Deathrattle::default()));
        edited = true;
    }
    if let Some(child) = &mut spawn.summoned_deathrattle {
        egui::CollapsingHeader::new("Summoned minion’s Deathrattle")
            .show(ui, |ui| edited |= edit_summon(ui, child));
    }
    edited
}

fn move_minion<T>(minions: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from == to || from >= minions.len() || to >= minions.len() {
        return false;
    }
    let minion = minions.remove(from);
    minions.insert(to, minion);
    true
}

fn show_result(ui: &mut egui::Ui, heading: &str, result: &Simulation) {
    ui.group(|ui| {
        ui.strong(heading);
        if result.completed == 0 {
            ui.label("All trials were indeterminate.");
            return;
        }
        let percentage = |count| 100.0 * f64::from(count) / f64::from(result.completed);
        ui.label(format!(
            "Win {:.1}% · Tie {:.1}% · Loss {:.1}%",
            percentage(result.wins),
            percentage(result.ties),
            percentage(result.losses)
        ));
        ui.label(format!(
            "Lethal {:.1}% · Your side eliminated {:.1}%",
            percentage(result.lethal),
            percentage(result.death)
        ));
        if let Some(mean) = result.damage.mean {
            ui.label(format!("Average signed damage {mean:+.1}"));
        }
        ui.weak(if result.exact {
            "Deterministic outcome".into()
        } else {
            format!(
                "{} completed trials · {} indeterminate · {:.2} ms",
                result.completed, result.indeterminate, result.elapsed_ms
            )
        });
        egui::CollapsingHeader::new("Damage distribution")
            .id_salt(heading)
            .show(ui, |ui| {
                for bin in &result.damage.distribution {
                    ui.horizontal(|ui| {
                        ui.monospace(format!("{:+4}", bin.damage));
                        ui.add(
                            egui::ProgressBar::new(bin.trials as f32 / result.completed as f32)
                                .desired_width(ui.available_width().min(190.0))
                                .text(format!("{:.1}%", percentage(bin.trials))),
                        );
                    });
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn sandbox_runs_both_bundled_scenarios() {
        let mut sandbox = Sandbox::default();
        for duos in [false, true] {
            sandbox.sample(duos);
            let context = egui::Context::default();
            let frame = |sandbox: &mut Sandbox, events| {
                context.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(860.0, 670.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |context| {
                        egui::CentralPanel::default().show(context, |ui| sandbox.show(ui, false));
                    },
                )
            };
            let initial = frame(&mut sandbox, Vec::new());
            let pos = initial
                .shapes
                .iter()
                .find_map(|entry| {
                    if let egui::Shape::Text(text) = &entry.shape
                        && text.galley.text() == "Run simulation"
                    {
                        Some(entry.shape.visual_bounding_rect().center())
                    } else {
                        None
                    }
                })
                .expect("the Run simulation button is visible");
            for pressed in [true, false] {
                let _ = frame(
                    &mut sandbox,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            let result = sandbox
                .running
                .take()
                .expect("the Run simulation button started a worker")
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .unwrap();
            assert_eq!(result.completed, Settings::default().iterations);
            assert!(result.wins > 0 && result.ties > 0 && result.losses > 0);
            assert_eq!(result.indeterminate, 0);
        }
    }

    #[test]
    fn importing_a_recorded_board_keeps_attack_order_and_requires_missing_inputs() {
        let observed = |position, attack| bg_state_engine::Minion {
            position,
            attack: Some(attack),
            health: Some(5),
            card_id: None,
            entity_id: u32::from(position),
            keywords: vec!["TAUNT".into()],
            golden: None,
            tavern_tier: None,
            enchantments: Vec::new(),
        };
        let fight = Combat {
            round: 3,
            clock: String::new(),
            observed_opponent_hero: None,
            expected_opponent_seat: None,
            observed_opponent_seat: None,
            observed_ghost: None,
            friendly: vec![observed(2, 8), observed(5, 3)],
            opposing: vec![observed(1, 6)],
            setup: Default::default(),
            observed_damage: None,
            snapshot: None,
            start: None,
            combat_resolved: false,
            lookahead_revision: 0,
        };
        let mut sandbox = Sandbox::default();
        sandbox.open_recorded(&fight, &[]).unwrap();
        assert!(!sandbox.duos);
        assert!(sandbox.reason().is_some());
        assert_eq!(sandbox.teams[0].boards[0].minions[0].stats.attack, 8);
        assert_eq!(sandbox.teams[0].boards[0].minions[1].stats.attack, 3);
        for team in &mut sandbox.teams {
            team.health = 10;
            team.boards[0].tavern_tier = 2;
            for minion in &mut team.boards[0].minions {
                minion.tier = Some(2);
            }
        }
        assert!(sandbox.reason().is_none());
        let units = &mut sandbox.teams[0].boards[0].minions;
        assert!(move_minion(units, 0, 1));
        assert_eq!(units[0].stats.attack, 3);
        assert!(units[0].stats.keywords.contains(&Keyword::Taunt));
    }
}
