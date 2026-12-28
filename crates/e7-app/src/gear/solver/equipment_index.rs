use super::*;
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

/// 仅缓存下标。库存替换或 Arc::make_mut 写入后，旧 Weak 无法再命中。
#[derive(Default)]
pub(crate) struct EquipmentIndex {
    source: Weak<Inventory>,
    by_slot: [HashMap<String, usize>; 6],
    by_owner: HashMap<String, Vec<usize>>,
}

impl EquipmentIndex {
    pub(crate) fn refresh(&mut self, inventory: &Arc<Inventory>) {
        let source = Arc::downgrade(inventory);
        if self.source.ptr_eq(&source) {
            return;
        }
        *self = Self {
            source,
            ..Default::default()
        };
        for (i, piece) in inventory.items.iter().enumerate() {
            self.by_slot[piece.slot].insert(piece.id.clone(), i);
            if !piece.owner.is_empty() {
                let key = crate::gear::hero_alias(&piece.owner).to_ascii_lowercase();
                self.by_owner.entry(key).or_default().push(i);
            }
        }
    }

    pub(crate) fn piece<'a>(&self, inventory: &'a Inventory, piece: &Piece) -> Option<&'a Piece> {
        let i = self.by_slot.get(piece.slot)?.get(&piece.id)?;
        inventory.items.get(*i)
    }

    pub(crate) fn current(&self, inventory: &Inventory, hero: &Hero, goal: &Goal) -> Option<Build> {
        let mut candidates = Vec::new();
        let mut collect = |key: &str| {
            if let Some(indices) = self.by_owner.get(&key.to_ascii_lowercase()) {
                candidates.extend_from_slice(indices);
            }
        };
        if hero.instance.is_none() {
            collect(&hero.id);
            collect(&hero.name);
            collect(&hero.english);
        }
        if let Some(instance) =
            Worn::for_hero(&inventory.worn, hero).and_then(|r| r.instance.as_deref())
        {
            collect(crate::gear::hero_alias(instance));
        }
        // 同一件可能同时命中英文名和编号。保持原始库存顺序，仍由 owned_by 最终判定。
        candidates.sort_unstable();
        candidates.dedup();
        inventory.equipment_from(hero, goal, candidates).0
    }
}
