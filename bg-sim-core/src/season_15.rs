//! Base values and rotation changes published in Blizzard's 37.2 preview.
//!
//! https://hearthstone.blizzard.com/en-us/news/24316976/

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CardChanges {
    pub tier: Option<u8>,
    pub attack: Option<i32>,
    pub health: Option<i32>,
    pub cost: Option<u8>,
}

pub fn is_golden_card_id(card_id: &str, golden: bool) -> bool {
    golden
        || card_id.ends_with("_G")
        || matches!(
            card_id,
            "TB_BaconUps_085" | "TB_BaconUps_099" | "TB_BaconUps_135" | "TB_BaconUps_165"
        )
}

pub fn card_changes(card_id: &str, golden: bool) -> CardChanges {
    let multiplier = if is_golden_card_id(card_id, golden) {
        2
    } else {
        1
    };
    let id = match card_id {
        "TB_BaconUps_085" => "BGS_018",
        "TB_BaconUps_099" => "BG_BOT_911",
        "TB_BaconUps_135" => "BGS_078",
        "TB_BaconUps_165" => "BGS_121",
        _ => card_id.strip_suffix("_G").unwrap_or(card_id),
    };
    let (tier, attack, health, cost) = match id {
        "BG24_003" => (None, None, Some(12), None), // Nether Drake
        "BG25_032" => (None, None, Some(2), None),  // Peggy Sturdybone
        "BG26_523" => (Some(6), None, Some(8), None), // Tichondrius
        "BG28_595" | "BG30_124" | "BG31_301" | "BGS_121" => (Some(5), None, None, None),
        "BG28_814" => (None, None, None, Some(2)), // Echoing Roar
        "BG30_129" => (Some(6), None, None, None), // Catacomb Crasher
        "BG31_149" => (None, None, Some(2), None), // Bubble Gunner
        "BG32_235" => (Some(3), Some(2), Some(4), None), // Surfing Sylvar
        "BG32_237" => (Some(3), Some(4), Some(5), None), // Intrepid Botanist
        "BG32_821" => (Some(6), Some(8), Some(7), None), // Felfire Conjurer
        "BG32_860" => (Some(2), Some(3), Some(3), None), // Shoalfin Mystic
        "BG32_891" => (Some(4), Some(4), None, None), // Shadowdancer
        "BG32_892" | "BG34_175" => (Some(5), Some(5), Some(5), None),
        "BG33_809" => (Some(4), None, Some(1), None), // Divine Sparkbot
        "BG33_817" => (Some(4), None, None, None),    // Sanctify
        "BG33_826" => (Some(6), Some(6), Some(6), None), // Wizened Captain
        "BG33_893" => (None, None, Some(7), None),    // Primitive Painter
        "BG34_Giant_362" => (None, Some(12), Some(12), Some(1)), // Timewarped Goldrinn
        "BG35_602" => (None, None, Some(8), None),    // Lurking Leviathan
        "BG36_344" => (None, Some(8), Some(8), None), // Hooktusk, Master Marauder
        "BG36_762" => (None, Some(5), Some(8), None), // Devilish Distractor
        "BG36_854" => (Some(4), Some(4), None, None), // Rescue Bot
        "BGS_018" => (Some(6), Some(5), Some(5), None), // Goldrinn
        "BGS_078" => (Some(3), Some(4), Some(3), None), // Monstrous Macaw
        "BG_BOT_911" => (Some(2), None, None, None),  // Annoy-o-Module
        _ => return CardChanges::default(),
    };
    CardChanges {
        tier,
        attack: attack.map(|value| value * multiplier),
        health: health.map(|value| value * multiplier),
        cost,
    }
}

pub fn rotates_out(card_id: &str) -> bool {
    REMOVED.binary_search(&card_id).is_ok()
}

pub fn returns_to_pool(card_id: &str) -> bool {
    RETURNING.binary_search(&card_id).is_ok()
}

const REMOVED: [&str; 117] = [
    "BG21_004",   // Insatiable Ur'zul
    "BG23_357",   // Mind Muck
    "BG25_008",   // Eternal Knight
    "BG25_009",   // Eternal Summoner
    "BG26_135",   // Southsea Busker
    "BG26_152",   // Utility Drone
    "BG26_175",   // Elemental of Surprise
    "BG28_603",   // Boon of Beetles
    "BG28_604",   // Butchering
    "BG28_633",   // Felboar
    "BG28_741",   // Charging Czarina
    "BG29_816",   // Roaring Recruiter
    "BG29_888",   // Glim Guardian
    "BG30_121",   // Hot-Air Surveyor
    "BG30_125",   // Cadaver Caretaker
    "BG31_320",   // Crater Miner
    "BG31_323",   // Turbo Hogrider
    "BG31_326",   // Gem Rat
    "BG31_327",   // Thorned Trailblazer
    "BG31_801",   // Forest Rover
    "BG31_803",   // Buzzing Vermin
    "BG31_809",   // Turquoise Skitterer
    "BG31_810",   // Ultraviolet Ascendant
    "BG31_812",   // Ichoron the Protector
    "BG31_880",   // Alliance Flag
    "BG31_890",   // Boundless Potential
    "BG31_892",   // Fandral's Fortune
    "BG32_111",   // Nightmare Par-tea Guest
    "BG32_231",   // Elite Navigator
    "BG32_324",   // Drustfallen Butcher
    "BG32_341",   // Humon'gozz
    "BG32_880",   // Friendly Geist
    "BG33_155",   // Devout Hellcaller
    "BG33_318",   // Bile Spitter
    "BG33_430",   // Prodigious Tusker
    "BG33_828",   // Ship Master Eudora
    "BG33_830",   // Azsharan Cutlassier
    "BG33_891",   // Magicfin Mycologist
    "BG34_140",   // Expert Aviator
    "BG34_170",   // Auto Accelerator
    "BG34_170t",  // Red Volumizer
    "BG34_170t2", // Blue Volumizer
    "BG34_170t3", // Green Volumizer
    "BG34_403",   // Eternal Tycoon
    "BG34_405",   // Relentless Deflector
    "BG34_684",   // Trench Fighter
    "BG34_689",   // Blood Gem Barrage
    "BG35_123",   // Cataclysmic Harbinger
    "BG35_342",   // Falling Sky Golem
    "BG35_881",   // Leyline Surfacer
    "BG35_882",   // Firelands Fugitive
    "BG36_101",   // Unwilling Slacker
    "BG36_102",   // De-volition-ist
    "BG36_103",   // N'raqi Sapper
    "BG36_104",   // Dark Puppeteer
    "BG36_108",   // Vicious Mindslasher
    "BG36_112",   // Fetid Corroder
    "BG36_114",   // Parasitic Fleshling
    "BG36_115",   // Nightmare Corroder
    "BG36_180",   // Living Prison
    "BG36_181",   // Air Baller
    "BG36_200",   // Flittering Bat
    "BG36_201",   // Lurking Lionfish
    "BG36_202",   // Tasty Lobster
    "BG36_206",   // Snarky Shark
    "BG36_207",   // Wolf Pup
    "BG36_208",   // Deathstrider
    "BG36_209",   // Ravaging Scorpid
    "BG36_210",   // Hoarding Hyena
    "BG36_211",   // Cage Gnawer
    "BG36_240",   // Hired Mount
    "BG36_241",   // Crimson Vindicator
    "BG36_242",   // Bronze Timewalker
    "BG36_243",   // Sky-hatch Runaway
    "BG36_246",   // Mighty Dragonbreath
    "BG36_300",   // N'raqi Frostcaller
    "BG36_301t",  // Sludge Corrosion
    "BG36_318",   // Faceless Converter
    "BG36_320",   // Mysterious K'Thir
    "BG36_330",   // Sly Infiltrator
    "BG36_331",   // Bramble Tunneler
    "BG36_332",   // Snare Trapper
    "BG36_341",   // Veteran Brigand
    "BG36_342",   // Clever Castaway
    "BG36_343",   // Silent Deliverer
    "BG36_345",   // Suspicious Prisonguard
    "BG36_346",   // Fruit Vendor
    "BG36_356",   // Tyrael
    "BG36_360",   // Dark Paradox
    "BG36_362",   // Sacrificial Wrathguard
    "BG36_364",   // Hopebringer
    "BG36_366",   // Resourceful Robot
    "BG36_367",   // Auto Reveille
    "BG36_369",   // Greedy Conniver
    "BG36_370",   // Victorious Geomant
    "BG36_371",   // Energizing Chamber
    "BG36_372",   // Holy Vanguard
    "BG36_503",   // Soulkeeping Jailer
    "BG36_506",   // Drone Duplicator
    "BG36_511",   // Dead Bellringer
    "BG36_514",   // Barrier Banshee
    "BG36_515",   // Snazzy Phantom
    "BG36_523",   // Enterprising Escapee
    "BG36_524",   // Maritime Extortionist
    "BG36_621",   // Deft Deserter
    "BG36_700",   // Sewer Escapee
    "BG36_701",   // Kelp Keeper
    "BG36_703",   // Twilight Tidehunter
    "BG36_733",   // Eredar Escapist
    "BG36_764",   // Gearfin
    "BG36_848",   // Lichling Hoarder
    "BG36_849",   // Heroic Broodmother
    "BG36_851",   // Spark Snapper
    "BG36_853",   // Glambot
    "BGS_034",    // Bronze Warden
    "BGS_040",    // Nadina the Red
    "BGS_116",    // Refreshing Anomaly
];

const RETURNING: [&str; 43] = [
    "BG19_010",      // Sewer Rat
    "BG22_402",      // Mantid Queen
    "BG23_016",      // Reef Explorer
    "BG24_003",      // Nether Drake
    "BG25_032",      // Peggy Sturdybone
    "BG26_148",      // Scrap Scraper
    "BG26_159",      // Moon-Bacon Jazzer
    "BG26_160",      // Prickly Piper
    "BG26_800",      // Manasaber
    "BG26_867",      // Three Lil' Quilboar
    "BG28_595",      // Ignition Specialist
    "BG29_503",      // Clunker Junker
    "BG30_103",      // Free Travel Winner
    "BG30_124",      // Thundering Abomination
    "BG30_129",      // Catacomb Crasher
    "BG31_300",      // Reverber Drake
    "BG31_301",      // Efficient Engineer
    "BG31_871",      // Batty Terrorguard
    "BG32_172",      // Auto Assembler
    "BG32_332",      // Apprentice of Sefin
    "BG32_822",      // Fire-forged Evoker
    "BG32_891",      // Shadowdancer
    "BG32_892",      // Dream Inquisitor
    "BG33_809",      // Divine Sparkbot
    "BG33_826",      // Wizened Captain
    "BG33_884",      // Bloodsnout Warlord
    "BG33_888",      // Hog Watcher
    "BG33_893",      // Primitive Painter
    "BG34_175",      // Junk Jouster
    "BG34_694",      // Wintergrasp Ghoul
    "BG35_143",      // Deepwater Chieftain
    "BG35_149",      // Deepwater Clan
    "BG35_152",      // Void Pup Trainer
    "BG35_431",      // Earthsong Shaman
    "BG35_432",      // Bristleback Bully
    "BG35_433",      // Redtusk Thornraiser
    "BGS_012",       // Kangor's Apprentice
    "BGS_071",       // Deflect-o-Bot
    "BGS_078",       // Monstrous Macaw
    "BGS_121",       // Gentle Djinni
    "BG_CFM_315",    // Alleycat
    "BG_TTN_401",    // Ancestral Automaton
    "EBG_Spell_014", // Pointy Arrow
];
