use bg_state_engine::{
    CombatSide, CurrencyKind, DecisionKind, DecisionOption, MatchDecision, MatchModifier, Minion,
    ModifierKind,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GameMode {
    Solo,
    Duos,
}

impl GameMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Solo => "Solo",
            Self::Duos => "Duos",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tribe {
    Dragons,
    Elementals,
    Mechs,
    Murlocs,
    Pirates,
    Undead,
    Beasts,
    Demons,
    Naga,
    Quilboar,
}

impl Tribe {
    pub const ALL: [Self; 10] = [
        Self::Dragons,
        Self::Elementals,
        Self::Mechs,
        Self::Murlocs,
        Self::Pirates,
        Self::Undead,
        Self::Beasts,
        Self::Demons,
        Self::Naga,
        Self::Quilboar,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dragons => "Dragons",
            Self::Elementals => "Elementals",
            Self::Mechs => "Mechs",
            Self::Murlocs => "Murlocs",
            Self::Pirates => "Pirates",
            Self::Undead => "Undead",
            Self::Beasts => "Beasts",
            Self::Demons => "Demons",
            Self::Naga => "Naga",
            Self::Quilboar => "Quilboar",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Dragons => 0,
            Self::Elementals => 1,
            Self::Mechs => 2,
            Self::Murlocs => 3,
            Self::Pirates => 4,
            Self::Undead => 5,
            Self::Beasts => 6,
            Self::Demons => 7,
            Self::Naga => 8,
            Self::Quilboar => 9,
        }
    }
}

pub struct CardMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub tier: u8,
    pub tribe_label: Option<&'static str>,
    pub rules: &'static str,
    pub golden_rules: &'static str,
}

pub const CARD_CATALOG: &[CardMeta] = &[
    // Dragons
    CardMeta {
        id: "BG27_017",
        name: "Obsidian Ravager",
        tier: 7,
        tribe_label: Some("Dragon"),
        rules: "Rally: Deal damage equal to this minion's Attack to the target and an adjacent minion.",
        golden_rules: "Rally: Deal damage equal to this minion's Attack to the target and adjacent minions.",
    },
    CardMeta {
        id: "BG33_240",
        name: "Charmwing",
        tier: 6,
        tribe_label: Some("Dragon"),
        rules: "Rally: Give 2 friendly Dragons this minion's maximum Health (except Charmwing).",
        golden_rules: "Rally: Give 4 friendly Dragons this minion's maximum Health (except Charmwing).",
    },
    CardMeta {
        id: "BG32_822",
        name: "Fire-forged Evoker",
        tier: 6,
        tribe_label: Some("Dragon"),
        rules: "Start of Combat: Give your Dragons +2/+2. Improves permanently after you cast a Tavern spell.",
        golden_rules: "Start of Combat: Give your Dragons +4/+4. Improves permanently after you cast a Tavern spell.",
    },
    CardMeta {
        id: "BG29_815",
        name: "Nightbane, Ignited",
        tier: 6,
        tribe_label: Some("Undead / Dragon"),
        rules: "Taunt. Deathrattle: Give 2 different friendly minions this minion's Attack.",
        golden_rules: "Taunt. Deathrattle: Give 2 different friendly minions this minion's Attack twice.",
    },
    CardMeta {
        id: "BG29_813",
        name: "Persistent Poet",
        tier: 4,
        tribe_label: Some("Dragon"),
        rules: "Divine Shield. Adjacent Dragons permanently keep your enchantments from combat.",
        golden_rules: "Divine Shield. Adjacent Dragons permanently keep double your enchantments from combat.",
    },
    CardMeta {
        id: "BG21_015",
        name: "Tarecgosa",
        tier: 2,
        tribe_label: Some("Dragon"),
        rules: "This permanently keeps your enchantments from combat.",
        golden_rules: "This permanently keeps double your enchantments from combat.",
    },
    CardMeta {
        id: "BG24_500",
        name: "Amber Guardian",
        tier: 3,
        tribe_label: Some("Dragon"),
        rules: "Start of Combat: Give another friendly Dragon +2/+2 and Divine Shield.",
        golden_rules: "Start of Combat: Give 2 other friendly Dragons +4/+4 and Divine Shield.",
    },
    // Elementals
    CardMeta {
        id: "BG34_950",
        name: "Stone Age Slab",
        tier: 7,
        tribe_label: Some("Elemental"),
        rules: "After you buy a minion, give it +20/+20 and double its stats. (Once per turn.)",
        golden_rules: "After you buy a minion, give it +40/+40 and triple its stats. (Once per turn.)",
    },
    CardMeta {
        id: "BG31_810",
        name: "Ultraviolet Ascendant",
        tier: 6,
        tribe_label: Some("Elemental"),
        rules: "Start of Combat: Give your other Elementals +4/+4. (Improves after you play an Elemental!)",
        golden_rules: "Start of Combat: Give your other Elementals +8/+8. (Improves after you play an Elemental!)",
    },
    CardMeta {
        id: "BG26_175",
        name: "Elemental of Surprise",
        tier: 6,
        tribe_label: Some("Elemental"),
        rules: "Divine Shield. This minion can triple with any Elemental.",
        golden_rules: "Divine Shield.",
    },
    CardMeta {
        id: "BG31_812",
        name: "Ichoron the Protector",
        tier: 4,
        tribe_label: Some("Elemental"),
        rules: "Divine Shield. Whenever you play an Elemental, give it Divine Shield until next turn.",
        golden_rules: "Divine Shield. Whenever you play an Elemental, give it Divine Shield.",
    },
    CardMeta {
        id: "BG34_858",
        name: "Air Revenant",
        tier: 5,
        tribe_label: Some("Elemental"),
        rules: "Windfury. Start of Combat: Gain Divine Shield and +10/+10 for each Elemental you played last turn.",
        golden_rules: "Windfury. Start of Combat: Gain Divine Shield and +20/+20 for each Elemental you played last turn.",
    },
    // Mechs
    CardMeta {
        id: "BG26_149",
        name: "Polarizing Beatboxer",
        tier: 7,
        tribe_label: Some("Mech"),
        rules: "Whenever you Magnetize to a different minion, it also Magnetizes to this.",
        golden_rules: "Whenever you Magnetize to a different minion, it Magnetizes to this twice.",
    },
    CardMeta {
        id: "BG31_171",
        name: "Moonsteel Juggernaut",
        tier: 6,
        tribe_label: Some("Mech"),
        rules: "At the end of your turn, get two 6/6 Magnetic Satellites and improve this.",
        golden_rules: "At the end of your turn, get four 6/6 Magnetic Satellites and improve this.",
    },
    CardMeta {
        id: "BG31_176",
        name: "Dr. Boom's Monster",
        tier: 6,
        tribe_label: Some("Mech"),
        rules: "Magnetic. Has +2/+2 for each time you've Magnetized this game (wherever this is).",
        golden_rules: "Magnetic. Has +4/+4 for each time you've Magnetized this game (wherever this is).",
    },
    CardMeta {
        id: "BG34_175",
        name: "Junk Jouster",
        tier: 6,
        tribe_label: Some("Mech"),
        rules: "After you Magnetize a minion, give your minions +5/+5.",
        golden_rules: "After you Magnetize a minion, give your minions +10/+10.",
    },
    CardMeta {
        id: "BG33_371",
        name: "P-0UL-TR-0N",
        tier: 6,
        tribe_label: Some("Mech / Beast"),
        rules: "Avenge (5): Gain Divine Shield and attack immediately.",
        golden_rules: "Avenge (5): Gain Divine Shield and attack immediately twice.",
    },
    CardMeta {
        id: "BG33_809",
        name: "Divine Sparkbot",
        tier: 5,
        tribe_label: Some("Mech"),
        rules: "Taunt, Divine Shield. Deathrattle: Get a Sanctify.",
        golden_rules: "Taunt, Divine Shield. Deathrattle: Get 2 Sanctifies.",
    },
    CardMeta {
        id: "BG31_175",
        name: "Holo Rover",
        tier: 5,
        tribe_label: Some("Mech"),
        rules: "Divine Shield. Whenever this attacks, get a random Magnetic Mech.",
        golden_rules: "Divine Shield. Whenever this attacks, get 2 random Magnetic Mechs.",
    },
    // Murlocs
    CardMeta {
        id: "BG27_513",
        name: "Tide Oracle Morgl",
        tier: 7,
        tribe_label: Some("Murloc"),
        rules: "Poisonous. When this attacks and kills a minion, give its maximum stats to a minion in your hand.",
        golden_rules: "Poisonous. When this attacks and kills a minion, give double its maximum stats to a minion in your hand.",
    },
    CardMeta {
        id: "BG34_145",
        name: "Futurefin",
        tier: 7,
        tribe_label: Some("Murloc"),
        rules: "At the end of your turn, give this minion's stats to the left-most minion in your hand.",
        golden_rules: "At the end of your turn, give double this minion's stats to the left-most minion in your hand.",
    },
    CardMeta {
        id: "BG26_354",
        name: "Choral Mrrrglr",
        tier: 6,
        tribe_label: Some("Murloc"),
        rules: "Start of Combat: Gain the stats of all the minions in your hand.",
        golden_rules: "Start of Combat: Gain double the stats of all the minions in your hand.",
    },
    CardMeta {
        id: "BG33_891",
        name: "Magicfin Mycologist",
        tier: 6,
        tribe_label: Some("Murloc"),
        rules: "Once per turn, after you buy a Tavern spell, get a 1/1 Murloc and teach it that spell.",
        golden_rules: "Twice per turn, after you buy a Tavern spell, get a 1/1 Murloc and teach it that spell.",
    },
    CardMeta {
        id: "BG33_893",
        name: "Primitive Painter",
        tier: 6,
        tribe_label: Some("Murloc"),
        rules: "After you play a card from Tier 3 or below, give your Murlocs +3/+3.",
        golden_rules: "After you play a card from Tier 3 or below, give your Murlocs +6/+6.",
    },
    CardMeta {
        id: "BG26_137",
        name: "Bream Counter",
        tier: 4,
        tribe_label: Some("Murloc"),
        rules: "While this is in your hand, after you play a Murloc, gain +4/+4.",
        golden_rules: "While this is in your hand, after you play a Murloc, gain +8/+8.",
    },
    // Pirates
    CardMeta {
        id: "BG31_820",
        name: "Spacefarer",
        tier: 6,
        tribe_label: Some("Pirate"),
        rules: "Whenever another friendly Pirate gains Attack, gain +2 Health.",
        golden_rules: "Whenever another friendly Pirate gains Attack, gain +4 Health.",
    },
    CardMeta {
        id: "BG34_765",
        name: "Dead Sea Ravager",
        tier: 6,
        tribe_label: Some("Pirate / Undead"),
        rules: "Rally: Give 4 other friendly minions this minion's Attack.",
        golden_rules: "Rally: Give 4 other friendly minions double this minion's Attack.",
    },
    CardMeta {
        id: "BG32_234",
        name: "Dastardly Drust",
        tier: 6,
        tribe_label: Some("Pirate"),
        rules: "Whenever you get a Pirate, give your minions +2/+2. Give Golden ones +6/+6 instead.",
        golden_rules: "Whenever you get a Pirate, give your minions +4/+4. Give Golden ones +12/+12 instead.",
    },
    CardMeta {
        id: "BG33_828",
        name: "Ship Master Eudora",
        tier: 5,
        tribe_label: Some("Pirate"),
        rules: "Deathrattle: Give your minions +8/+8. Golden ones keep it permanently.",
        golden_rules: "Deathrattle: Give your minions +16/+16. Golden ones keep it permanently.",
    },
    CardMeta {
        id: "BG26_817",
        name: "Blade Collector",
        tier: 4,
        tribe_label: Some("Pirate"),
        rules: "Also damages the minions next to whomever this attacks.",
        golden_rules: "Also damages the minions next to whomever this attacks.",
    },
    CardMeta {
        id: "BG33_823",
        name: "Sky Admiral Rogers",
        tier: 6,
        tribe_label: Some("Pirate"),
        rules: "After you spend 9 Gold, get a random Bounty.",
        golden_rules: "After you spend 9 Gold, get 2 random Bounties.",
    },
    // Undead
    CardMeta {
        id: "BG31_999",
        name: "Stitched Salvager",
        tier: 7,
        tribe_label: Some("Undead"),
        rules: "Start of Combat: Destroy the minion to the left. Deathrattle: Summon an exact copy of it.",
        golden_rules: "Start of Combat: Destroy the minion to the left. Deathrattle: Summon 2 exact copies of it.",
    },
    CardMeta {
        id: "BG34_692",
        name: "Forsaken Weaver",
        tier: 6,
        tribe_label: Some("Undead"),
        rules: "After you cast a Tavern spell, your Undead have +3 Attack this game (wherever they are).",
        golden_rules: "After you cast a Tavern spell, your Undead have +6 Attack this game (wherever they are).",
    },
    CardMeta {
        id: "BG31_835",
        name: "Deathly Striker",
        tier: 6,
        tribe_label: Some("Undead"),
        rules: "Avenge (4): Get a random Undead. Deathrattle: Summon it from your hand for this combat only.",
        golden_rules: "Avenge (4): Get 2 random Undead. Deathrattle: Summon them from your hand for this combat only.",
    },
    CardMeta {
        id: "BG25_009",
        name: "Eternal Summoner",
        tier: 6,
        tribe_label: Some("Undead"),
        rules: "Reborn. Deathrattle: Summon 1 Eternal Knight.",
        golden_rules: "Reborn. Deathrattle: Summon 2 Eternal Knights.",
    },
    CardMeta {
        id: "BG25_008",
        name: "Eternal Knight",
        tier: 2,
        tribe_label: Some("Undead"),
        rules: "Has +2/+1 for each friendly Eternal Knight that died this game (wherever this is).",
        golden_rules: "Has +4/+2 for each friendly Eternal Knight that died this game (wherever this is).",
    },
    CardMeta {
        id: "BG34_403",
        name: "Eternal Tycoon",
        tier: 5,
        tribe_label: Some("Undead"),
        rules: "Avenge (5): Summon an Eternal Knight. It attacks immediately.",
        golden_rules: "Avenge (5): Summon 2 Eternal Knights. They attack immediately.",
    },
    // Beasts
    CardMeta {
        id: "BG34_322",
        name: "Stalwart Kodo",
        tier: 7,
        tribe_label: Some("Beast"),
        rules: "After you summon a different minion in combat, give it double this minion's maximum stats. (3 times.)",
        golden_rules: "After you summon a different minion in combat, give it triple this minion's maximum stats. (3 times.)",
    },
    CardMeta {
        id: "BG32_204",
        name: "Silky Shimmermoth",
        tier: 6,
        tribe_label: Some("Beast"),
        rules: "Whenever this takes damage, your Beetles have +2/+2 this game. Deathrattle: Summon a 2/2 Beetle.",
        golden_rules: "Whenever this takes damage, your Beetles have +4/+4 this game. Deathrattle: Summon two 2/2 Beetles.",
    },
    CardMeta {
        id: "BG34_321",
        name: "Rabid Panther",
        tier: 6,
        tribe_label: Some("Beast"),
        rules: "After you play a Beast, give your Beasts +3/+3 and deal 1 damage to them.",
        golden_rules: "After you play a Beast, give your Beasts +6/+6 and deal 1 damage to them.",
    },
    CardMeta {
        id: "BG31_809",
        name: "Turquoise Skitterer",
        tier: 5,
        tribe_label: Some("Beast"),
        rules: "Deathrattle: Your Beetles have +2/+2 this game. Summon a 2/2 Beetle.",
        golden_rules: "Deathrattle: Your Beetles have +4/+4 this game. Summon two 2/2 Beetles.",
    },
    CardMeta {
        id: "BG24_005",
        name: "Sinrunner Blanchy",
        tier: 5,
        tribe_label: Some("Beast / Undead"),
        rules: "Reborn. This is Reborn with full Health and enchantments.",
        golden_rules: "Reborn. This is Reborn with full Health and enchantments.",
    },
    // Demons
    CardMeta {
        id: "BG27_016",
        name: "Champion of Sargeras",
        tier: 7,
        tribe_label: Some("Demon"),
        rules: "Battlecry and Deathrattle: Give minions in the Tavern +12/+12 this game.",
        golden_rules: "Battlecry and Deathrattle: Give minions in the Tavern +24/+24 this game.",
    },
    CardMeta {
        id: "BG33_154",
        name: "Lord of the Ruins",
        tier: 6,
        tribe_label: Some("Demon"),
        rules: "After a friendly Demon deals damage, give friendly minions other than it +2/+1.",
        golden_rules: "After a friendly Demon deals damage, give friendly minions other than it +4/+2.",
    },
    CardMeta {
        id: "BG31_871",
        name: "Batty Terrorguard",
        tier: 6,
        tribe_label: Some("Demon"),
        rules: "After you cast a Tavern spell, another friendly Demon consumes a minion in the Tavern to gain its stats.",
        golden_rules: "After you cast a Tavern spell, 2 other friendly Demons consume minions in the Tavern.",
    },
    CardMeta {
        id: "BG21_005",
        name: "Famished Felbat",
        tier: 5,
        tribe_label: Some("Demon"),
        rules: "At the end of your turn, each friendly Demon consumes a minion in the Tavern to gain its stats.",
        golden_rules: "At the end of your turn, each friendly Demon consumes 2 minions in the Tavern to gain their stats.",
    },
    CardMeta {
        id: "BG33_156",
        name: "Silent Enforcer",
        tier: 4,
        tribe_label: Some("Demon"),
        rules: "Taunt. Deathrattle: Deal 4 damage to all minions (except friendly Demons).",
        golden_rules: "Taunt. Deathrattle: Deal 8 damage to all minions (except friendly Demons).",
    },
    // Naga
    CardMeta {
        id: "BG27_514",
        name: "Sea Witch Zar'jira",
        tier: 7,
        tribe_label: Some("Naga"),
        rules: "Spellcraft: Choose a different minion in the Tavern to get a copy of.",
        golden_rules: "Spellcraft: Choose a different minion in the Tavern to get 2 copies of.",
    },
    CardMeta {
        id: "BG34_926",
        name: "Ruthless Queensguard",
        tier: 6,
        tribe_label: Some("Naga"),
        rules: "Battlecry, Deathrattle, and Rally: Cast Queen's Command.",
        golden_rules: "Battlecry, Deathrattle, and Rally: Cast Queen's Command twice.",
    },
    CardMeta {
        id: "BG33_920",
        name: "Wrathscale Rogue",
        tier: 6,
        tribe_label: Some("Naga"),
        rules: "After another friendly Naga gains Health, give it that much Attack.",
        golden_rules: "After another friendly Naga gains Health, give it double that much Attack.",
    },
    CardMeta {
        id: "BG31_035",
        name: "Groundbreaker",
        tier: 6,
        tribe_label: Some("Naga"),
        rules: "After you play a Naga, gain +1/+1. (Improved by every 3 spells you've cast this game!)",
        golden_rules: "After you play a Naga, gain +2/+2. (Improved by every 3 spells you've cast this game!)",
    },
    CardMeta {
        id: "BG23_013",
        name: "Tidemistress Athissa",
        tier: 6,
        tribe_label: Some("Naga"),
        rules: "Whenever you cast a spell, give all your Naga +1/+1 permanently.",
        golden_rules: "Whenever you cast a spell, give all your Naga +2/+2 permanently.",
    },
    CardMeta {
        id: "BG26_505",
        name: "Zesty Shaker",
        tier: 4,
        tribe_label: Some("Naga"),
        rules: "Once per turn, when you cast a Spellcraft spell on this, get a new copy of it.",
        golden_rules: "Once per turn, when you cast a Spellcraft spell on this, get 2 new copies of it.",
    },
    // Quilboar
    CardMeta {
        id: "BG26_157",
        name: "Bristlebach",
        tier: 6,
        tribe_label: Some("Quilboar"),
        rules: "Avenge (2): This plays 2 Blood Gems on all your Quilboar.",
        golden_rules: "Avenge (2): This plays 4 Blood Gems on all your Quilboar.",
    },
    CardMeta {
        id: "BG23_017",
        name: "Sanguine Champion",
        tier: 7,
        tribe_label: Some("Quilboar"),
        rules: "Battlecry and Deathrattle: Your Blood Gems give an extra +2/+1 this game.",
        golden_rules: "Battlecry and Deathrattle: Your Blood Gems give an extra +4/+2 this game.",
    },
    CardMeta {
        id: "BG26_867",
        name: "Three Lil' Quilboar",
        tier: 5,
        tribe_label: Some("Quilboar"),
        rules: "Deathrattle: This plays 3 Blood Gems on all your Quilboar.",
        golden_rules: "Deathrattle: This plays 6 Blood Gems on all your Quilboar.",
    },
    CardMeta {
        id: "BG28_583",
        name: "Geomagus Roogug",
        tier: 4,
        tribe_label: Some("Quilboar"),
        rules: "Divine Shield. Whenever a Blood Gem is played on this, play a Blood Gem on a different friendly minion.",
        golden_rules: "Divine Shield. Whenever a Blood Gem is played on this, play 2 Blood Gems on a different friendly minion.",
    },
    CardMeta {
        id: "BG25_155",
        name: "Gem Smuggler",
        tier: 5,
        tribe_label: Some("Quilboar"),
        rules: "Battlecry: This plays 2 Blood Gems on all your other minions.",
        golden_rules: "Battlecry: This plays 4 Blood Gems on all your other minions.",
    },
    // Neutral / Tech / All
    CardMeta {
        id: "BG23_318",
        name: "Leeroy the Reckless",
        tier: 5,
        tribe_label: None,
        rules: "Deathrattle: Destroy the minion that killed this.",
        golden_rules: "Deathrattle: Destroy the minion that killed this.",
    },
    CardMeta {
        id: "BG25_354",
        name: "Titus Rivendare",
        tier: 5,
        tribe_label: None,
        rules: "Your Deathrattles trigger an extra time.",
        golden_rules: "Your Deathrattles trigger 2 extra times.",
    },
    CardMeta {
        id: "BG26_ICC_901",
        name: "Drakkari Enchanter",
        tier: 5,
        tribe_label: None,
        rules: "Your end of turn effects trigger twice.",
        golden_rules: "Your end of turn effects trigger three times.",
    },
    CardMeta {
        id: "BG34_320",
        name: "The Last One Standing",
        tier: 7,
        tribe_label: Some("All"),
        rules: "Rally: Give a friendly minion of each type +10/+10 permanently and improve this.",
        golden_rules: "Rally: Give a friendly minion of each type +20/+20 permanently and improve this.",
    },
    CardMeta {
        id: "BG30_102",
        name: "One-Amalgam Tour Group",
        tier: 6,
        tribe_label: Some("All"),
        rules: "Whenever you play a card, give friendly minions of its Tier or lower +2/+1.",
        golden_rules: "Whenever you play a card, give friendly minions of its Tier or lower +4/+2.",
    },
];

pub fn card_meta(id: &str) -> Option<&'static CardMeta> {
    let base = id.strip_suffix("_G").unwrap_or(id);
    CARD_CATALOG.iter().find(|c| c.id == id || c.id == base)
}

#[allow(dead_code)]
pub struct ModifierMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub kind: ModifierKind,
    pub default_cost: u8,
    pub rules: &'static str,
}

pub const MODIFIER_CATALOG: &[ModifierMeta] = &[
    // Current Patch BG36 Lesser Trinkets (verified LESSER_TRINKET)
    ModifierMeta {
        id: "BG36_MagicItem_200",
        name: "Herding Horn",
        category: "Lesser Trinket",
        kind: ModifierKind::TrinketLesser,
        default_cost: 4,
        rules: "Whenever a friendly Rally minion attacks, gain a free Refresh.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_201",
        name: "Lionfish Portrait",
        category: "Lesser Trinket",
        kind: ModifierKind::TrinketLesser,
        default_cost: 1,
        rules: "Get a Lurking Lionfish. Whenever a friendly Beast attacks, give it +4/+2.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_202",
        name: "Warcry Totem",
        category: "Lesser Trinket",
        kind: ModifierKind::TrinketLesser,
        default_cost: 5,
        rules: "The first two Battlecry minions you buy each turn are free.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_203",
        name: "Dragon Skull",
        category: "Lesser Trinket",
        kind: ModifierKind::TrinketLesser,
        default_cost: 2,
        rules: "Whenever you trigger a Battlecry, give your left- and right-most minions +5/+5.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_205",
        name: "Deathwhisper Sticker",
        category: "Lesser Trinket",
        kind: ModifierKind::TrinketLesser,
        default_cost: 2,
        rules: "After a friendly minion is Reborn, give your minions +2/+2.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_206",
        name: "Ominous Stone",
        category: "Lesser Trinket",
        kind: ModifierKind::TrinketLesser,
        default_cost: 3,
        rules: "Discover a Tier 4 minion of your most common type with a Dark Gift.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_208",
        name: "Floating Candle Set",
        category: "Lesser Trinket",
        kind: ModifierKind::TrinketLesser,
        default_cost: 4,
        rules: "Spellcraft: Trigger a friendly minion's Deathrattle.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_211",
        name: "Lovely Locket",
        category: "Lesser Trinket",
        kind: ModifierKind::TrinketLesser,
        default_cost: 0,
        rules: "After you cast a spell on a friendly minion, this casts it on another friendly minion.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_220",
        name: "Glowing Crystal",
        category: "Lesser Trinket",
        kind: ModifierKind::TrinketLesser,
        default_cost: 0,
        rules: "At the start of your turn, gain 1 Gold for each different friendly minion type.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_300",
        name: "Frigid Blossom",
        category: "Lesser Trinket",
        kind: ModifierKind::TrinketLesser,
        default_cost: 0,
        rules: "After you Refresh, reduce the cost of upgrading the Tavern by (1).",
    },
    // Current Patch BG36 Greater Trinkets (verified GREATER_TRINKET)
    ModifierMeta {
        id: "BG36_MagicItem_204",
        name: "Plaguerunner Portrait",
        category: "Greater Trinket",
        kind: ModifierKind::TrinketGreater,
        default_cost: 2,
        rules: "Get a Plaguerunner. After you destroy a Plaguerunner outside combat, get a plain copy.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_212",
        name: "Wolfhead Flail",
        category: "Greater Trinket",
        kind: ModifierKind::TrinketGreater,
        default_cost: 4,
        rules: "At the end of your turn, trigger your two left-most Deathrattles.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_213",
        name: "Lightfeather Sticker",
        category: "Greater Trinket",
        kind: ModifierKind::TrinketGreater,
        default_cost: 0,
        rules: "Start of Combat: Give your Rally minions Divine Shield.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_214",
        name: "Insurrectionist's Blade",
        category: "Greater Trinket",
        kind: ModifierKind::TrinketGreater,
        default_cost: 2,
        rules: "At the end of your turn, trigger all friendly Rallies.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_215",
        name: "Dragon's Eye",
        category: "Greater Trinket",
        kind: ModifierKind::TrinketGreater,
        default_cost: 4,
        rules: "Your Dragons' Battlecries trigger an extra time.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_216",
        name: "Eternal Portrait",
        category: "Greater Trinket",
        kind: ModifierKind::TrinketGreater,
        default_cost: 5,
        rules: "Get a Golden Eternal Knight. After a friendly Undead dies, your Eternal Knights have +4/+2 this game.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_217",
        name: "Funeral Wreath",
        category: "Greater Trinket",
        kind: ModifierKind::TrinketGreater,
        default_cost: 3,
        rules: "After a friendly minion is Reborn, get a plain copy of it. (3 times per combat.)",
    },
    ModifierMeta {
        id: "BG36_MagicItem_302t",
        name: "Gold Mallet",
        category: "Greater Trinket",
        kind: ModifierKind::TrinketGreater,
        default_cost: 2,
        rules: "At the end of your turn, give your minions +4/+4. (Improved by Golden minions you've played this game!)",
    },
    ModifierMeta {
        id: "BG36_MagicItem_303t",
        name: "Glass of Perspective",
        category: "Greater Trinket",
        kind: ModifierKind::TrinketGreater,
        default_cost: 4,
        rules: "Get 2 random Choose One cards. At the start of each turn, get 2 more.",
    },
    ModifierMeta {
        id: "BG36_MagicItem_308",
        name: "Trailblazer Sticker",
        category: "Greater Trinket",
        kind: ModifierKind::TrinketGreater,
        default_cost: 5,
        rules: "Your Choose One cards have both effects combined.",
    },
    // Minor Timewarps (BG37, 1c)
    ModifierMeta {
        id: "BG34_Giant_001",
        name: "Timewarped Busker",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 1,
        rules: "Battlecry and Deathrattle: Gain 1 Gold next turn.",
    },
    ModifierMeta {
        id: "BG34_Giant_002",
        name: "Timewarped Relaxer",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 1,
        rules: "After you sell a Quilboar, this plays 4 Blood Gems on a random friendly minion.",
    },
    ModifierMeta {
        id: "BG34_Giant_006",
        name: "Timewarped Molten Rock",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 1,
        rules: "After you play an Elemental, gain +1/+1 and improve this.",
    },
    ModifierMeta {
        id: "BG34_Giant_007",
        name: "Timewarped Annoy-o-Tron",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 1,
        rules: "Taunt, Divine Shield, Reborn.",
    },
    ModifierMeta {
        id: "BG34_Giant_009",
        name: "Timewarped Alleycat",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 1,
        rules: "At the end of your turn, summon a Tabbycat with this minion's stats.",
    },
    ModifierMeta {
        id: "BG34_Giant_010",
        name: "Timewarped Trickster",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 1,
        rules: "Deathrattle: Give this minion's maximum stats to another friendly minion.",
    },
    ModifierMeta {
        id: "BG34_Giant_012",
        name: "Timewarped Cyclone",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 1,
        rules: "Divine Shield, Windfury, Reborn.",
    },
    ModifierMeta {
        id: "BG34_Giant_017",
        name: "Timewarped Scourfin",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 1,
        rules: "Taunt. Deathrattle: Give a random minion in your hand +7/+7 and summon it for this combat only.",
    },
    // Major Timewarps (BG37, 2c)
    ModifierMeta {
        id: "BG34_Giant_008",
        name: "Timewarped Seer",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 2,
        rules: "Two Tavern spells each turn cost (2) less.",
    },
    ModifierMeta {
        id: "BG34_Giant_015",
        name: "Timewarped Hooktail",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 2,
        rules: "Whenever you cast a Tavern spell, give your minions +2/+2.",
    },
    ModifierMeta {
        id: "BG34_Giant_021",
        name: "Timewarped Sylvar",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 2,
        rules: "At the end of your turn, give adjacent minions +8/+8. Repeat for each friendly Golden minion.",
    },
    ModifierMeta {
        id: "BG34_Giant_024",
        name: "Timewarped Jelly Belly",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 2,
        rules: "After a friendly minion is Reborn, give your minions +2/+2 permanently.",
    },
    ModifierMeta {
        id: "BG34_Giant_027",
        name: "Timewarped Arm",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 2,
        rules: "Whenever a friendly minion is attacked, give it +8 Attack permanently.",
    },
    ModifierMeta {
        id: "BG34_Giant_032",
        name: "Timewarped Nomi",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 2,
        rules: "After you play an Elemental, give minions in the Tavern +4/+3 this game.",
    },
    ModifierMeta {
        id: "BG34_Giant_034",
        name: "Timewarped Geist",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 2,
        rules: "Deathrattle: Your Tavern spells give an extra +2/+2 this game.",
    },
    ModifierMeta {
        id: "BG34_Giant_038",
        name: "Timewarped Elise",
        category: "Timewarp",
        kind: ModifierKind::TimewarpPassive,
        default_cost: 2,
        rules: "After you Refresh 5 times, make the highest-Tier minion in the Tavern Golden.",
    },
    // Quest Rewards
    ModifierMeta {
        id: "BG24_Reward_107",
        name: "Snicker Snacks",
        category: "Quest",
        kind: ModifierKind::QuestReward,
        default_cost: 0,
        rules: "At the end of your turn, 2 friendly minions trigger their Battlecries.",
    },
    ModifierMeta {
        id: "BG24_Reward_109",
        name: "Stolen Gold",
        category: "Quest",
        kind: ModifierKind::QuestReward,
        default_cost: 0,
        rules: "Start of Combat: Make your left and right-most minions Golden.",
    },
    ModifierMeta {
        id: "BG24_Reward_111",
        name: "Evil Twin",
        category: "Quest",
        kind: ModifierKind::QuestReward,
        default_cost: 0,
        rules: "Start of Combat: Summon a copy of your highest-Health minion.",
    },
    ModifierMeta {
        id: "BG24_Reward_113",
        name: "Ritual Dagger",
        category: "Quest",
        kind: ModifierKind::QuestReward,
        default_cost: 0,
        rules: "After a friendly Deathrattle minion dies, give it +5/+5 permanently.",
    },
    // Anomalies
    ModifierMeta {
        id: "BG27_Anomaly_000",
        name: "Money Match",
        category: "Anomaly",
        kind: ModifierKind::Anomaly,
        default_cost: 0,
        rules: "Start at 10 Gold.",
    },
    ModifierMeta {
        id: "BG27_Anomaly_001",
        name: "Finicky Hourglass",
        category: "Anomaly",
        kind: ModifierKind::Anomaly,
        default_cost: 0,
        rules: "Start at Tavern Tier 2.",
    },
    ModifierMeta {
        id: "BG27_Anomaly_100",
        name: "Big League",
        category: "Anomaly",
        kind: ModifierKind::Anomaly,
        default_cost: 0,
        rules: "Only Tavern Tiers 3, 4, 5, and 6 exist. Start with 10 extra Armor.",
    },
    ModifierMeta {
        id: "BG27_Anomaly_101",
        name: "What Are the Odds?",
        category: "Anomaly",
        kind: ModifierKind::Anomaly,
        default_cost: 0,
        rules: "Only Tavern Tiers 1, 3, and 5 exist. Triple Rewards Discover a minion of your Tier.",
    },
];

pub fn modifier_meta(id: &str) -> Option<&'static ModifierMeta> {
    MODIFIER_CATALOG.iter().find(|m| m.id == id)
}

pub const HERO_CATALOG: &[(&str, &str)] = &[
    ("TB_BaconShop_HERO_18", "Patches the Pirate"),
    ("TB_BaconShop_HERO_49", "Millhouse Manastorm"),
    ("BG20_HERO_283", "Galewing"),
    ("BG24_HERO_100", "Sire Denathrius"),
    ("BG20_HERO_202", "Master Nguyen"),
    ("TB_BaconShop_HERO_23", "Shudderwock"),
    ("TB_BaconShop_HERO_10", "Gallywix"),
    ("TB_BaconShop_HERO_50", "Tess Greymane"),
    ("TB_BaconShop_HERO_43", "Brann Bronzebeard"),
    ("BG22_HERO_007", "Queen Azshara"),
    ("TB_BaconShop_HERO_41", "Reno Jackson"),
    ("BG22_HERO_201", "Faelin"),
    ("TB_BaconShop_HERO_74", "Omu"),
    ("TB_BaconShop_HERO_58", "Malygos"),
    ("TB_BaconShop_HERO_53", "Ysera"),
    ("BG30_HERO_304", "Marin the Manager"),
    ("BG21_HERO_010", "Scabbs Cutterbutter"),
    ("BG28_HERO_400", "Snake Eyes"),
    ("BG27_HERO_801", "Thorim, Stormlord"),
    ("BG25_HERO_103", "Teron Gorefiend"),
];

pub fn hero_name_for_id(id: &str) -> Option<&'static str> {
    HERO_CATALOG
        .iter()
        .find(|(cid, _)| *cid == id)
        .map(|(_, name)| *name)
}

/// Historical `card_revisions` overrides demonstrating version-controlled text resolution
/// when hovering cards in older patch matches (BG36 build 236001 vs latest BG37 build 237001).
pub struct HistoricalRevision {
    pub card_id: &'static str,
    pub max_build: u32,
    pub patch_label: &'static str,
    pub rules_text: &'static str,
}

const HISTORICAL_REVISIONS: &[HistoricalRevision] = &[
    HistoricalRevision {
        card_id: "BG34_Giant_001",
        max_build: 234_999,
        patch_label: "BG34",
        rules_text: "Battlecry and Deathrattle: Gain 2 Gold next turn. (Adjusted to 1 Gold in hotfix)",
    },
    HistoricalRevision {
        card_id: "BG34_Giant_015",
        max_build: 234_999,
        patch_label: "BG34",
        rules_text: "Whenever you cast a Tavern spell, give your minions +3/+2.",
    },
    HistoricalRevision {
        card_id: "BG33_823",
        max_build: 234_999,
        patch_label: "BG34",
        rules_text: "After you spend 8 Gold, get a random Bounty. (Changed to 9 Gold in BG36)",
    },
    HistoricalRevision {
        card_id: "BG32_822",
        max_build: 234_999,
        patch_label: "BG34",
        rules_text: "Start of Combat: Give your Dragons +3/+2. Improves after you cast a Tavern spell.",
    },
];

pub fn historical_revision_for(
    card_id: &str,
    hs_build: u32,
) -> Option<&'static HistoricalRevision> {
    let base = card_id.strip_suffix("_G").unwrap_or(card_id);
    HISTORICAL_REVISIONS
        .iter()
        .find(|rev| (rev.card_id == card_id || rev.card_id == base) && hs_build <= rev.max_build)
}

#[derive(Clone, Debug)]
pub struct RoundEntry {
    pub round: u8,
    pub opponent_hero: String,
    pub opponent_tier: u8,
    pub friendly_tier: u8,
    pub friendly_hp: u16,
    pub opponent_hp: u16,
    pub win_pct: f32,
    pub tie_pct: f32,
    pub loss_pct: f32,
    pub actual_damage: i8, // positive = dealt to opponent, negative = taken, 0 = tie
    pub friendly_board: Vec<Minion>,
    pub opponent_board: Vec<Minion>,
}

#[derive(Clone, Debug)]
pub struct FixtureMatch {
    pub id: usize,
    pub days_ago: u16,
    pub date_label: String,
    pub timestamp_label: String,
    pub hs_build: u32,
    pub season_tag: String,
    pub active_mechanic: String,
    pub mode: GameMode,
    pub hero: String,
    pub placement: u8,
    pub mmr_after: i32,
    pub mmr_delta: i32,
    pub tribe: Tribe,
    pub duration_mins: u8,
    pub duration_secs: u8,
    pub final_board: Vec<Minion>,
    pub rounds: Vec<RoundEntry>,
    pub decisions: Vec<MatchDecision>,
    pub modifiers: Vec<MatchModifier>,
}

pub const BASELINE_MMR: i32 = 7800;

const HEROES: &[&str] = &[
    "Patches the Pirate",
    "Millhouse Manastorm",
    "Galewing",
    "Sire Denathrius",
    "Master Nguyen",
    "Shudderwock",
    "Gallywix",
    "Tess Greymane",
    "Brann Bronzebeard",
    "Queen Azshara",
    "Reno Jackson",
    "Faelin",
    "Omu",
    "Malygos",
    "Ysera",
    "Marin the Manager",
    "Scabbs Cutterbutter",
    "Snake Eyes",
    "Thorim, Stormlord",
    "Teron Gorefiend",
];

fn make_minion(
    pos: u8,
    card_id: &str,
    atk: i32,
    hp: i32,
    golden: bool,
    keywords: &[&str],
) -> Minion {
    let tier = card_meta(card_id).map(|m| m.tier).unwrap_or(4);
    let full_id = if golden {
        format!("{card_id}_G")
    } else {
        card_id.to_owned()
    };
    Minion {
        entity_id: u32::from(pos),
        position: pos,
        card_id: Some(full_id),
        attack: Some(atk),
        health: Some(hp),
        keywords: keywords.iter().map(|s| (*s).to_owned()).collect(),
        golden: Some(golden),
        tavern_tier: Some(tier),
        enchantments: Vec::new(),
    }
}

pub fn build_tribe_board(tribe: Tribe, scale: f32, seed: usize) -> Vec<Minion> {
    let s = |base: i32| ((base as f32 * scale).round() as i32).max(4);
    let g = |idx: usize| (seed + idx).is_multiple_of(3);
    match tribe {
        Tribe::Dragons => vec![
            make_minion(
                1,
                "BG27_017",
                s(340),
                s(410),
                g(1),
                &["DIVINE_SHIELD", "CLEAVE", "WINDFURY", "BACON_RALLY"],
            ),
            make_minion(
                2,
                "BG33_240",
                s(420),
                s(1650),
                true,
                &["DIVINE_SHIELD", "BACON_RALLY"],
            ),
            make_minion(3, "BG29_813", s(215), s(380), g(2), &["DIVINE_SHIELD"]),
            make_minion(
                4,
                "BG21_015",
                s(1280),
                s(2140),
                true,
                &["DIVINE_SHIELD", "REBORN"],
            ),
            make_minion(5, "BG32_822", s(540), s(720), g(3), &[]),
            make_minion(
                6,
                "BG29_815",
                s(890),
                s(290),
                false,
                &["TAUNT", "DEATHRATTLE", "REBORN"],
            ),
            make_minion(7, "BG24_500", s(160), s(210), false, &["TAUNT"]),
        ],
        Tribe::Elementals => vec![
            make_minion(
                1,
                "BG34_858",
                s(940),
                s(1120),
                true,
                &["DIVINE_SHIELD", "WINDFURY"],
            ),
            make_minion(2, "BG34_950", s(2450), s(2890), true, &["DIVINE_SHIELD"]),
            make_minion(
                3,
                "BG26_175",
                s(1340),
                s(1480),
                g(1),
                &["DIVINE_SHIELD", "TAUNT"],
            ),
            make_minion(4, "BG31_810", s(680), s(790), g(2), &[]),
            make_minion(5, "BG31_812", s(410), s(520), false, &["DIVINE_SHIELD"]),
            make_minion(
                6,
                "BG34_320",
                s(1120),
                s(1310),
                false,
                &["TAUNT", "DIVINE_SHIELD", "BACON_RALLY"],
            ),
            make_minion(7, "BG23_318", 6, 2, false, &["DEATHRATTLE"]),
        ],
        Tribe::Mechs => vec![
            make_minion(
                1,
                "BG26_149",
                s(1850),
                s(2310),
                true,
                &["DIVINE_SHIELD", "WINDFURY", "CLEAVE"],
            ),
            make_minion(
                2,
                "BG31_176",
                s(1120),
                s(1290),
                true,
                &["DIVINE_SHIELD", "REBORN"],
            ),
            make_minion(3, "BG31_171", s(780), s(840), g(1), &["DIVINE_SHIELD"]),
            make_minion(4, "BG34_175", s(460), s(590), false, &["DIVINE_SHIELD"]),
            make_minion(
                5,
                "BG33_371",
                s(390),
                s(440),
                g(2),
                &["DIVINE_SHIELD", "REBORN"],
            ),
            make_minion(6, "BG31_175", s(310), s(350), false, &["DIVINE_SHIELD"]),
            make_minion(
                7,
                "BG33_809",
                s(260),
                s(410),
                false,
                &["TAUNT", "DIVINE_SHIELD", "DEATHRATTLE"],
            ),
        ],
        Tribe::Murlocs => vec![
            make_minion(
                1,
                "BG27_513",
                s(380),
                s(640),
                g(1),
                &["POISONOUS", "DIVINE_SHIELD"],
            ),
            make_minion(
                2,
                "BG26_354",
                s(2640),
                s(3180),
                true,
                &["DIVINE_SHIELD", "TAUNT"],
            ),
            make_minion(3, "BG34_145", s(920), s(1180), true, &["VENOMOUS"]),
            make_minion(4, "BG33_891", s(540), s(670), g(2), &["VENOMOUS"]),
            make_minion(5, "BG33_893", s(410), s(490), false, &[]),
            make_minion(6, "BG26_137", s(820), s(910), false, &["TAUNT", "VENOMOUS"]),
            make_minion(7, "BG23_318", 6, 2, false, &["DEATHRATTLE"]),
        ],
        Tribe::Pirates => vec![
            make_minion(
                1,
                "BG26_817",
                s(1420),
                s(980),
                true,
                &["CLEAVE", "WINDFURY"],
            ),
            make_minion(
                2,
                "BG34_765",
                s(1690),
                s(740),
                true,
                &["DIVINE_SHIELD", "BACON_RALLY"],
            ),
            make_minion(3, "BG31_820", s(640), s(3420), true, &["TAUNT"]),
            make_minion(4, "BG32_234", s(510), s(620), g(1), &[]),
            make_minion(
                5,
                "BG33_828",
                s(420),
                s(510),
                g(2),
                &["DEATHRATTLE", "REBORN"],
            ),
            make_minion(6, "BG33_823", s(310), s(390), false, &[]),
            make_minion(7, "BG25_354", s(48), s(94), true, &[]),
        ],
        Tribe::Undead => vec![
            make_minion(
                1,
                "BG31_999",
                s(240),
                s(320),
                true,
                &["DEATHRATTLE", "REBORN"],
            ),
            make_minion(
                2,
                "BG29_815",
                s(1240),
                s(180),
                true,
                &["TAUNT", "DEATHRATTLE", "REBORN"],
            ),
            make_minion(
                3,
                "BG25_009",
                s(480),
                s(210),
                true,
                &["REBORN", "DEATHRATTLE"],
            ),
            make_minion(4, "BG34_692", s(590), s(260), g(1), &["REBORN"]),
            make_minion(
                5,
                "BG31_835",
                s(420),
                s(310),
                false,
                &["DEATHRATTLE", "REBORN"],
            ),
            make_minion(6, "BG34_403", s(340), s(290), false, &[]),
            make_minion(7, "BG25_354", s(44), s(88), g(2), &[]),
        ],
        Tribe::Beasts => vec![
            make_minion(1, "BG34_322", s(840), s(1120), true, &["TAUNT", "REBORN"]),
            make_minion(
                2,
                "BG32_204",
                s(560),
                s(720),
                true,
                &["DEATHRATTLE", "REBORN"],
            ),
            make_minion(
                3,
                "BG31_809",
                s(390),
                s(440),
                g(1),
                &["DEATHRATTLE", "REBORN"],
            ),
            make_minion(4, "BG34_321", s(640), s(680), false, &["CLEAVE"]),
            make_minion(5, "BG24_005", s(920), s(1040), true, &["REBORN", "TAUNT"]),
            make_minion(6, "BG33_371", s(480), s(520), false, &["DIVINE_SHIELD"]),
            make_minion(7, "BG25_354", s(52), s(112), true, &[]),
        ],
        Tribe::Demons => vec![
            make_minion(
                1,
                "BG33_156",
                s(410),
                s(360),
                true,
                &["TAUNT", "DEATHRATTLE", "REBORN"],
            ),
            make_minion(2, "BG27_016", s(1920), s(2380), true, &["DIVINE_SHIELD"]),
            make_minion(3, "BG33_154", s(1340), s(1590), g(1), &[]),
            make_minion(4, "BG31_871", s(1160), s(1420), true, &["TAUNT"]),
            make_minion(5, "BG21_005", s(890), s(1080), g(2), &[]),
            make_minion(6, "BG30_102", s(740), s(860), false, &["DIVINE_SHIELD"]),
            make_minion(7, "BG26_ICC_901", s(95), s(145), true, &[]),
        ],
        Tribe::Naga => vec![
            make_minion(
                1,
                "BG34_926",
                s(980),
                s(1240),
                true,
                &["DIVINE_SHIELD", "WINDFURY", "DEATHRATTLE", "BACON_RALLY"],
            ),
            make_minion(2, "BG31_035", s(2180), s(2640), true, &["DIVINE_SHIELD"]),
            make_minion(3, "BG33_920", s(1460), s(1720), g(1), &["DIVINE_SHIELD"]),
            make_minion(4, "BG23_013", s(790), s(940), g(2), &[]),
            make_minion(5, "BG27_514", s(610), s(780), false, &["TAUNT"]),
            make_minion(6, "BG26_505", s(480), s(610), false, &["DIVINE_SHIELD"]),
            make_minion(7, "BG23_318", 6, 2, false, &["DEATHRATTLE"]),
        ],
        Tribe::Quilboar => vec![
            make_minion(
                1,
                "BG28_583",
                s(1140),
                s(1480),
                true,
                &["DIVINE_SHIELD", "WINDFURY"],
            ),
            make_minion(
                2,
                "BG23_017",
                s(1620),
                s(2290),
                true,
                &["DIVINE_SHIELD", "DEATHRATTLE"],
            ),
            make_minion(3, "BG26_157", s(940), s(1340), g(1), &["TAUNT"]),
            make_minion(
                4,
                "BG26_867",
                s(720),
                s(860),
                true,
                &["DEATHRATTLE", "REBORN"],
            ),
            make_minion(5, "BG25_155", s(580), s(740), false, &[]),
            make_minion(
                6,
                "BG34_320",
                s(1880),
                s(2410),
                g(2),
                &["DIVINE_SHIELD", "CLEAVE", "BACON_RALLY"],
            ),
            make_minion(7, "BG25_354", s(64), s(128), true, &[]),
        ],
    }
}

/// Generates 52 realistic Battlegrounds matches across 30 days (newest last in chronological order).
/// Produces a realistic Slopalytics MMR arc dipping below baseline early and finishing around +342 MMR,
/// ~59.6% Top-4 rate, and ~4.08 avg placement.
pub fn generate_fixtures() -> Vec<FixtureMatch> {
    // Chronological oldest -> newest (52 matches over 35 days)
    // Hand-tuned placement sequence for realistic swings (starts with a dip below baseline, then climbs!)
    const PLACEMENTS: [u8; 52] = [
        6, 7, 5, 6, 4, 7, 8, 5, 3, 6, // 0..10: early slump below 7,800 baseline
        4, 5, 2, 6, 3, 4, 2, 5, 1, 4, // 10..20: recovering toward baseline
        3, 6, 2, 1, 5, 3, 4, 2, 6, 3, // 20..30: crossing above baseline (coral!)
        1, 4, 5, 2, 3, 7, 4, 2, 1, 5, // 30..40: strong climb with realistic dip
        3, 2, 6, 1, 4, 3, 2, 5, 1, 3, // 40..50: high-MMR streak
        2, 1, // 50..52: latest matches
    ];

    const MODES: [GameMode; 52] = [
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Duos,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Duos,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Duos,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Duos,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Duos,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Duos,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Duos,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Duos,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Duos,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Duos,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Duos,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Solo,
        GameMode::Duos,
        GameMode::Solo,
    ];

    const TRIBES: [Tribe; 52] = [
        Tribe::Beasts,
        Tribe::Undead,
        Tribe::Demons,
        Tribe::Dragons,
        Tribe::Mechs,
        Tribe::Pirates,
        Tribe::Naga,
        Tribe::Murlocs,
        Tribe::Quilboar,
        Tribe::Elementals,
        Tribe::Dragons,
        Tribe::Mechs,
        Tribe::Quilboar,
        Tribe::Beasts,
        Tribe::Pirates,
        Tribe::Elementals,
        Tribe::Dragons,
        Tribe::Undead,
        Tribe::Quilboar,
        Tribe::Naga,
        Tribe::Mechs,
        Tribe::Demons,
        Tribe::Murlocs,
        Tribe::Dragons,
        Tribe::Beasts,
        Tribe::Pirates,
        Tribe::Elementals,
        Tribe::Quilboar,
        Tribe::Undead,
        Tribe::Naga,
        Tribe::Mechs,
        Tribe::Dragons,
        Tribe::Demons,
        Tribe::Quilboar,
        Tribe::Murlocs,
        Tribe::Beasts,
        Tribe::Elementals,
        Tribe::Pirates,
        Tribe::Dragons,
        Tribe::Undead,
        Tribe::Quilboar,
        Tribe::Mechs,
        Tribe::Naga,
        Tribe::Dragons,
        Tribe::Demons,
        Tribe::Elementals,
        Tribe::Murlocs,
        Tribe::Beasts,
        Tribe::Quilboar,
        Tribe::Pirates,
        Tribe::Mechs,
        Tribe::Dragons,
    ];

    let mut mmr = BASELINE_MMR;
    let mut matches = Vec::with_capacity(52);

    // Date calendar: Nov 25 is day 0 (today); span 35 days back to Oct 21
    for i in 0..52 {
        let mode = MODES[i];
        let raw_place = PLACEMENTS[i];
        let placement = match mode {
            GameMode::Solo => raw_place,
            GameMode::Duos => ((raw_place - 1) / 2) + 1, // 1..=4 in Duos
        };
        let mmr_delta = match mode {
            GameMode::Solo => match placement {
                1 => 96,
                2 => 64,
                3 => 34,
                4 => 11,
                5 => -18,
                6 => -44,
                7 => -68,
                _ => -92,
            },
            GameMode::Duos => match placement {
                1 => 82,
                2 => 26,
                3 => -32,
                _ => -74,
            },
        };
        // Keep the cumulative MMR curve crisp and realistic
        let jitter = ((i as i32 * 7) % 11) - 5;
        let delta = mmr_delta + jitter;
        mmr += delta;

        let days_ago = ((51 - i) as f32 * 0.68).round() as u16;
        let (date_label, timestamp_label) = format_date(days_ago, i);
        let hero = HEROES[(i * 7 + 3) % HEROES.len()].to_owned();
        let tribe = TRIBES[i];

        let scale = match placement {
            1 => 1.35 + (i % 4) as f32 * 0.12,
            2 => 1.05 + (i % 3) as f32 * 0.1,
            3 | 4 => 0.72 + (i % 3) as f32 * 0.08,
            5 | 6 => 0.34 + (i % 3) as f32 * 0.06,
            _ => 0.16 + (i % 2) as f32 * 0.04,
        };
        let mut final_board = build_tribe_board(tribe, scale, i);
        if placement >= 7 {
            final_board.truncate(5);
        } else if placement >= 5 {
            final_board.truncate(6);
        }

        let duration_mins = match placement {
            1 | 2 => 27 + (i % 7) as u8,
            3 | 4 => 22 + (i % 5) as u8,
            5 | 6 => 17 + (i % 4) as u8,
            _ => 12 + (i % 4) as u8,
        };
        let duration_secs = ((i * 19 + 11) % 60) as u8;

        let total_rounds: u8 = match placement {
            1 | 2 => 14,
            3 | 4 => 12,
            5 | 6 => 10,
            _ => 8,
        };

        let mut rounds = Vec::new();
        let mut cur_hp: i32 = 38;
        for r in (total_rounds - 5).max(5)..=total_rounds {
            let opp_hero = HEROES[(i * 5 + usize::from(r) * 3 + 1) % HEROES.len()].to_owned();
            let opp_tribe = Tribe::ALL[(tribe.index() + usize::from(r) + 2) % Tribe::ALL.len()];
            let r_scale = scale * (f32::from(r) / f32::from(total_rounds)).powf(1.4);
            let f_board = build_tribe_board(tribe, r_scale.max(0.18), i + usize::from(r));
            let o_board = build_tribe_board(
                opp_tribe,
                (r_scale * 0.96).max(0.16),
                i + usize::from(r) + 5,
            );

            let is_final = r == total_rounds;
            let won_round = if is_final {
                placement == 1
            } else {
                ((i + usize::from(r)) % 3) != 0
            };
            let tie_round = !is_final && ((i + usize::from(r)) % 7 == 0);
            let (win_pct, tie_pct, loss_pct, dmg) = if tie_round {
                (44.2, 16.5, 39.3, 0)
            } else if won_round {
                let w = 54.0 + ((i + usize::from(r) * 7) % 34) as f32;
                let t = 7.5;
                (w, t, (100.0 - w - t).max(1.0), 8 + (r % 8) as i8)
            } else {
                let l = 52.0 + ((i + usize::from(r) * 5) % 36) as f32;
                let t = 6.8;
                let dmg_taken = if is_final && placement > 1 {
                    -(cur_hp.clamp(8, 22) as i8)
                } else {
                    -(6 + (r % 9) as i8)
                };
                ((100.0 - l - t).max(1.0), t, l, dmg_taken)
            };
            let hp_before = cur_hp.max(1) as u16;
            if dmg < 0 {
                cur_hp = (cur_hp + i32::from(dmg)).max(0);
            }
            let tier = r.div_ceil(2).clamp(3, 6);
            rounds.push(RoundEntry {
                round: r,
                opponent_hero: opp_hero,
                opponent_tier: tier,
                friendly_tier: tier,
                friendly_hp: hp_before,
                opponent_hp: (24 + ((i + usize::from(r) * 5) % 18)) as u16,
                win_pct,
                tie_pct,
                loss_pct,
                actual_damage: dmg,
                friendly_board: f_board,
                opponent_board: o_board,
            });
        }

        let (hs_build, season_tag, active_mechanic, decisions, modifiers) =
            build_match_decisions_and_modifiers(i, (i * 7 + 3) % HERO_CATALOG.len());

        matches.push(FixtureMatch {
            id: i + 1,
            days_ago,
            date_label,
            timestamp_label,
            hs_build,
            season_tag,
            active_mechanic,
            mode,
            hero,
            placement,
            mmr_after: mmr,
            mmr_delta: delta,
            tribe,
            duration_mins,
            duration_secs,
            final_board,
            rounds,
            decisions,
            modifiers,
        });
    }

    matches
}

fn build_match_decisions_and_modifiers(
    i: usize,
    hero_idx: usize,
) -> (u32, String, String, Vec<MatchDecision>, Vec<MatchModifier>) {
    const LESSER_TRINKETS: [(&str, u8); 10] = [
        ("BG36_MagicItem_200", 4),
        ("BG36_MagicItem_201", 1),
        ("BG36_MagicItem_202", 5),
        ("BG36_MagicItem_203", 2),
        ("BG36_MagicItem_205", 2),
        ("BG36_MagicItem_206", 3),
        ("BG36_MagicItem_208", 4),
        ("BG36_MagicItem_211", 0),
        ("BG36_MagicItem_220", 0),
        ("BG36_MagicItem_300", 0),
    ];
    const GREATER_TRINKETS: [(&str, u8); 10] = [
        ("BG36_MagicItem_204", 2),
        ("BG36_MagicItem_212", 4),
        ("BG36_MagicItem_213", 0),
        ("BG36_MagicItem_214", 2),
        ("BG36_MagicItem_215", 4),
        ("BG36_MagicItem_216", 5),
        ("BG36_MagicItem_217", 3),
        ("BG36_MagicItem_302t", 2),
        ("BG36_MagicItem_303t", 4),
        ("BG36_MagicItem_308", 5),
    ];
    const TIMEWARP_MINOR: [(&str, u8); 8] = [
        ("BG34_Giant_001", 1),
        ("BG34_Giant_002", 1),
        ("BG34_Giant_006", 1),
        ("BG34_Giant_007", 1),
        ("BG34_Giant_009", 1),
        ("BG34_Giant_010", 1),
        ("BG34_Giant_012", 1),
        ("BG34_Giant_017", 1),
    ];
    const TIMEWARP_MAJOR: [(&str, u8); 8] = [
        ("BG34_Giant_008", 2),
        ("BG34_Giant_015", 2),
        ("BG34_Giant_021", 2),
        ("BG34_Giant_024", 2),
        ("BG34_Giant_027", 2),
        ("BG34_Giant_032", 2),
        ("BG34_Giant_034", 2),
        ("BG34_Giant_038", 2),
    ];
    const ANOMALIES: [&str; 4] = [
        "BG27_Anomaly_000",
        "BG27_Anomaly_001",
        "BG27_Anomaly_100",
        "BG27_Anomaly_101",
    ];

    // Turn 1 Hero Select (1 of 4)
    let mut hero_offered = Vec::with_capacity(4);
    for k in 0..4 {
        let idx = (hero_idx + k * 3) % HERO_CATALOG.len();
        hero_offered.push(DecisionOption {
            card_id: HERO_CATALOG[idx].0.to_owned(),
            cost: None,
            is_golden: false,
        });
    }
    let hero_decision = MatchDecision {
        turn: 1,
        kind: DecisionKind::HeroSelect,
        currency: CurrencyKind::Free,
        offered: hero_offered,
        chosen: vec![HERO_CATALOG[hero_idx].0.to_owned()],
    };

    if i >= 26 {
        // Current / Recent matches: Patch BG36 · Trinkets (T1 Hero, T6 Lesser 1 of 4, T9 Greater 1 of 4)
        let mut lesser_offered = Vec::with_capacity(4);
        for k in 0..4 {
            let (cid, cost) = LESSER_TRINKETS[(i + k * 3) % LESSER_TRINKETS.len()];
            lesser_offered.push(DecisionOption {
                card_id: cid.to_owned(),
                cost: Some(cost),
                is_golden: false,
            });
        }
        let lesser_pick = lesser_offered[i % 4].card_id.clone();

        let mut greater_offered = Vec::with_capacity(4);
        for k in 0..4 {
            let (cid, cost) = GREATER_TRINKETS[(i * 3 + k * 2) % GREATER_TRINKETS.len()];
            greater_offered.push(DecisionOption {
                card_id: cid.to_owned(),
                cost: Some(cost),
                is_golden: false,
            });
        }
        let greater_pick = greater_offered[(i + 1) % 4].card_id.clone();

        let decisions = vec![
            hero_decision,
            MatchDecision {
                turn: 6,
                kind: DecisionKind::TrinketLesser,
                currency: CurrencyKind::Gold,
                offered: lesser_offered,
                chosen: vec![lesser_pick.clone()],
            },
            MatchDecision {
                turn: 9,
                kind: DecisionKind::TrinketGreater,
                currency: CurrencyKind::Gold,
                offered: greater_offered,
                chosen: vec![greater_pick.clone()],
            },
        ];

        let mut modifiers = vec![
            MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TrinketLesser,
                card_id: lesser_pick,
                acquired_turn: 6,
            },
            MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TrinketGreater,
                card_id: greater_pick,
                acquired_turn: 9,
            },
            MatchModifier {
                side: CombatSide::Opposing,
                kind: ModifierKind::TrinketLesser,
                card_id: LESSER_TRINKETS[(i + 4) % LESSER_TRINKETS.len()]
                    .0
                    .to_owned(),
                acquired_turn: 6,
            },
            MatchModifier {
                side: CombatSide::Opposing,
                kind: ModifierKind::TrinketGreater,
                card_id: GREATER_TRINKETS[(i + 5) % GREATER_TRINKETS.len()]
                    .0
                    .to_owned(),
                acquired_turn: 9,
            },
        ];
        if i.is_multiple_of(8) {
            modifiers.insert(
                0,
                MatchModifier {
                    side: CombatSide::Friendly,
                    kind: ModifierKind::Anomaly,
                    card_id: ANOMALIES[i % ANOMALIES.len()].to_owned(),
                    acquired_turn: 1,
                },
            );
        }

        (
            236_001,
            "BG36".to_owned(),
            "trinkets".to_owned(),
            decisions,
            modifiers,
        )
    } else {
        // Earlier matches: Patch BG34 · Timewarps (T1 Hero, T5 Minor 2 of 5 [1c/2c], T8 Major 1 of 5 [2c])
        let mut minor_offered = Vec::with_capacity(5);
        for k in 0..4 {
            let (cid, cost) = TIMEWARP_MINOR[(i + k * 2) % TIMEWARP_MINOR.len()];
            minor_offered.push(DecisionOption {
                card_id: cid.to_owned(),
                cost: Some(cost),
                is_golden: false,
            });
        }
        let (extra_cid, extra_cost) = TIMEWARP_MAJOR[(i + 2) % TIMEWARP_MAJOR.len()];
        minor_offered.push(DecisionOption {
            card_id: extra_cid.to_owned(),
            cost: Some(extra_cost),
            is_golden: false,
        });
        let minor_pick_a = minor_offered[0].card_id.clone();
        let minor_pick_b = minor_offered[2].card_id.clone();

        let mut major_offered = Vec::with_capacity(5);
        for k in 0..5 {
            let (cid, cost) = TIMEWARP_MAJOR[(i * 3 + k) % TIMEWARP_MAJOR.len()];
            major_offered.push(DecisionOption {
                card_id: cid.to_owned(),
                cost: Some(cost),
                is_golden: false,
            });
        }
        let major_pick = major_offered[(i + 1) % 5].card_id.clone();

        let decisions = vec![
            hero_decision,
            MatchDecision {
                turn: 5,
                kind: DecisionKind::TimewarpMinor,
                currency: CurrencyKind::Chronum,
                offered: minor_offered,
                chosen: vec![minor_pick_a.clone(), minor_pick_b.clone()],
            },
            MatchDecision {
                turn: 8,
                kind: DecisionKind::TimewarpMajor,
                currency: CurrencyKind::Chronum,
                offered: major_offered,
                chosen: vec![major_pick.clone()],
            },
        ];

        let modifiers = vec![
            MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TimewarpPassive,
                card_id: minor_pick_a,
                acquired_turn: 5,
            },
            MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TimewarpPassive,
                card_id: minor_pick_b,
                acquired_turn: 5,
            },
            MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TimewarpPassive,
                card_id: major_pick,
                acquired_turn: 8,
            },
            MatchModifier {
                side: CombatSide::Opposing,
                kind: ModifierKind::TimewarpPassive,
                card_id: TIMEWARP_MINOR[(i + 3) % TIMEWARP_MINOR.len()].0.to_owned(),
                acquired_turn: 5,
            },
            MatchModifier {
                side: CombatSide::Opposing,
                kind: ModifierKind::TimewarpPassive,
                card_id: TIMEWARP_MAJOR[(i + 4) % TIMEWARP_MAJOR.len()].0.to_owned(),
                acquired_turn: 8,
            },
        ];

        (
            234_001,
            "BG34".to_owned(),
            "timewarps".to_owned(),
            decisions,
            modifiers,
        )
    }
}

fn format_date(days_ago: u16, idx: usize) -> (String, String) {
    // Current date: Nov 25
    let hour = 11 + (idx * 3) % 12;
    let minute = (idx * 17 + 4) % 60;
    let (month, day) = if days_ago < 25 {
        ("Nov", 25 - days_ago)
    } else {
        ("Oct", 31 - (days_ago - 25))
    };
    let short = format!("{month} {day:02}");
    let full = format!("{month} {day:02} · {hour:02}:{minute:02}");
    (short, full)
}
