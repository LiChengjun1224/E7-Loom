use super::*;
use std::collections::HashMap;
use std::sync::OnceLock;

const TYPES: [&str; 6] = ["weapon", "helm", "armor", "neck", "ring", "boot"];

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Model {
    pub name: String,
    pub icon: String,
}

type Lookup = [HashMap<String, Option<Model>>; 6];

fn index() -> &'static Lookup {
    static INDEX: OnceLock<Lookup> = OnceLock::new();
    INDEX.get_or_init(|| {
        let source = catalog::inflate(include_bytes!("../../../../assets/heroes.json.gz"))
            .expect("equipment catalog");
        let mut lookup: Lookup = Default::default();
        for (id, entry) in source["equipItems"].as_object().expect("equipItems") {
            let Some(slot) = TYPES.iter().position(|name| entry["type"] == *name) else {
                continue;
            };
            let model = Model {
                name: entry["name"].as_str().unwrap_or_default().into(),
                icon: entry["icon"].as_str().expect("icon").into(),
            };
            for key in [id, &model.icon, &model.name] {
                if key.is_empty() {
                    continue;
                }
                lookup[slot]
                    .entry(key.clone())
                    .and_modify(|prior| {
                        if prior.as_ref().is_some_and(|other| other.icon != model.icon) {
                            *prior = None;
                        }
                    })
                    .or_insert_with(|| Some(model.clone()));
            }
        }
        for (slot, names) in [
            [
                "Abyss Drake Bonesword",
                "Ancient Drake Bonesword",
                "Indomitable Spider Mace",
                "Dark Steel Sword",
                "Hellish Essence Orb",
                "Twilight Essence Orb",
            ],
            [
                "Abyss Drake Mask",
                "Ancient Drake Mask",
                "Indomitable Spider Helm",
                "Dark Steel Helm",
                "Hellish Essence Crown",
                "Twilight Essence Crown",
            ],
            [
                "Abyss Drake Hide Tunic",
                "Ancient Drake Leather Tunic",
                "Indomitable Spider Breastplate",
                "Dark Steel Armor",
                "Hellish Essence Robe",
                "Twilight Essence Robe",
            ],
            [
                "Abyss Blade Necklace",
                "Dark Abyss Necklace",
                "Indomitable Spider Pendant",
                "Dark Steel Necklace",
                "Obsidian Necklace",
                "Bloodstone Amulet",
            ],
            [
                "Awakened Dragon Gem",
                "Dark Red Dragon Gem",
                "Indomitable Spider Ring",
                "Dark Steel Gauntlet",
                "Obsidian Ring",
                "Bloodstone Ring",
            ],
            [
                "Abyss Drake Boots",
                "Ancient Drake Boots",
                "Indomitable Spider Boots",
                "Dark Steel Boots",
                "Hellish Essence Boots",
                "Twilight Essence Boots",
            ],
        ]
        .iter()
        .enumerate()
        {
            for (name, prefix) in names
                .iter()
                .zip(["ecw6", "ecw6", "ecq6", "ecg6", "ecb6", "ecb6"])
                .enumerate()
                .map(|(index, (name, prefix))| {
                    (
                        name,
                        format!(
                            "{prefix}{}{}",
                            ["w", "h", "a", "n", "r", "b"][slot],
                            if matches!(index, 1 | 5) { "_u" } else { "" }
                        ),
                    )
                })
            {
                if let Some(model) = lookup[slot].get(&prefix).cloned() {
                    lookup[slot].insert(normalize(name), model);
                }
            }
        }
        for (slot, alias, code) in [
            (0, "Arahakan's Fang", "eih1w"),
            (2, "Arahakan's Chestplate", "eih1a"),
            (5, "Arahakan's Footwrap", "eih1b"),
            (2, "Dark Armor", "ecg6a_u"),
            (5, "Dark Boots", "ecg6b_u"),
            (1, "Dark Helm", "ecg6h_u"),
            (1, "Origin Spider Queen's Helm", "ecq6h_u"),
            (0, "Origin Spider Queen's Mace", "ecq6w_u"),
            (2, "Origin Spider Queen's Breastplate", "ecq6a_u"),
            (3, "Origin Spider Queen's Pendant", "ecq6n_u"),
            (2, "Corimescent", "eal85a"),
            (3, "Corselium", "eal85n"),
            (5, "Practical Boots", "eal85b"),
            (4, "Seekers Ring", "eal85r"),
            (1, "Elsquare", "eal85h"),
            (4, "Blue Dragon Gem", "ecw5r"),
            (3, "Frost Claw Necklace", "ecw5n"),
        ] {
            if let Some(model) = lookup[slot].get(code).cloned() {
                lookup[slot].insert(normalize(alias), model);
            }
        }
        lookup
    })
}

fn normalize(name: &str) -> String {
    name.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .replace("arahakaws", "arahakans")
        .replace("spiderqueews", "spiderqueens")
}

pub fn resolve(value: &Value, slot: usize) -> Option<Model> {
    let lookup = &index()[slot];
    for field in [
        "itemCode",
        "equipCode",
        "equipmentId",
        "itemId",
        "code",
        "icon",
        "iconName",
        "ingameId",
        "id",
        "name",
    ] {
        let Some(raw) = value[field].as_str() else {
            continue;
        };
        let key = raw
            .trim()
            .trim_end_matches(".png")
            .trim_end_matches(".webp");
        if let Some(Some(model)) = lookup.get(key).or_else(|| lookup.get(&normalize(key))) {
            return Some(model.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read};

    #[test]
    fn aliases_keep_slot_and_model_identity() {
        let sample = json!({"name":"Abyss DrakeBonesword"});
        let model = resolve(&sample, 0).unwrap();
        assert_eq!(model.icon, "icon_eq_weapon_bone006");
        assert_eq!(
            resolve(&json!({"itemCode":"ecw6w"}), 0),
            Some(model.clone())
        );
        assert_eq!(resolve(&json!({"name":model.name}), 0), Some(model));
        assert_eq!(resolve(&sample, 1), None);
        assert_eq!(
            resolve(&json!({"itemCode":"ecw6w_u"}), 0).unwrap().icon,
            "icon_eq_weapon_bone007"
        );
    }

    #[test]
    fn exported_ocr_aliases_resolve_to_precise_items() {
        for (name, slot, code) in [
            ("Arahakaws Fang", 0, "eih1w"),
            ("ArahakawsChestplate", 2, "eih1a"),
            ("ArahakawsFootwrap", 5, "eih1b"),
            ("Dark Armor", 2, "ecg6a_u"),
            ("Origin SpiderQueews Mace", 0, "ecq6w_u"),
            ("Origin SpiderQueewsBreastplate", 2, "ecq6a_u"),
        ] {
            let expected = resolve(&json!({"itemCode":code}), slot).unwrap();
            assert_eq!(resolve(&json!({"name":name}), slot), Some(expected));
        }
    }

    #[test]
    fn every_bundled_hero_and_equipment_has_readable_art() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/ui/gear-art.zip");
        let Ok(data) = std::fs::read(path) else {
            return;
        };
        let mut zip = zip::ZipArchive::new(Cursor::new(data.as_slice())).unwrap();
        for hero in Catalog::embedded().unwrap().heroes.keys() {
            assert!(
                zip.index_for_name(&format!("hero/{hero}")).is_some(),
                "{hero}"
            );
        }
        for model in index().iter().flat_map(|names| names.values()).flatten() {
            assert!(
                zip.index_for_name(&format!("item/{}", model.icon))
                    .is_some(),
                "{}",
                model.icon
            );
        }
        for position in 0..zip.len() {
            let mut file = zip.by_index(position).unwrap();
            assert_eq!(file.compression(), zip::CompressionMethod::Stored);
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            assert!(image::load_from_memory(&bytes).is_ok(), "{}", file.name());
        }
    }
}
