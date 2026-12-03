"""Remappe les tables de données indexées par la palette vers la palette 1.26.60 (protocole 2225).

Les tables `data/block_break.json`, `data/block_drops_bds.json` et `data/block_liquid.json`
sont indexées par les runtime IDs de la palette **1.26.50** (22 091 états). La palette
**1.26.60** n'en est pas un préfixe : des états sont insérés à partir de l'ID 6673
(`redstone_wire` 16→1296, `chorus_plant` 1→64, `fire` 16→512) et trois blocs apparaissent
(`disc_press` 4, `ice_crystal` 6, `icicle` 20), pour 23 960 états au total.

La correspondance ancien→nouveau runtime ID est celle du tableau `1.26.50` de
`crates/mc-rs-server/src/world/palette_migration_data.rs`, généré par
`cargo run -p mc-rs-server --bin generate_data_migrations` pour la palette courante
(c'est la même table que celle appliquée aux mondes sauvegardés).

Règles de remplissage des états nouveaux :

- états nouveaux d'un bloc existant (`redstone_wire`, `chorus_plant`, `fire`) : ils héritent
  du profil / des propriétés du **premier état 1.26.50 du même nom** (le comportement de
  cassage et les propriétés liquides ne dépendent pas de ces états) ;
- blocs entièrement nouveaux : aucun relevé PMMP/BDS n'existe en 1.26.50. Faute de référence,
  ils réutilisent un profil voisin — `minecraft:ice` pour `ice_crystal` et `icicle`,
  `minecraft:stone` pour `disc_press` — jusqu'à un relevé BDS 1.26.60. Les entrées BDS drops
  de ces états restent à -1 (pas de relevé).

Usage :

    python scripts/dev/remap_data_tables_2225.py --old-palette <block_states_1.26.50.nbt>

`--old-palette` est la palette dragonfly v0.11.5 `server/world/block_states.nbt`
(22 091 états, empreinte 0x6bb0d08a176679e9). `--dry-run` n'écrit rien.
"""

import argparse
import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bds_palette as bp  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "crates" / "mc-rs-server" / "data"
MIGRATIONS = ROOT / "crates" / "mc-rs-server" / "src" / "world" / "palette_migration_data.rs"
CURRENT_PALETTE = DATA / "canonical_block_states.nbt"

# Profil de repli pour les blocs absents de toute palette antérieure.
NEW_BLOCK_FALLBACK = {
    "minecraft:ice_crystal": "minecraft:ice",
    "minecraft:icicle": "minecraft:ice",
    "minecraft:disc_press": "minecraft:stone",
}


def load_palette(path: Path) -> list[tuple[str, tuple]]:
    """(nom, états triés) par runtime ID, dans l'ordre du fichier."""
    reader = bp._Reader(path.read_bytes())
    out = []
    while reader.pos < len(reader.data):
        tag = reader.byte()
        reader.string()
        _, root = reader.payload(tag)
        states = tuple(sorted(root["states"][1].items()))
        out.append((root["name"][1], states))
    return out


def load_12650_mapping() -> list[int]:
    """Table `label: "1.26.50"` de `PALETTE_MIGRATIONS` : ancien ID → ID courant."""
    src = MIGRATIONS.read_text(encoding="utf-8")
    match = re.search(
        r'label:\s*"1\.26\.50".*?table:\s*&\[(.*?)\]', src, re.S
    )
    if not match:
        sys.exit("tableau 1.26.50 introuvable dans palette_migration_data.rs")
    return [int(x) for x in re.findall(r"-?\d+", match.group(1))]


def ranges(values: list[bool]) -> list[list[int]]:
    """Compresse un vecteur de booléens en plages `[premier, dernier]` contiguës."""
    out = []
    start = None
    for i, v in enumerate(values):
        if v and start is None:
            start = i
        elif not v and start is not None:
            out.append([start, i - 1])
            start = None
    if start is not None:
        out.append([start, len(values) - 1])
    return out


def ranges_for_kind(values: list[str], kind: str) -> list[list[int]]:
    return ranges([v == kind for v in values])


def expand_old(liq: dict, count: int) -> tuple[list[bool], list[bool], list[str]]:
    can = [False] * count
    for a, b in liq["can_contain_liquid_source"]:
        can[a : b + 1] = [True] * (b - a + 1)
    solid = [False] * count
    for a, b in liq["solid"]:
        solid[a : b + 1] = [True] * (b - a + 1)
    react = ["BLOCKING"] * count
    for kind, rs in liq["liquid_reaction_on_touch"].items():
        for a, b in rs:
            react[a : b + 1] = [kind] * (b - a + 1)
    return can, solid, react


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--old-palette", required=True, type=Path)
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    current = load_palette(CURRENT_PALETTE)
    old = load_palette(args.old_palette)
    mapping = load_12650_mapping()
    n, m = len(current), len(mapping)
    if len(old) != m:
        sys.exit(f"palette 1.26.50 : {len(old)} états, table de migration : {m}")
    if not all(0 <= t < n for t in mapping):
        sys.exit("la table 1.26.50 sort de la palette courante")

    first_old: dict[str, int] = {}
    for i, (name, _) in enumerate(old):
        first_old.setdefault(name, i)

    print(f"palette courante {n}, ancienne {len(old)}, table {m}")

    # ── block_break.json ──────────────────────────────────────────────────
    bb = json.loads((DATA / "block_break.json").read_text(encoding="utf-8"))
    if len(bb["states"]) != len(old):
        sys.exit(f"block_break.states : {len(bb['states'])} ≠ {len(old)}")
    old_states = bb["states"]
    states = [-1] * n
    for o, ni in zip(range(m), mapping):
        states[ni] = old_states[o]
    filled = {}
    for ni in range(n):
        if states[ni] != -1:
            continue
        name = current[ni][0]
        if name in first_old:
            states[ni] = old_states[first_old[name]]
            filled[name] = filled.get(name, 0) + 1
        elif name in NEW_BLOCK_FALLBACK:
            fallback = NEW_BLOCK_FALLBACK[name]
            states[ni] = old_states[first_old[fallback]]
            filled[name] = filled.get(name, 0) + 1
        else:
            sys.exit(f"état {ni} ({name}) sans profil ni repli")
    bb["states"] = states
    bb["source"]["palette_states"] = n
    print(f"block_break : {n} états, remplis par repli : {filled}")

    # ── block_drops_bds.json ──────────────────────────────────────────────
    bd = json.loads((DATA / "block_drops_bds.json").read_text(encoding="utf-8"))
    if len(bd["states"]) != len(old):
        sys.exit(f"block_drops_bds.states : {len(bd['states'])} ≠ {len(old)}")
    drops = [-1] * n
    for o, ni in zip(range(m), mapping):
        drops[ni] = bd["states"][o]
    bd["states"] = drops
    print(f"block_drops_bds : {n} états, non relevés : {drops.count(-1)}")

    # ── block_liquid.json ─────────────────────────────────────────────────
    liq = json.loads((DATA / "block_liquid.json").read_text(encoding="utf-8"))
    if liq["state_count"] != len(old):
        sys.exit(f"block_liquid.state_count : {liq['state_count']} ≠ {len(old)}")
    can_o, solid_o, react_o = expand_old(liq, len(old))
    can = [False] * n
    solid = [False] * n
    react = ["BLOCKING"] * n
    for o, ni in zip(range(m), mapping):
        can[ni] = can_o[o]
        solid[ni] = solid_o[o]
        react[ni] = react_o[o]
    mapped = set(mapping)
    for ni in range(n):
        if ni in mapped:
            continue
        name = current[ni][0]
        src = first_old.get(name)
        if src is None:
            src = first_old.get(NEW_BLOCK_FALLBACK.get(name, ""))
        if src is None:
            sys.exit(f"propriétés liquides : état {ni} ({name}) sans repli")
        can[ni] = can_o[src]
        solid[ni] = solid_o[src]
        react[ni] = react_o[src]
    liq["state_count"] = n
    liq["can_contain_liquid_source"] = ranges(can)
    liq["solid"] = ranges(solid)
    liq["liquid_reaction_on_touch"] = {
        kind: ranges_for_kind(react, kind)
        for kind in ("BROKEN", "NOREACTION", "POPPED")
    }
    liq["liquid_reaction_on_touch"] = {
        k: v for k, v in liq["liquid_reaction_on_touch"].items() if v
    }
    print(
        "block_liquid : "
        f"{n} états, can {len(liq['can_contain_liquid_source'])} plages, "
        f"solid {len(liq['solid'])} plages"
    )

    if args.dry_run:
        print("dry-run : rien écrit")
        return

    (DATA / "block_break.json").write_text(
        json.dumps(bb, indent=4, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    (DATA / "block_drops_bds.json").write_text(
        json.dumps(bd, separators=(",", ":"), ensure_ascii=True) + "\n", encoding="utf-8"
    )
    (DATA / "block_liquid.json").write_text(
        json.dumps(liq, separators=(",", ":"), ensure_ascii=True) + "\n", encoding="utf-8"
    )
    print("écrit : block_break.json, block_drops_bds.json, block_liquid.json")


if __name__ == "__main__":
    main()
