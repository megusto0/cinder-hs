"""Build the offline token assets from the supplied Almanac ZIP (requires Pillow)."""

import argparse
import json
from io import BytesIO
from pathlib import Path
from zipfile import ZipFile

from PIL import Image


ASSETS = Path(__file__).resolve().parent / "tokens"
CHROME = "webapp/public/assets/hsbg/ui"


def import_chrome(source: ZipFile) -> None:
    layers = (
        "border",
        "border-golden",
        "taunt",
        "taunt-golden",
        "reborn",
        "reborn-golden",
        "divine-shield",
        "venomous",
        "deathrattle",
    )
    names = [f"minion-{layer}" for layer in layers]
    names.extend(f"tier-{tier}" for tier in range(1, 8))
    for name in names:
        with Image.open(BytesIO(source.read(f"{CHROME}/{name}.png"))) as image:
            image = image.convert("RGBA")
            if name in {"minion-venomous", "minion-deathrattle"}:
                # Detach the symbols from their original, overlapping bottom-center layers.
                image = image.crop(image.getchannel("A").getbbox())
            image.thumbnail((180, 210), Image.Resampling.LANCZOS)
            image.save(ASSETS / f"{name}.png", optimize=True)


def import_portraits(source: ZipFile) -> None:
    manifest = json.loads(source.read("webapp/src/data/card-assets.json"))
    entries = set(source.namelist())
    portraits = {}
    cards = {}
    with (ASSETS / "portraits.bin").open("wb") as output:
        for card_id, card in sorted(manifest["byId"].items()):
            if card.get("type") != "minion":
                continue
            record = {"name": card["name"]}
            if 1 <= (card.get("tier") or 0) <= 7:
                record["tier"] = card["tier"]
            path = card.get("portraitPath", "")
            entry = "webapp/public" + path
            if path.startswith("/assets/hsbg/cards/") and entry in entries:
                if entry not in portraits:
                    with Image.open(BytesIO(source.read(entry))) as image:
                        image = image.convert("RGB")
                        if image.height > image.width:
                            # The supplied full-card fallbacks have an upper art window.
                            width, height = image.size
                            image = image.crop((
                                round(width * .22), round(height * .083),
                                round(width * .79), round(height * .46),
                            ))
                        image = image.resize((112, 112), Image.Resampling.LANCZOS)
                        start = output.tell()
                        image.save(output, "JPEG", quality=84, optimize=True)
                        portraits[entry] = (start, output.tell())
                record["portrait"] = portraits[entry]
            cards[card_id] = record
    (ASSETS / "portraits.json").write_text(
        json.dumps(cards, ensure_ascii=False, separators=(",", ":")) + "\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    ASSETS.mkdir(exist_ok=True)
    with ZipFile(parser.parse_args().archive) as source:
        import_chrome(source)
        import_portraits(source)
