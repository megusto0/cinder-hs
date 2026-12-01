#!/usr/bin/env python3
"""Classify every Battlegrounds card in a HearthstoneJSON cards.json by combat relevance.

Output: TSV `id  type  class  name  reason`, where class is `combat` (the card can change a
fight that already started) or `no_combat_effect` (no text, recruit-only text, or stats and
keywords that the log already shows as tags). The classifier is deliberately conservative:
when unsure it says `combat`, so the tracker warns instead of trusting a guess.

Usage: combat_relevance.py cards.json out.tsv
"""
import json, re, sys, collections

STRONG = [r'start of combat', r'deathrattle', r'\bavenge', r'\brall(?:y|ies)\b', r'\battacks\b', r'\bdies\b',
          r'\bdie\b', r'\bdied\b', r'\bin combat\b', r'\bduring combat\b', r'\bcombat\b', r'\boverkill',
          r'\bfrenzy', r'\bkills?\b', r'\bdestroy', r'lose(s)? divine shield', r'\bimmune\b', r'\bsurvives?\b',
          r'\bwhen(ever)? .*?(is|are) summoned', r'after .*?summon', r'\bwhenever\b',
          r'takes \d+ hits', r'when(ever)? you have space']
WEAK = [r'\breborn\b', r'damage', r'summon', r'\btaunt\b', r'divine shield', r'venomous', r'poisonous',
        r'windfury', r'cleave', r'stealth', r'\bhave \+', r'\bhas \+', r'\bhealth\b']
RECRUIT = [r'\bgive\b', r'until next turn', r'battlecry', r'end of (your )?turn', r'start of your turn',
           r'\bbuy', r'\bsell', r'refresh', r'\bgold\b', r'tavern', r'discover', r'\bplay(ed)?\b',
           r'\bcast', r'spellcraft', r'magnetic', r'choose one', r'\bget (a|an|\d)', r'\bshop\b',
           r'upgrade', r'\btriple', r'\bfreeze', r'\bfrozen', r'\bcosts?\b', r'\bhand\b', r'\bspend',
           r'\breroll', r'\bguess', r'\badd (a|an|\d)', r'\bdiscard(?:ed|ing|s)?\b', r'\bpass(?:es|ed|ing)?\b']
# Strong words that only describe a card in a recruit clause ("Discover a Deathrattle minion").
DESCRIPTORS = {r'deathrattle', r'\bavenge', r'\brall(?:y|ies)\b', r'\bwhenever\b', r'\bdie\b', r'\bkills?\b',
               r'\bdestroy', r'\bcombat\b'}
SOFT_RECRUIT = {r'\bgive\b', r'until next turn'}
OUTCOME_ONLY = [r'after (each |this |the |your |a )?combat', r'win (your |their )?next combat',
                r'(if|whether) you win', r'(last|previous) combat', r'outside (of )?combat',
                r'permanently keep.*$']
KEYWORDS = r'(taunt|divine shield|reborn|stealth|venomous|poisonous|windfury|cleave)'
# Reviewed by hand: lobby-wide bookkeeping enchantments.
OVERRIDES = {
    # Recruit-only rewards and bookkeeping entities that contain combat vocabulary but cannot
    # alter a fight after the first attack snapshot.
    'BG28_HERO_400p2': ('no_combat_effect', 'Lucky Roll / Snake Eyes (Recruit phase)'),
    'BG28_520e3': ('no_combat_effect', 'taunt removal already present in logged tags'),
    'BG25_016e2': ('no_combat_effect', 'taunt removal already present in logged tags'),
    'BG36_MidGameEffect_000t12e': ('no_combat_effect', 'reborn already present in logged tags'),
    'BG36_MidGameEffect_000t16e': ('start_of_combat', "Start of Combat: Trigger this minion's Deathrattles (finished before first attack)"),
    'BG27_556': ('start_of_combat', 'Start of Combat creates BG27_556pe which carries the space-summon effect'),
    'BG27_556_G': ('start_of_combat', 'Start of Combat creates BG27_556pe which carries the space-summon effect'),
    'EDR_100t13e': ('no_combat_effect', "Harpy's Talons keywords already present in logged tags"),
    'BG29_813e': ('no_combat_effect', 'post-combat bookkeeping (Persistent Poet)'),
    # Keep Persistent Poet as `combat` so sim_coverage preserves its `trigger_after_combat_only` parity.
    'BG29_813': ('combat', 'adjacent dragons permanently keep bonus keywords and stats gained in combat.'),
    'BG29_813_G': ('combat', 'adjacent dragons permanently keep bonus keywords and double stats gained in combat.'),
    'BG32_MagicItem_415': ('combat', 'avenge (2): trigger a friendly battlecry.'),
    'BG32_MagicItem_803': ('combat', 'macaws trigger left-most battlecry in combat.'),
    'BG32_MagicItem_274': ('combat', 'bristlebachs play blood gems on all friendly minions in combat.'),
    'BG36_MagicItem_215': ('combat', 'dragons battlecries triggered in combat trigger an extra time.'),
    'BG_LOE_077': ('combat', 'battlecries triggered in combat trigger twice.'),
    'TB_BaconUps_045': ('combat', 'battlecries triggered in combat trigger three times.'),
    'BG27_Reward_802': ('combat', 'battlecries triggered in combat trigger an extra time.'),
    # Deities can be on the board in combat after they awaken.
    'BGDUO_701': ('combat', "rally: give your team's deities +4/+4."),
    'BGDUO_701_G': ('combat', "rally: give your team's deities +8/+8."),
    # Hopebringer shield loss only permanently upgrades its future Start of Combat buff (verified in Power_old.log).
    'BG36_364': ('start_of_combat', 'Start of Combat: Give your minions +4/+3 (improvements apply to future SoC)'),
    'BG36_364_G': ('start_of_combat', 'Start of Combat: Give your minions +8/+6 (improvements apply to future SoC)'),
    # SoC triggers that grant Recruit-value Deathrattle enchantments finish before the first attack.
    'BG30_MagicItem_411': ('start_of_combat', 'Start of Combat: Give your Quilboar "Deathrattle: Get 2 Blood Gems."'),
    'BG30_MagicItem_917': ('start_of_combat', 'Start of Combat: Give your Naga "Deathrattle: Get a random Spellcraft spell."'),
    'BG36_MagicItem_417t': ('no_combat_effect', 'outside combat stat tracking (Recruit phase)'),
    'BG36_MagicItem_417te': ('no_combat_effect', 'outside combat stat tracking (Recruit phase)'),
    'BG36_MagicItem_450': ('no_combat_effect', 'Fishbait only spawns in the Tavern (Recruit phase)'),
    # Hero Health/damage taken does not change during a fight, so logged stats already include this.
    'BG36_372': ('no_combat_effect', 'stats depend on hero health, which is fixed in combat (logged as tags)'),
    'BG36_372_G': ('no_combat_effect', 'stats depend on hero health, which is fixed in combat (logged as tags)'),
    'BG37_007': ('no_combat_effect', 'stats depend on hero damage taken this game, fixed in combat (logged as tags)'),
    'BG37_007_G': ('no_combat_effect', 'stats depend on hero damage taken this game, fixed in combat (logged as tags)'),
    # Recruit-phase hero powers and lobby rules whose text mentions combat words.
    'TB_BaconShop_HP_068': ('no_combat_effect', 'locks a Tavern card in hand (Recruit phase)'),
    'BG28_HERO_400p': ('no_combat_effect', 'gold roll (Recruit phase)'),
    'BG23_HERO_306p': ('no_combat_effect', 'Discover after combat (Recruit phase)'),
    'TB_BaconShop_HP_065': ('no_combat_effect', 'counts attacks; the reward is a Recruit-phase discount'),
    'TB_BaconShop_HP_036': ('no_combat_effect', 'counts damage; the portal opens in the Recruit phase'),
    'BG22_HERO_007p': ('no_combat_effect', 'conquest progress; rewards come in the Recruit phase'),
    'BG27_Anomaly_714': ('no_combat_effect', 'hero Health at game start and after deaths'),
    'BG24_Reward_138': ('no_combat_effect', 'gives a card after combat'),
    'TB_BaconShop_HP_105': ('no_combat_effect', 'Start-of-Game summon only; Fish token carries the combat effect'),
    # Cleanup: Flaming Enforcer is Recruit end-of-turn only.
    'BG35_MagicItem_156': ('no_combat_effect', 'Flaming Enforcer is Recruit end-of-turn only'),
    # Golden Tarecgosa doubles combat stats gained in combat (normal Tarecgosa only keeps after combat).
    'BG21_015_G': ('combat', 'doubles stats gained in combat'),
    # Combat Hero Power / Tavern spell multipliers.
    'BG30_MagicItem_804': ('combat', 'doubles combat Hero Power triggers'),
    'BG28_Reward_501': ('combat', 'doubles in-combat Tavern spell casts'),
    # In-combat Tavern spell cast payoffs and scalers (base + golden/token pairs).
    'BG27_005': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG27_005_G': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG28_741': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG28_741_G': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG32_MagicItem_283': ('combat', 'modifies Charging Czarina in-combat spell payoff'),
    'BG34_692': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG34_692_G': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG36_108': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG36_108_G': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG36_MagicItem_402': ('combat', 'modifies Vicious Mindslasher in-combat spell payoff'),
    'BG36_111': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG36_111_G': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG35_921': ('combat', 'scales dynamically with Tavern spells cast in combat'),
    'BG35_921_G': ('combat', 'scales dynamically with Tavern spells cast in combat'),
    'BG33_924': ('combat', 'Rally buffs Tavern spells including in-combat casts'),
    'BG33_924_G': ('combat', 'Rally buffs Tavern spells including in-combat casts'),
    'BG32_880': ('combat', 'Deathrattle buffs Tavern spells including in-combat casts'),
    'BG32_880_G': ('combat', 'Deathrattle buffs Tavern spells including in-combat casts'),
    'BG36_104': ('combat', 'Deathrattle buffs Tavern spells including in-combat casts'),
    'BG36_104_G': ('combat', 'Deathrattle buffs Tavern spells including in-combat casts'),
    'BG35_341': ('combat', 'aura buffs in-combat Tavern spells'),
    'BG35_341_G': ('combat', 'aura buffs in-combat Tavern spells'),
    'BG32_341': ('combat', 'aura buffs in-combat Tavern spells'),
    'BG32_341_G': ('combat', 'aura buffs in-combat Tavern spells'),
    'BG35_883': ('combat', 'aura buffs in-combat Tavern spells'),
    'BG35_883_G': ('combat', 'aura buffs in-combat Tavern spells'),
    'BG30_MagicItem_547': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG30_MagicItem_547t': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG35_MagicItem_710': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG32_MagicItem_281': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG36_MagicItem_404': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG36_MagicItem_404t': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG32_MagicItem_893': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG36_MagicItem_820': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG30_MagicItem_422': ('combat', 'aura buffs in-combat Tavern spells'),
    'BG30_MagicItem_422t': ('combat', 'aura buffs in-combat Tavern spells'),
    'BG36_MagicItem_211': ('combat', 'triggers on in-combat Tavern spell cast'),
    'BG35_MagicItem_922': ('combat', 'triggers on in-combat spell cast'),
    'BG32_MagicItem_270': ('combat', 'Avenge buffs Tavern spells including in-combat casts'),
    'BG32_MagicItem_270t': ('combat', 'Avenge buffs Tavern spells including in-combat casts'),
    # Mid-combat hand-buffs & card-generating combat cards (base + golden pairs + Trinkets).
    'BG27_023': ('combat', 'mid-combat hand buff'),
    'BG27_023_G': ('combat', 'mid-combat hand buff'),
    'BG29_300': ('combat', 'mid-combat hand buff'),
    'BG29_300_G': ('combat', 'mid-combat hand buff'),
    'BG27_513': ('combat', 'mid-combat hand buff on kill'),
    'BG27_513_G': ('combat', 'mid-combat hand buff on kill'),
    'BG20_101': ('combat', 'card-generating combat trigger'),
    'BG20_101_G': ('combat', 'card-generating combat trigger'),
    'BG36_854': ('combat', 'card-generating combat trigger'),
    'BG36_854_G': ('combat', 'card-generating combat trigger'),
    'BG34_171': ('combat', 'card-generating combat trigger'),
    'BG34_171_G': ('combat', 'card-generating combat trigger'),
    'BG32_820': ('combat', 'card-generating combat trigger'),
    'BG32_820_G': ('combat', 'card-generating combat trigger'),
    'BG36_103': ('combat', 'card-generating combat trigger'),
    'BG36_103_G': ('combat', 'card-generating combat trigger'),
    'BG33_822': ('combat', 'card-generating combat trigger'),
    'BG33_822_G': ('combat', 'card-generating combat trigger'),
    'BG36_242': ('combat', 'card-generating Rally trigger'),
    'BG36_242_G': ('combat', 'card-generating Rally trigger'),
    'BG34_319': ('combat', 'card-generating Deathrattle and Rally trigger'),
    'BG34_319_G': ('combat', 'card-generating Deathrattle and Rally trigger'),
    'BG32_324': ('combat', 'card-generating Avenge trigger'),
    'BG32_324_G': ('combat', 'card-generating Avenge trigger'),
    'BG36_848': ('combat', 'card-generating Avenge trigger'),
    'BG36_848_G': ('combat', 'card-generating Avenge trigger'),
    'BG30_MagicItem_545': ('combat', 'Avenge card-generating combat Trinket'),
    'BG30_MagicItem_981': ('combat', 'death-triggered card-generating combat Trinket'),
    'BG32_MagicItem_171': ('combat', 'Divine Shield loss card-generating combat Trinket'),
    'BG36_MagicItem_217': ('combat', 'Reborn card-generating combat Trinket'),
    # Lethal prevention, tribe-override auras, and Combat Secrets.
    'BG27_Anomaly_575': ('combat', 'Eleventh Hour prevents fatal hero damage in combat'),
    'BG35_MagicItem_820': ('combat', 'Safety Patch casts Ice Block to prevent fatal hero damage'),
    'BG31_Anomaly_112': ('combat', 'Incubation Mutation gives typeless minions all types in combat'),
    'BG33_Anomaly_005': ('combat', 'Colorful Camaraderie gives Buddies all types in combat'),
    'TB_Bacon_Secrets_07': ('combat', 'Autodefense Matrix combat Secret'),
    'TB_Bacon_Secrets_12': ('combat', 'Ice Block combat Secret prevents fatal hero damage'),
    # Phase 2 non-shop combat entities (Hero/Trinket spawns & Dark Gift combat enchantments).
    'BG31_HERO_802pt7': ('combat', 'Mothership Avenge trigger'),
    'BG31_HERO_802pt7_G': ('combat', 'Mothership Avenge trigger'),
    'BG34_Giant_330': ('combat', 'Timewarped Radio Star Deathrattle trigger'),
    'BG34_Giant_330_G': ('combat', 'Timewarped Radio Star Deathrattle trigger'),
    'BG36_MidGameEffect_000t3': ('combat', 'Charisma Rally trigger'),
    'BG36_MidGameEffect_000t3e2': ('combat', 'Charisma Rally trigger'),
    'BG36_MidGameEffect_000t5': ('combat', 'Mystic Essence Deathrattle trigger'),
    'BG36_MidGameEffect_000t5e2': ('combat', 'Mystic Essence Deathrattle trigger'),
    'BG36_MidGameEffect_000t80': ('combat', 'Consanguinity Rally trigger'),
    'BG36_MidGameEffect_000t80e': ('combat', 'Consanguinity Rally trigger'),
    'BG36_MidGameEffect_000t30': ('combat', 'Spell Siphon scales dynamically with Tavern spells cast'),
    'BG36_MidGameEffect_000t30e': ('combat', 'Spell Siphon scales dynamically with Tavern spells cast'),
    'BG36_MidGameEffect_000t30t': ('combat', 'Spell Siphon scales dynamically with Tavern spells cast'),
    'BG36_MidGameEffect_000t30te': ('combat', 'Spell Siphon scales dynamically with Tavern spells cast'),
}

# Text for these entities describes a recruit-phase action or a permanent reward.  The
# combat words in their text must not make a recorded first-attack snapshot unsupported.
RECRUIT_ONLY_IDS = {
    base
    for base in (
        'BGDUO_115', 'BGDUO_117', 'BGDUO_700', 'BG26_525', 'BGDUO31_212', 'BG36_206',
        'BG21_004', 'BG26_523', 'BG26_149', 'TB_BaconShop_HERO_34_Buddy',
        'BG20_HERO_301_Buddy', 'TB_BaconShop_HERO_15_Buddy', 'BG26_HERO_102_Buddy',
        'TB_BaconShop_HERO_60_Buddy', 'BG32_MagicItem_204', 'BG36_MagicItem_417',
        'BG30_MagicItem_541', 'BG32_MagicItem_276', 'BGDUO_MagicItem_004',
        'BG35_MagicItem_433', 'BG36_MagicItem_801', 'BG36_MagicItem_362',
        'BG35_MagicItem_300', 'BG30_MagicItem_709'
    )
}
RECRUIT_ONLY_IDS.update(f'{card_id}_G' for card_id in tuple(RECRUIT_ONLY_IDS)
                       if card_id.startswith(('BGDUO_', 'BGDUO31_', 'BG26_', 'BG21_', 'BG36_', 'TB_BaconShop_', 'BG20_HERO_')))
RECRUIT_ONLY_IDS.update({'BG35_MagicItem_300t', 'BG30_MagicItem_709t'})

def clean(text):
    text = re.sub(r'<[^>]+>', '', text or '')
    text = text.replace('\n', ' ').replace('[x]', '').replace('$', '').replace('#', '')
    text = re.sub(r'\{[^}]*\}', 'N', text)
    return re.sub(r'\s+', ' ', text).strip()

def keyword_only(text):
    rest = re.sub(r'[+-]?(\d+|n)/[+-]?(\d+|n)', ' ', text)
    rest = re.sub(r'[+-]?(\d+|n) (attack|health)', ' ', rest)
    rest = re.sub(r'increased (stats|attack|health)', ' ', rest)
    rest = re.sub(KEYWORDS, ' ', rest)
    rest = re.sub(r'\b(and|has|have|with|gains?|this minion)\b|[,.!:;()]', ' ', rest)
    return not rest.strip()

def static_enchantment_only(text):
    # Enchantments whose entire text is stats, keywords, keyword removals, stat swaps,
    # or "+0/+0 for this combat only." are already reflected in entity tags.
    cleaned = re.sub(r'\bfor this combat only\b|\buntil next turn\b', ' ', text)
    cleaned = re.sub(r'\b(?:attack and )?health set to [+-]?(?:\d+|n)\b', ' ', cleaned)
    cleaned = re.sub(r'\bstats set to [+-]?(?:\d+|n)/[+-]?(?:\d+|n)\b', ' ', cleaned)
    cleaned = re.sub(r'\battack and health swapped\b', ' ', cleaned)
    cleaned = re.sub(r'\bincreased (?:stats|attack and health|attack|health)\b', ' ', cleaned)
    cleaned = re.sub(r'\bno longer has\b|\bhas been removed\b', ' ', cleaned)
    return keyword_only(cleaned)

def classify(card):
    if card['id'] in OVERRIDES:
        return OVERRIDES[card['id']]
    if card['id'] in RECRUIT_ONLY_IDS:
        return 'no_combat_effect', 'recruit-only card text'
    kind = card.get('type', '')
    text = clean(card.get('text')).lower()
    if not text:
        return 'no_combat_effect', 'no rules text'
    if kind == 'ENCHANTMENT' and static_enchantment_only(text):
        return 'no_combat_effect', 'stats and keywords only (logged as tags)'
    if kind == 'SPELL' and text.startswith('quest:'):
        return 'no_combat_effect', 'uncompleted quest progress tracker'
    use_weak = kind not in ('HERO_POWER', 'HERO')
    # A Tavern spell is cast in the Recruit phase; its stats are logged as tags. Only a part that
    # waits for combat can change a fight.
    if kind == 'BATTLEGROUND_SPELL' and not re.search(
            r'in combat|next combat|this combat|when you have space|start of combat|deathrattle|avenge|rally', text):
        return 'no_combat_effect', 'Tavern spell cast in the Recruit phase'
    if kind == 'BATTLEGROUND_ANOMALY' and re.search(r'your hero takes fatal damage', text):
        return 'no_combat_effect', 'hero fatal damage rule outside minion fight'
    # Activate is a Recruit-phase action and always ends the text.
    had_activate = bool(re.search(r'\bactivate \(\d+\):', text))
    text = re.sub(r'\bactivate \(\d+\):.*$', ' ', text).strip()
    # Parenthetical per-combat frequency limits modify the preceding clause; alone they are not a combat effect.
    text = re.sub(r'\(\s*(?:(?:\d+|n)\s+times|once)\s+per\s+combat\.?\s*\)', ' ', text).strip()
    if not text:
        return 'no_combat_effect', 'recruit-only text (Activate)'
    raw_clauses = [c.strip() for c in re.split(r'(?<=[.!?])\s+|\s*\(\s*(?!\d+\))', text) if c.strip()]
    # Ignore bare innate keyword/stat clauses when the card also has mechanical or Activate clauses
    # (e.g. "Divine Shield. Start of Combat: ..." or "Taunt. At the end of your turn...").
    has_other_mech = had_activate or any(
        not keyword_only(c) and any(re.search(p, c) for p in STRONG + RECRUIT)
        for c in raw_clauses
    )
    clauses = [c for c in raw_clauses if not (has_other_mech and keyword_only(c))]
    combat_clauses = []
    for clause in clauses:
        for pattern in OUTCOME_ONLY:
            clause = re.sub(pattern, ' outcome ', clause)
        strong = [p for p in STRONG if re.search(p, clause)]
        # "After/Whenever/Once X, Y" is a trigger; recruit triggers are dropped by recruit_effect.
        if re.match(r'(' + KEYWORDS + r'[ ,.]*)*(after|whenever|once(?! per)|when)\b', clause):
            strong.append('trigger')
        weak = [p for p in WEAK if re.search(p, clause)] if use_weak else []
        recruit = [p for p in RECRUIT if re.search(p, clause)]
        triggered = ('trigger' in strong or
                     re.match(r'((?:' + KEYWORDS + r'|magnetic)[ ,.]*)*'
                              r'(?:battlecry(?:,\s*and|\s+and|,)?\s+)?'
                              r'(avenge \(\d+\)|deathrattle|rally)'
                              r'(?:(?:,\s*and|\s+and|,)\s*(?:avenge|deathrattle|rally)(?: \(\d+\))?)*:', clause))
        if (not triggered and any(p not in SOFT_RECRUIT for p in recruit)
                and all(p in DESCRIPTORS for p in strong)):
            strong = []
        if (strong or (weak and not recruit)) and not recruit_effect(clause):
            combat_clauses.append(clause)
    if not combat_clauses:
        return 'no_combat_effect', 'recruit-only text'
    if all(soc_only(clause) for clause in combat_clauses):
        return 'start_of_combat', combat_clauses[0][:100]
    return 'combat', next(c for c in combat_clauses if not soc_only(c))[:100]

# Effects aimed at the hand, the Tavern, later turns or the hero's Health after combat. They
# may trigger in combat but cannot change this fight's board or its damage.
HAND_TARGET = [r'(in|to|from) your hand', r'in the tavern', r'tavern spells?', r'your (next|future)',
               r'refresh', r'\breplace this', r'\brewind', r'this turn', r'future ', r'\btavern',
               r'\bgold\b', r'\bcost', r'upgrad']
COMBAT_VERBS = [r'\bsummon', r'\bdeal', r'\bdestroy', r'\battack', r'\bdamage', r'\bkill', r'reborn',
                r'divine shield', r'\btaunt', r'\bsteal']
RECRUIT_TRIGGER = [r'\bcast\b', r'\bbuy', r'\bsell', r'\bplay(?!ed on\b)', r'refresh', r'\bspend', r'\bactivate',
                   r'tavern', r'\btriple', r'\bdiscover', r'\bdiscard', r'\bpass(?:es|ed|ing)?\b']

COMBAT_TARGET = [r'\bboard\b', r'\byour minions\b', r'\bfriendly\b', r'\badjacent', r'\benemy']
GAIN_CARD = r'\b(get|discover)\b|\badd (?!\+)'

def recruit_effect(clause):
    clause = re.sub(r'^(' + KEYWORDS + r'[ ,.]*)+', '', clause)
    if clause.startswith('start of combat'):
        return False
    if ':' in clause:
        trigger, effect = clause.rsplit(':', 1)
    elif re.match(r'(after|whenever|once|when)\b', clause) and ',' in clause:
        trigger, effect = clause.split(',', 1)
    else:
        return False
    effect = effect.strip()
    if any(re.search(p, trigger) for p in RECRUIT_TRIGGER):
        return True
    if re.search(r'\bsummon', effect):
        return False
    if re.search(GAIN_CARD, effect):
        return True
    if any(re.search(p, effect) for p in COMBAT_TARGET):
        return False
    if any(re.search(p, effect) for p in HAND_TARGET):
        return True
    return False

# Effects that resolve completely during Start of Combat, so a board captured at the first
# attack already shows their result. Anything that keeps acting later stays `combat`.
LASTING = [r'\bwhenever\b', r'\bafter\b', r'\bavenge', r'deathrattle\s*:',
           r'\bcop(?:y|ies)\b.*?(?:deathrattle|rall)', r'\brall(?:y|ies)?\s*:',
           r'\bdies\b', r'\bdie\b', r'\bdied\b', r'\bkills?\b', r'this combat',
           r'rest of (the )?combat', r'when(ever)? you have space',
           r'attacks? (immediately|first|twice)', r'immediately attack', r'\boverkill', r'\bfrenzy',
           r'\bsurvives?\b', r'lose(s)? divine shield', r'\bwhen\b', r'\bbattle', r'reborn with', r'magneti']

def soc_only(clause):
    clause = re.sub(r'^(' + KEYWORDS + r'[ ,.]*)+', '', clause)
    clause = re.sub(r'^battlecry and\s+', '', clause)
    return clause.startswith('start of combat') and not any(re.search(p, clause) for p in LASTING)

def is_battlegrounds(card):
    return (card.get('set') == 'BATTLEGROUNDS' or card.get('isBattlegroundsPoolMinion')
            or card.get('isBattlegroundsPoolSpell') or card.get('isBattlegroundsBuddy'))

if __name__ == '__main__':
    cards = json.load(open(sys.argv[1], encoding='utf-8'))
    by_dbf = {c['dbfId']: c['id'] for c in cards if 'dbfId' in c and 'id' in c}
    for card in cards:
        if card['id'] in RECRUIT_ONLY_IDS and card.get('battlegroundsPremiumDbfId') in by_dbf:
            RECRUIT_ONLY_IDS.add(by_dbf[card['battlegroundsPremiumDbfId']])
    rows = []
    seen_ids = set()
    for card in cards:
        # Some Battlegrounds effects reuse enchantments from constructed sets.
        if not is_battlegrounds(card) and not (card.get('type') == 'ENCHANTMENT' and card['id'].startswith(('EDR_', 'BG'))):
            continue
        label, reason = classify(card)
        seen_ids.add(card['id'])
        rows.append((card['id'], card.get('type', ''), label, card.get('name', ''), reason))
    for card_id, (label, reason) in OVERRIDES.items():
        if card_id not in seen_ids:
            kind = 'ENCHANTMENT' if card_id.endswith('e') else 'OTHER'
            rows.append((card_id, kind, label, card_id, reason))
    # `<id>_s` entities carry a Start of Combat hero power while it resolves.
    classes = {row[0]: row[2] for row in rows}
    rows = [(i, k, 'start_of_combat', n, r + ' (Start of Combat instance)')
            if i.endswith('_s') and classes.get(i[:-2]) == 'start_of_combat' and c == 'combat'
            else (i, k, c, n, r) for (i, k, c, n, r) in rows]
    rows.sort()
    with open(sys.argv[2], 'w', encoding='utf-8', newline='\n') as output:
        output.write('# id\ttype\tclass\tname\treason\n')
        for row in rows:
            output.write('\t'.join(field.replace('\t', ' ') for field in row) + '\n')
    print(collections.Counter((row[1], row[2]) for row in rows))
