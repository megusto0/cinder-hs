"""Stage a pinned 37.2 HearthstoneJSON catalog pair for review before replacing assets."""

import argparse
import json
import subprocess
from pathlib import Path


API = "https://api.hearthstonejson.com/v1"
LOCALES = ("enUS", "ruRU")
# Stable card and DBF IDs published in Blizzard's 37.2 preview artwork.
PREVIEW_CARDS = {
    "BG37_001": 134513,  # Obsessive Artisan
    "BG37_005": 134521,  # Hardy Felhound
    "BG37_006": 134523,  # Nonchalant Napper
    "BG37_016": 134543,  # Effusive Dancer
    "BG37_324": 136112,  # Loti, Devilsaur Form
}


def fetch_catalog(build, locale):
    response = subprocess.run(
        ["curl", "--fail", "--silent", "--show-error", "--location", "--max-time", "45",
         f"{API}/{build}/{locale}/cards.json"],
        capture_output=True,
        check=True,
    )
    return json.loads(response.stdout)


def battlegrounds_catalog(cards):
    # Retain historical Battlegrounds rows as well as the new pool.
    return [
        card for card in cards
        if card.get("set") == "BATTLEGROUNDS"
        or card["id"].startswith(("BG", "TB_Bacon", "Bacon_"))
    ]


def validate_pair(catalogs):
    season_ids = {}
    for locale, cards in catalogs.items():
        lookup = {card["id"]: card for card in cards if card["id"].startswith("BG37_")}
        for card_id, dbf_id in PREVIEW_CARDS.items():
            card = lookup.get(card_id, {})
            if card.get("dbfId") != dbf_id or not card.get("name"):
                raise ValueError(f"{locale}: missing or mismatched preview card {card_id}")
        season_ids[locale] = {card_id: card.get("dbfId") for card_id, card in lookup.items()}
    if season_ids["enUS"] != season_ids["ruRU"]:
        raise ValueError("The two locales disagree on the BG37 ID/DBF inventory")
    return len(season_ids["enUS"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", type=int, help="BuildNumber observed in the live 37.2 Power.log")
    parser.add_argument("output", type=Path, help="New staging directory")
    args = parser.parse_args()
    if args.build <= 255790:
        parser.error("the build must be newer than the recorded Season 14 build")
    if args.output.exists():
        parser.error("choose a new staging directory")
    try:
        catalogs = {locale: battlegrounds_catalog(fetch_catalog(args.build, locale)) for locale in LOCALES}
        season_count = validate_pair(catalogs)
    except (OSError, ValueError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f"Catalog staging aborted: {exc}\n")
    args.output.mkdir(parents=True)
    for locale, cards in catalogs.items():
        suffix = "" if locale == "enUS" else f"_{locale}"
        path = args.output / f"cards_snapshot{suffix}.json"
        path.write_text(json.dumps(cards, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    print(f"Staged build {args.build} with {season_count} BG37 rows in each locale.")


if __name__ == "__main__":
    main()
