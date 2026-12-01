use std::sync::atomic::{AtomicU8, Ordering};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    En,
    Ru,
}

#[allow(dead_code)]
impl Language {
    pub const ALL: [Self; 2] = [Self::En, Self::Ru];

    pub const fn hs_locale(self) -> &'static str {
        match self {
            Self::En => "enUS",
            Self::Ru => "ruRU",
        }
    }

    pub const fn blizzard_locale(self) -> &'static str {
        match self {
            Self::En => "en-us",
            Self::Ru => "ru-ru",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Ru => "Русский",
        }
    }

    pub fn from_code(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "en" | "eng" | "en_us" | "en-us" | "enus" | "english" => Some(Self::En),
            "ru" | "rus" | "ru_ru" | "ru-ru" | "ruru" | "russian" | "русский" => {
                Some(Self::Ru)
            }
            _ => None,
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::En => 0,
            Self::Ru => 1,
        }
    }

    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Ru,
            _ => Self::En,
        }
    }
}

static ACTIVE_LANGUAGE: AtomicU8 = AtomicU8::new(0);

#[inline]
pub fn current_lang() -> Language {
    Language::from_u8(ACTIVE_LANGUAGE.load(Ordering::Relaxed))
}

#[allow(dead_code)]
#[inline]
pub fn set_lang(lang: Language) {
    ACTIVE_LANGUAGE.store(lang.to_u8(), Ordering::Relaxed);
}

#[allow(dead_code)]
#[inline]
pub fn is_ru() -> bool {
    current_lang() == Language::Ru
}

#[inline]
pub const fn tr(lang: Language, en: &'static str, ru: &'static str) -> &'static str {
    match lang {
        Language::En => en,
        Language::Ru => ru,
    }
}

#[inline]
pub fn t(en: &'static str, ru: &'static str) -> &'static str {
    tr(current_lang(), en, ru)
}

#[allow(dead_code)]
pub const fn ru_plural<'a>(n: u64, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    let mod100 = n % 100;
    let mod10 = n % 10;
    if mod100 >= 11 && mod100 <= 14 {
        many
    } else if mod10 == 1 {
        one
    } else if mod10 >= 2 && mod10 <= 4 {
        few
    } else {
        many
    }
}

#[allow(dead_code)]
pub fn hsjson_cards_url(lang: Language) -> String {
    format!(
        "https://api.hearthstonejson.com/v1/latest/{}/cards.json",
        lang.hs_locale()
    )
}

#[allow(dead_code)]
pub fn hsjson_render_paths(cand: &str, lang: Language) -> Vec<String> {
    let mut paths = Vec::with_capacity(4);
    let loc = lang.hs_locale();
    paths.push(format!("/v1/bgs/latest/{loc}/512x/{cand}.png"));
    if !cand.ends_with("_triple") {
        paths.push(format!("/v1/render/latest/{loc}/512x/{cand}.png"));
    }
    if lang != Language::En {
        paths.push(format!("/v1/bgs/latest/enUS/512x/{cand}.png"));
        if !cand.ends_with("_triple") {
            paths.push(format!("/v1/render/latest/enUS/512x/{cand}.png"));
        }
    }
    paths
}

#[allow(dead_code)]
pub fn render_cache_filename(cand: &str, lang: Language) -> String {
    match lang {
        Language::En => format!("{cand}.png"),
        Language::Ru => format!("ruRU_{cand}.png"),
    }
}

#[allow(dead_code)]
pub fn blizzard_card_url(dbf_id: u32, lang: Language) -> String {
    format!(
        "https://hearthstone.blizzard.com/{}/battlegrounds/{dbf_id}",
        lang.blizzard_locale()
    )
}

#[allow(dead_code)]
pub fn hsjson_card_image_url(cand: &str, lang: Language) -> String {
    format!(
        "https://art.hearthstonejson.com/v1/bgs/latest/{}/512x/{cand}.png",
        lang.hs_locale()
    )
}

#[allow(dead_code)]
pub fn race_label(race: &str, lang: Language) -> String {
    match (race.trim().to_ascii_uppercase().as_str(), lang) {
        ("ABERRATION" | "ABERRATIONS", Language::En) => "Aberration".to_owned(),
        ("ABERRATION" | "ABERRATIONS", Language::Ru) => "Аберрация".to_owned(),
        ("BEAST" | "BEASTS", Language::En) => "Beast".to_owned(),
        ("BEAST" | "BEASTS", Language::Ru) => "Зверь".to_owned(),
        ("DEMON" | "DEMONS", Language::En) => "Demon".to_owned(),
        ("DEMON" | "DEMONS", Language::Ru) => "Демон".to_owned(),
        ("DRAGON" | "DRAGONS", Language::En) => "Dragon".to_owned(),
        ("DRAGON" | "DRAGONS", Language::Ru) => "Дракон".to_owned(),
        ("ELEMENTAL" | "ELEMENTALS", Language::En) => "Elemental".to_owned(),
        ("ELEMENTAL" | "ELEMENTALS", Language::Ru) => "Элементаль".to_owned(),
        ("MECHANICAL" | "MECH" | "MECHS", Language::En) => "Mech".to_owned(),
        ("MECHANICAL" | "MECH" | "MECHS", Language::Ru) => "Механизм".to_owned(),
        ("MURLOC" | "MURLOCS", Language::En) => "Murloc".to_owned(),
        ("MURLOC" | "MURLOCS", Language::Ru) => "Мурлок".to_owned(),
        ("NAGA", Language::En) => "Naga".to_owned(),
        ("NAGA", Language::Ru) => "Нага".to_owned(),
        ("PIRATE" | "PIRATES", Language::En) => "Pirate".to_owned(),
        ("PIRATE" | "PIRATES", Language::Ru) => "Пират".to_owned(),
        ("QUILBOAR" | "QUILBOARS", Language::En) => "Quilboar".to_owned(),
        ("QUILBOAR" | "QUILBOARS", Language::Ru) => "Свинобраз".to_owned(),
        ("UNDEAD", Language::En) => "Undead".to_owned(),
        ("UNDEAD", Language::Ru) => "Нежить".to_owned(),
        ("ALL", Language::En) => "All".to_owned(),
        ("ALL", Language::Ru) => "Все".to_owned(),
        ("NEUTRAL", Language::En) => "Neutral".to_owned(),
        ("NEUTRAL", Language::Ru) => "Нейтр.".to_owned(),
        ("SPELL" | "SPELLS" | "BATTLEGROUND_SPELL", Language::En) => "Spell".to_owned(),
        ("SPELL" | "SPELLS" | "BATTLEGROUND_SPELL", Language::Ru) => "Заклинание".to_owned(),
        _ => race.trim().to_owned(),
    }
}

#[allow(dead_code)]
pub fn keyword_label(kw: &str, lang: Language) -> &'static str {
    match (kw.trim().to_ascii_uppercase().as_str(), lang) {
        ("TAUNT", Language::En) => "Taunt",
        ("TAUNT", Language::Ru) => "Провокация",
        ("DIVINE_SHIELD", Language::En) => "Divine Shield",
        ("DIVINE_SHIELD", Language::Ru) => "Божественный щит",
        ("POISONOUS", Language::En) => "Poisonous",
        ("POISONOUS", Language::Ru) => "Яд",
        ("VENOMOUS", Language::En) => "Venomous",
        ("VENOMOUS", Language::Ru) => "Токсичность",
        ("WINDFURY", Language::En) => "Windfury",
        ("WINDFURY", Language::Ru) => "Неистовство ветра",
        ("REBORN", Language::En) => "Reborn",
        ("REBORN", Language::Ru) => "Перерождение",
        ("DEATHRATTLE", Language::En) => "Deathrattle",
        ("DEATHRATTLE", Language::Ru) => "Предсмертный хрип",
        ("BATTLECRY", Language::En) => "Battlecry",
        ("BATTLECRY", Language::Ru) => "Боевой клич",
        ("MAGNETIC", Language::En) => "Magnetic",
        ("MAGNETIC", Language::Ru) => "Магнетизм",
        ("AVENGE", Language::En) => "Avenge",
        ("AVENGE", Language::Ru) => "Месть",
        ("RESILIENT", Language::En) => "Resilient",
        ("RESILIENT", Language::Ru) => "Стойкость",
        ("MISSION", Language::En) => "Mission",
        ("MISSION", Language::Ru) => "Миссия",
        ("ACTIVATE", Language::En) => "Activate",
        ("ACTIVATE", Language::Ru) => "Активация",
        ("ELEMENTAL_INVOCATION", Language::En) => "Elemental Invocation",
        ("ELEMENTAL_INVOCATION", Language::Ru) => "Призыв стихий",
        ("STEALTH", Language::En) => "Stealth",
        ("STEALTH", Language::Ru) => "Маскировка",
        ("BACON_RALLY", Language::En) => "Rally",
        ("BACON_RALLY", Language::Ru) => "Сбор",
        (_, Language::En) => "Effect",
        (_, Language::Ru) => "Эффект",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_paths_and_cache_names_are_locale_aware() {
        assert_eq!(
            hsjson_render_paths("BG23_318", Language::En),
            vec![
                "/v1/bgs/latest/enUS/512x/BG23_318.png",
                "/v1/render/latest/enUS/512x/BG23_318.png",
            ]
        );
        assert_eq!(
            hsjson_render_paths("BG23_318", Language::Ru),
            vec![
                "/v1/bgs/latest/ruRU/512x/BG23_318.png",
                "/v1/render/latest/ruRU/512x/BG23_318.png",
                "/v1/bgs/latest/enUS/512x/BG23_318.png",
                "/v1/render/latest/enUS/512x/BG23_318.png",
            ]
        );
        assert_eq!(
            hsjson_render_paths("BG23_318_G_triple", Language::Ru),
            vec![
                "/v1/bgs/latest/ruRU/512x/BG23_318_G_triple.png",
                "/v1/bgs/latest/enUS/512x/BG23_318_G_triple.png",
            ]
        );
        assert_eq!(
            render_cache_filename("BG23_318", Language::En),
            "BG23_318.png"
        );
        assert_eq!(
            render_cache_filename("BG23_318", Language::Ru),
            "ruRU_BG23_318.png"
        );
    }

    #[test]
    fn blizzard_urls_and_plurals_format_cleanly() {
        assert_eq!(
            blizzard_card_url(81475, Language::Ru),
            "https://hearthstone.blizzard.com/ru-ru/battlegrounds/81475"
        );
        assert_eq!(
            blizzard_card_url(81475, Language::En),
            "https://hearthstone.blizzard.com/en-us/battlegrounds/81475"
        );
        assert_eq!(
            hsjson_cards_url(Language::Ru),
            "https://api.hearthstonejson.com/v1/latest/ruRU/cards.json"
        );

        assert_eq!(ru_plural(1, "матч", "матча", "матчей"), "матч");
        assert_eq!(ru_plural(2, "матч", "матча", "матчей"), "матча");
        assert_eq!(ru_plural(5, "матч", "матча", "матчей"), "матчей");
        assert_eq!(ru_plural(11, "матч", "матча", "матчей"), "матчей");
        assert_eq!(ru_plural(21, "матч", "матча", "матчей"), "матч");
        assert_eq!(ru_plural(24, "матч", "матча", "матчей"), "матча");
    }
}
