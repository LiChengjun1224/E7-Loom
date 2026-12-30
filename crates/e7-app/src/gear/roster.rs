use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    #[default]
    Imported,
    Listed,
    Catalog,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    pub scope: Scope,
    pub priority: Vec<String>,
    pub goals: std::collections::BTreeMap<String, Goal>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub instances: std::collections::BTreeMap<String, String>,
    pub strict: bool,
    pub include_equipped: bool,
    /// 将本次参与配装的英雄现有装备视作卸下，与背包内未佩戴装备混合后统一再分配；
    /// 未参与本次配装的其他英雄装备保持不动（除非同时开启 `include_equipped`）。
    #[serde(default)]
    pub pool_selected: bool,
    /// 保留已锁定英雄的方案，跳过重算并从其余英雄候选池中排除其六件装备。
    #[serde(skip)]
    pub locked_plans: std::collections::BTreeMap<String, Build>,
    /// 为 true 时直接遵守 `goals` 中每位英雄独立的 `strict` / `include_equipped` / `assume_reforge`。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub respect_goal_flags: bool,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            scope: Scope::Imported,
            priority: vec![],
            goals: Default::default(),
            instances: Default::default(),
            strict: true,
            include_equipped: false,
            pool_selected: false,
            locked_plans: Default::default(),
            respect_goal_flags: false,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Assignment {
    pub hero: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    pub goal: Goal,
    pub plan: Build,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub assigned: Vec<Assignment>,
    pub skipped: Vec<(String, String)>,
    pub simulation: bool,
}

pub(super) struct HeroNames<'a>(HashMap<String, &'a str>);

impl<'a> HeroNames<'a> {
    pub(super) fn new(catalog: &'a Catalog) -> Self {
        let mut names = HashMap::with_capacity(catalog.heroes.len() * 3);
        for hero in catalog.heroes.values() {
            for name in [&hero.id, &hero.name, &hero.english] {
                if !name.is_empty() {
                    names.insert(name.to_ascii_lowercase(), hero.id.as_str());
                }
            }
        }
        Self(names)
    }

    pub(super) fn resolve(&self, key: &str) -> Option<&'a str> {
        let alias = hero_alias(key);
        self.0
            .get(alias)
            .or_else(|| {
                let name = alias.to_ascii_lowercase();
                self.0
                    .get(&name)
                    .or_else(|| self.0.get(name.split_once('_')?.0))
            })
            .copied()
    }

    pub(super) fn imported(&self, inventory: &Inventory) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut result: Vec<_> = inventory
            .worn
            .iter()
            .filter_map(|record| self.resolve(&record.hero))
            .filter(|id| seen.insert(*id))
            .map(str::to_owned)
            .collect();
        let mut equipped = |key: &str| {
            self.resolve(key)
                .filter(|id| seen.insert(*id))
                .map(str::to_owned)
        };
        let mut extra: Vec<_> = match &inventory.audit.imported_owners {
            Some(owners) => owners.iter().filter_map(|key| equipped(key)).collect(),
            None => inventory
                .items
                .iter()
                .filter_map(|piece| equipped(&piece.owner))
                .collect(),
        };
        extra.sort_unstable();
        result.extend(extra);
        result
    }
}

pub fn imported(catalog: &Catalog, inventory: &Inventory) -> Vec<String> {
    HeroNames::new(catalog).imported(inventory)
}

fn map_indices(plan: &Build, indices: &HashMap<&str, usize>) -> Option<[usize; 6]> {
    if plan.pieces.len() != 6 {
        return None;
    }
    let mut out = [0usize; 6];
    for (slot, piece) in plan.pieces.iter().enumerate() {
        out[slot] = *indices.get(piece.id.as_str())?;
    }
    Some(out)
}

fn disjoint_from(slots: &[usize; 6], reserved: &[bool]) -> bool {
    slots.iter().all(|&index| !reserved[index])
}

fn disjoint_pair(a: &[usize; 6], b: &[usize; 6]) -> bool {
    // 两套方案均按部位排列，同一件装备只能出现在同一位置。
    a.iter().zip(b).all(|(left, right)| left != right)
}

fn set_reserved(
    slots: &[usize; 6],
    reserved: &mut [bool],
    owner_of: &mut [Option<usize>],
    target: Option<usize>,
) {
    let busy = target.is_some();
    for &index in slots {
        reserved[index] = busy;
        owner_of[index] = target;
    }
}

#[derive(Clone)]
struct Candidate {
    plan: std::sync::Arc<Build>,
    slots: [usize; 6],
    value: f64,
    rank: solver::PlanRank,
    waste: f64,
}

impl Candidate {
    fn compare(a: &Self, b: &Self) -> std::cmp::Ordering {
        b.value
            .total_cmp(&a.value)
            .then_with(|| a.rank.compare(b.rank))
            .then_with(|| a.waste.total_cmp(&b.waste))
    }

    fn improves(&self, current: &Self) -> bool {
        Self::compare(self, current).is_lt()
    }
}

type CandidatePool = std::rc::Rc<[Candidate]>;

type PoolCache = HashMap<Box<[bool]>, CandidatePool>;

fn prefetch(
    cache: &mut [PoolCache],
    pending: HashSet<(usize, Vec<bool>)>,
    workers: usize,
    solve: &(impl Fn(usize, &[bool]) -> Vec<Candidate> + Sync),
) {
    if pending.is_empty() {
        return;
    }
    if pending.len() == 1 || workers <= 1 {
        for (idx, mask) in pending {
            let output = solve(idx, &mask);
            cache[idx].insert(mask.into_boxed_slice(), CandidatePool::from(output));
        }
        return;
    }
    let mut jobs: Vec<_> = pending
        .into_iter()
        .map(|(idx, mask)| (idx, mask, Vec::new()))
        .collect();
    let chunk = jobs.len().div_ceil(workers);
    std::thread::scope(|scope| {
        for batch in jobs.chunks_mut(chunk) {
            scope.spawn(move || {
                for (idx, mask, output) in batch {
                    *output = solve(*idx, mask);
                }
            });
        }
    });
    for (idx, mask, output) in jobs {
        cache[idx].insert(mask.into_boxed_slice(), CandidatePool::from(output));
    }
}

impl Request {
    pub fn run(&self, catalog: &Catalog, inventory: &Inventory) -> Result<Report, String> {
        let available = match self.scope {
            Scope::Imported => imported(catalog, inventory),
            Scope::Catalog => catalog.heroes.keys().cloned().collect(),
            Scope::Listed => self.priority.clone(),
        };
        if available.is_empty() {
            return Err("未找到英雄记录，请导入英雄或指定优先名单".into());
        }
        for id in self
            .priority
            .iter()
            .chain(self.goals.keys())
            .chain(self.instances.keys())
        {
            if !catalog.heroes.contains_key(id) || !available.contains(id) {
                return Err(format!("目标英雄不在所选范围内：{id}"));
            }
        }
        for (id, instance) in &self.instances {
            let hero = &catalog.heroes[id];
            if !Worn::instances(&inventory.worn, hero)
                .any(|record| record.instance.as_deref() == Some(instance.as_str()))
            {
                return Err(format!("未找到指定的英雄实例：{id}#{instance}"));
            }
        }
        let mut order = self.priority.clone();
        for id in available {
            if !order.contains(&id) {
                order.push(id);
            }
        }
        if order.iter().collect::<HashSet<_>>().len() != order.len() {
            return Err("优先名单包含重复英雄".into());
        }
        let mut report = Report {
            assigned: Vec::new(),
            skipped: Vec::new(),
            simulation: self.scope == Scope::Catalog,
        };
        let pooled_mode = self.pool_selected && (self.respect_goal_flags || !self.include_equipped);
        let mut targets: Vec<(Hero, Goal, usize)> = Vec::with_capacity(order.len());
        let mut locked_flags = vec![false; order.len()];
        for (pos, id) in order.iter().enumerate() {
            let mut hero = catalog.heroes[id].clone();
            if let Some(instance) = self.instances.get(id) {
                hero.instance = Some(instance.clone());
            }
            let mut goal = self.goals.get(id).cloned().unwrap_or_default();
            if self.respect_goal_flags {
                if pooled_mode {
                    goal.only_current = false;
                } else {
                    goal.only_current = !goal.include_equipped;
                }
            } else {
                goal.strict = self.strict || goal.strict;
                if pooled_mode {
                    // 混合池模式：已将参与英雄的装备清空归属，仅允许使用无归属件（未佩戴 + 参与英雄卸下件）。
                    goal.include_equipped = false;
                    goal.only_current = false;
                } else {
                    goal.include_equipped = self.include_equipped;
                    goal.only_current = !self.include_equipped;
                }
            }
            locked_flags[pos] = self.locked_plans.contains_key(id);
            let tier = if self.scope != Scope::Listed && pos < self.priority.len() {
                0usize
            } else {
                1usize
            };
            targets.push((hero, goal, tier));
        }

        let count = targets.len();
        let mut skip_reasons: Vec<Option<String>> = vec![None; count];
        let mut eligible = vec![true; count];
        for (index, (hero, goal, _)) in targets.iter().enumerate() {
            if locked_flags[index] {
                eligible[index] = false;
                continue;
            }
            if inventory
                .worn
                .iter()
                .filter(|entry| entry.matches(hero))
                .take(2)
                .count()
                > 1
            {
                skip_reasons[index] = Some("存在多个同名实例".into());
                eligible[index] = false;
            } else if goal.strict && hero.mechanics.is_empty() && goal.useful.is_none() {
                skip_reasons[index] = Some("缺少技能数据，需指定有效属性".into());
                eligible[index] = false;
            }
        }

        let indices: HashMap<&str, usize> = inventory
            .items
            .iter()
            .enumerate()
            .map(|(index, piece)| (piece.id.as_str(), index))
            .collect();
        if indices.len() != inventory.items.len() {
            return Err("库存中存在重复装备编号，请检查导入数据".into());
        }
        let mut initial_reserved = vec![false; inventory.items.len()];
        for (hero, _, _) in &targets {
            let Some(plan) = self.locked_plans.get(&hero.id) else {
                continue;
            };
            let slots = map_indices(plan, &indices)
                .ok_or_else(|| format!("{} 的锁定装备已失效，请解锁后重算", hero.name))?;
            for (slot, index) in slots.into_iter().enumerate() {
                if initial_reserved[index] || inventory.items[index].slot != slot {
                    return Err(format!(
                        "{} 的锁定装备重复或部位不符，请解锁后重算",
                        hero.name
                    ));
                }
                initial_reserved[index] = true;
            }
        }

        // 若启用混合池，仅把本次具备求解资格的英雄现有装备视作卸下，不碰锁定、跳过或无解英雄的装备。
        let mut target_owned_items: Vec<Vec<usize>> = vec![Vec::new(); count];
        let pooled_inventory = if pooled_mode {
            let mut cloned = inventory.clone();
            let worn_records: Vec<_> = targets
                .iter()
                .map(|(hero, _, _)| Worn::for_hero(&inventory.worn, hero))
                .collect();
            for (item_idx, piece) in cloned.items.iter_mut().enumerate() {
                if !piece.owner.is_empty() && !initial_reserved[item_idx] {
                    let mut cleared = false;
                    for (t_idx, ((hero, _, _), record)) in
                        targets.iter().zip(&worn_records).enumerate()
                    {
                        if eligible[t_idx] && solver::owned_by(piece, hero, *record) {
                            target_owned_items[t_idx].push(item_idx);
                            cleared = true;
                        }
                    }
                    if cleared {
                        piece.owner.clear();
                    }
                }
            }
            Some(cloned)
        } else {
            None
        };
        let working = pooled_inventory.as_ref().unwrap_or(inventory);
        // 统一目标函数：按指定技能伤害、抢速或综合属性选择目标。
        // 使用原始未清空归属的 inventory 解析实测面板校验，避免混合池模式下误判缺少当前穿戴。
        let formulas: Vec<Option<battle::Formula<'_>>> = targets
            .iter()
            .map(|(hero, goal, _)| {
                goal.damage_skill
                    .and_then(|n| goal.formula(inventory, hero, n))
            })
            .collect();
        let speed_first: Vec<_> = targets
            .iter()
            .map(|(hero, goal, _)| goal.speed_first(&goal.effective_attributes(hero)))
            .collect();
        let protect_target = |i: usize| speed_first[i] || targets[i].1.has_build_target();

        let original: Vec<_> = working.items.iter().collect();
        let preview = targets
            .iter()
            .enumerate()
            .any(|(i, (_, goal, _))| eligible[i] && goal.assume_reforge)
            .then(|| solver::ReforgePreview::new(working));
        let projected = preview.as_ref().map(|preview| preview.items(working));
        // 候选在探测、让位和联合搜索中共享，最终仅复制仍被缓存引用的入选方案。
        let solve_for = |idx: usize, goal: &Goal, reserved: &[bool]| {
            let hero = &targets[idx].0;
            let items = if goal.assume_reforge {
                projected.as_ref().unwrap_or(&original)
            } else {
                &original
            };
            let plans = solver::solve_with_items(working, items, hero, goal, reserved)?;
            let useful = goal.effective_attributes(hero);
            let explicit = goal.has_build_target();
            let mut mapped: Vec<Candidate> = plans
                .into_iter()
                .filter_map(|(plan, rank)| {
                    let slots = map_indices(&plan, &indices)?;
                    let value = formulas[idx].map_or_else(
                        || {
                            if speed_first[idx] {
                                plan.stats[3]
                            } else if explicit {
                                rank.target
                            } else {
                                rank.weighted
                            }
                        },
                        |formula| formula.estimate(&plan),
                    );
                    let waste = plan.wasted_points(&useful, slots.map(|i| items[i]));
                    Some(Candidate {
                        plan: std::sync::Arc::new(plan),
                        slots,
                        value,
                        rank,
                        waste,
                    })
                })
                .collect();
            if mapped.is_empty() {
                return Err("无可用方案".to_owned());
            }
            // 目标、属性和套装相同时，优先减少无效词条。
            mapped.sort_by(Candidate::compare);
            Ok(mapped)
        };

        // 阶段 1：探测每位英雄的无冲突候选集、峰值分与装备竞争度。
        let mut candidates: Vec<Vec<Candidate>> = vec![Vec::new(); count];
        let mut peaks = vec![1.0_f64; count];
        let mut demand = vec![0.0_f64; working.items.len()];

        // 初次试配互不占用装备，分批并行计算，仍按请求顺序累加竞争度与分配装备。
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4);
        let mut probes = vec![None; count];
        let probe = |start: usize, results: &mut [Option<Result<Vec<Candidate>, String>>]| {
            for (offset, result) in results.iter_mut().enumerate() {
                let index = start + offset;
                if eligible[index] {
                    let mut goal = targets[index].1.clone();
                    goal.plan_limit = goal.plan_limit.clamp(24, 36);
                    *result = Some(solve_for(index, &goal, &initial_reserved));
                }
            }
        };
        if count < 2 || workers == 1 || working.items.len() < 48 {
            probe(0, &mut probes);
        } else {
            let batch = count.div_ceil(workers);
            std::thread::scope(|scope| {
                for (i, results) in probes.chunks_mut(batch).enumerate() {
                    let probe = &probe;
                    scope.spawn(move || probe(i * batch, results));
                }
            });
        }
        for (index, result) in probes.into_iter().enumerate() {
            let Some(result) = result else { continue };
            match result {
                Ok(mapped) => {
                    peaks[index] = mapped[0].value.abs().max(1e-6);
                    for (rank, Candidate { slots, .. }) in mapped.iter().take(8).enumerate() {
                        let weight = 1.0 / (rank as f64 + 1.0);
                        for &item in slots {
                            demand[item] += weight;
                        }
                    }
                    candidates[index] = mapped;
                }
                Err(reason) => {
                    skip_reasons[index] = Some(reason);
                }
            }
        }

        // 归一化权重：在接近等价时轻微偏向选定顺序靠前的英雄。
        let weights: Vec<f64> = (0..count)
            .map(|index| 1.0 + 0.03 * (1.0 - index as f64 / count.max(1) as f64))
            .collect();
        let tiers: Vec<usize> = targets.iter().map(|(_, _, tier)| *tier).collect();

        // 构造顺序：优先层级靠前优先；同层级在混合池或大规模全队下按紧约束/稀缺度优先（MRV），
        // 避免高自由度英雄抢走稀缺套装或高门槛散件导致后续英雄无解。
        let mut active: Vec<usize> = (0..count).filter(|&i| !candidates[i].is_empty()).collect();
        let has_hard_constraints = |goal: &Goal| -> bool {
            goal.damage_skill.is_some()
                || !goal.sets.is_empty()
                || goal.minimum != [0.; 9]
                || goal.maximum != [None; 9]
        };
        let top_contention = |i: usize| -> f64 {
            candidates[i][0]
                .slots
                .iter()
                .map(|&item| demand[item])
                .sum::<f64>()
        };
        if pooled_mode || active.len() > 2 {
            active.sort_by(|&a, &b| {
                tiers[a]
                    .cmp(&tiers[b])
                    .then_with(|| {
                        has_hard_constraints(&targets[b].1)
                            .cmp(&has_hard_constraints(&targets[a].1))
                    })
                    .then_with(|| {
                        candidates[a]
                            .len()
                            .min(12)
                            .cmp(&candidates[b].len().min(12))
                    })
                    .then_with(|| top_contention(b).total_cmp(&top_contention(a)))
                    .then_with(|| a.cmp(&b))
            });
        } else {
            active.sort_by_key(|&i| (tiers[i], i));
        }

        // 阶段 2：竞争感知贪心分配 + 单步让位救援（Augmenting Reassignment）。
        // 先保留锁定英雄所占用的六件装备；混合池中阶段 1 无解的英雄也保留其原穿戴装备。
        let mut reserved = initial_reserved.clone();
        if pooled_mode {
            for index in 0..count {
                if eligible[index] && candidates[index].is_empty() {
                    for &item_idx in &target_owned_items[index] {
                        reserved[item_idx] = true;
                    }
                }
            }
        }
        let mut owner_of: Vec<Option<usize>> = vec![None; working.items.len()];
        let mut chosen: Vec<Option<Candidate>> = vec![None; count];
        let mut remaining_demand = demand;

        let pick_best = |target: usize,
                         pool: &[Candidate],
                         reserved: &[bool],
                         rem_demand: &[f64]|
         -> Option<Candidate> {
            let best_free_val = pool
                .iter()
                .find(|entry| disjoint_from(&entry.slots, reserved))?
                .value;
            // 明确目标只在目标收益相同的候选间让出热门装备。
            let floor = if protect_target(target) {
                best_free_val
            } else {
                best_free_val - best_free_val.abs() * 0.10
            };
            let mut winner: Option<&Candidate> = None;
            let mut winner_util = f64::NEG_INFINITY;
            for entry in pool {
                if entry.value < floor {
                    break;
                }
                if !disjoint_from(&entry.slots, reserved) {
                    continue;
                }
                let norm = entry.value / peaks[target];
                let contention: f64 = entry.slots.iter().map(|&item| rem_demand[item]).sum();
                let util = weights[target] * norm - 0.015 * contention;
                if util > winner_util
                    || (util == winner_util && winner.is_some_and(|old| entry.improves(old)))
                {
                    winner_util = util;
                    winner = Some(entry);
                }
            }
            winner.cloned()
        };

        // 占用表完全相同时，直接复用探测或首次分配已找到的候选。
        let mut cache: Vec<PoolCache> = vec![HashMap::new(); count];
        for &target in &active {
            // 移除自身对剩余竞争度的贡献。
            for (rank, Candidate { slots, .. }) in candidates[target].iter().take(8).enumerate() {
                let weight = 1.0 / (rank as f64 + 1.0);
                for &item in slots {
                    remaining_demand[item] = (remaining_demand[item] - weight).max(0.0);
                }
            }

            if let Some(selected) =
                pick_best(target, &candidates[target], &reserved, &remaining_demand)
            {
                set_reserved(&selected.slots, &mut reserved, &mut owner_of, Some(target));
                chosen[target] = Some(selected);
                continue;
            }

            // 缓存候选全撞件，基于当前剩余池实时重算。
            match solve_for(target, &targets[target].1, &reserved) {
                Ok(mapped) => {
                    let plans = CandidatePool::from(mapped);
                    cache[target].insert(reserved.clone().into_boxed_slice(), plans.clone());
                    if let Some(selected) = pick_best(target, &plans, &reserved, &remaining_demand)
                    {
                        set_reserved(&selected.slots, &mut reserved, &mut owner_of, Some(target));
                        chosen[target] = Some(selected);
                        continue;
                    }
                    skip_reasons[target] = Some("无可用方案".into());
                }
                Err(reason) => {
                    // 尝试单步让位救援：找到挡住当前英雄的单一已分配同层英雄，先放当前英雄再重算对方。
                    let mut rescued = false;
                    for candidate in candidates[target].iter().take(8) {
                        let cand_slots = &candidate.slots;
                        let mut blocker: Option<usize> = None;
                        let mut single = true;
                        for &item in cand_slots {
                            if let Some(holder) = owner_of[item] {
                                if tiers[holder] < tiers[target] {
                                    single = false;
                                    break;
                                }
                                match blocker {
                                    None => blocker = Some(holder),
                                    Some(prev) if prev == holder => {}
                                    Some(_) => {
                                        single = false;
                                        break;
                                    }
                                }
                            } else if reserved[item] {
                                single = false;
                                break;
                            }
                        }
                        let Some(holder) = blocker.filter(|_| single) else {
                            continue;
                        };
                        let Some(old_holder) = chosen[holder].take() else {
                            continue;
                        };
                        set_reserved(&old_holder.slots, &mut reserved, &mut owner_of, None);
                        set_reserved(cand_slots, &mut reserved, &mut owner_of, Some(target));
                        let retry = solve_for(holder, &targets[holder].1, &reserved)
                            .ok()
                            .and_then(|plans| plans.into_iter().next());
                        if let Some(new_holder) = retry
                            && (!protect_target(holder) || new_holder.value >= old_holder.value)
                        {
                            set_reserved(
                                &new_holder.slots,
                                &mut reserved,
                                &mut owner_of,
                                Some(holder),
                            );
                            chosen[holder] = Some(new_holder);
                            chosen[target] = Some(candidate.clone());
                            rescued = true;
                            break;
                        }
                        // 回滚尝试。
                        set_reserved(cand_slots, &mut reserved, &mut owner_of, None);
                        set_reserved(
                            &old_holder.slots,
                            &mut reserved,
                            &mut owner_of,
                            Some(holder),
                        );
                        chosen[holder] = Some(old_holder);
                    }
                    if !rescued {
                        skip_reasons[target] = Some(reason);
                    }
                }
            }
        }

        // 阶段 3：全局迭代局部搜索（单人润色 + 成对联合重分配，最大化团队归一化总分）。
        let assigned_indices: Vec<usize> = (0..count).filter(|&i| chosen[i].is_some()).collect();
        if assigned_indices.len() >= 2 {
            // 预计算每位英雄前 10 套候选涉及的装备集合，用于快速筛选有竞争关系的英雄对。
            let top_items: Vec<HashSet<usize>> = (0..count)
                .map(|i| {
                    candidates[i]
                        .iter()
                        .take(10)
                        .flat_map(|Candidate { slots, .. }| slots.iter().copied())
                        .collect()
                })
                .collect();

            let solve_live = |idx: usize, reserved: &[bool]| {
                if reserved == initial_reserved {
                    return candidates[idx].clone();
                }
                let mut goal = targets[idx].1.clone();
                goal.plan_limit = PLAN_LIMIT_MIN;
                solve_for(idx, &goal, reserved).unwrap_or_default()
            };
            for _round in 0..3 {
                let mut improved = false;

                // 3a. 单人润色：释放当前 6 件后检查是否有更优解。
                for &i in &assigned_indices {
                    let Some(cur) = chosen[i].take() else {
                        continue;
                    };
                    // 已达到探测到的最优组合时，本轮释放自身不会扩大初始装备池。
                    if candidates[i]
                        .first()
                        .is_some_and(|top| top.slots == cur.slots)
                    {
                        chosen[i] = Some(cur);
                        continue;
                    }
                    set_reserved(&cur.slots, &mut reserved, &mut owner_of, None);
                    let mut best = cur;
                    if let Some(better) = candidates[i].iter().find(|entry| {
                        entry.improves(&best) && disjoint_from(&entry.slots, &reserved)
                    }) {
                        best = better.clone();
                        improved = true;
                    }
                    set_reserved(&best.slots, &mut reserved, &mut owner_of, Some(i));
                    chosen[i] = Some(best);
                }

                // 3b. 成对联合重分配：释放有竞争关系的两人共 12 件，求联合最优不撞件组合。
                let mut pairs: Vec<(usize, usize, f64)> = Vec::new();
                for pos_a in 0..assigned_indices.len() {
                    let i = assigned_indices[pos_a];
                    let ratio_i = chosen[i].as_ref().unwrap().value / peaks[i];
                    for &j in &assigned_indices[pos_a + 1..] {
                        if tiers[i] != tiers[j] {
                            continue;
                        }
                        let ratio_j = chosen[j].as_ref().unwrap().value / peaks[j];
                        if ratio_i >= 0.995 && ratio_j >= 0.995 {
                            continue;
                        }
                        let cur_i = &chosen[i].as_ref().unwrap().slots;
                        let cur_j = &chosen[j].as_ref().unwrap().slots;
                        let contends = cur_j.iter().any(|item| top_items[i].contains(item))
                            || cur_i.iter().any(|item| top_items[j].contains(item))
                            || top_items[i].iter().any(|item| top_items[j].contains(item));
                        if contends {
                            let slack = (1.0 - ratio_i).max(0.0) + (1.0 - ratio_j).max(0.0);
                            pairs.push((i, j, slack));
                        }
                    }
                }
                pairs.sort_by(|a, b| b.2.total_cmp(&a.2));
                pairs.truncate(24);

                // 同组并行试算，按原顺序决定是否换装。前一对换装后完整占用键不再
                // 匹配的候选会重新计算。第二轮使用第一轮实际最优解预取，不猜测首选。
                for group in pairs.chunks(workers) {
                    if group.len() > 1 {
                        let mut pending = HashSet::new();
                        let mut inputs = Vec::new();
                        for &(i, j, _) in group {
                            let mut free = reserved.clone();
                            for idx in [i, j] {
                                for &slot in &chosen[idx].as_ref().unwrap().slots {
                                    free[slot] = false;
                                }
                            }
                            for (idx, other) in [(i, j), (j, i)] {
                                let mut available = candidates[idx]
                                    .iter()
                                    .filter(|c| disjoint_from(&c.slots, &free));
                                let top = available.next();
                                let refresh = available.nth(2).is_none();
                                if refresh && !cache[idx].contains_key(free.as_slice()) {
                                    pending.insert((idx, free.clone()));
                                }
                                inputs.push((idx, other, free.clone(), top, refresh));
                            }
                        }
                        prefetch(&mut cache, pending, workers, &solve_live);
                        let mut pending = HashSet::new();
                        for (idx, other, mut mask, top, refresh) in inputs {
                            let live = if refresh {
                                cache[idx][mask.as_slice()].first()
                            } else {
                                None
                            };
                            let best = top
                                .into_iter()
                                .chain(live)
                                .min_by(|a, b| Candidate::compare(a, b))
                                .unwrap_or_else(|| chosen[idx].as_ref().unwrap());
                            for &slot in &best.slots {
                                mask[slot] = true;
                            }
                            if !cache[other].contains_key(mask.as_slice()) {
                                pending.insert((other, mask));
                            }
                        }
                        prefetch(&mut cache, pending, workers, &solve_live);
                    }
                    let mut live_pool = |idx: usize, mask: &[bool]| {
                        if let Some(plans) = cache[idx].get(mask) {
                            return plans.clone();
                        }
                        let plans = CandidatePool::from(solve_live(idx, mask));
                        cache[idx].insert(mask.into(), plans.clone());
                        plans
                    };
                    for &(i, j, _) in group {
                        let Some(old_i) = chosen[i].take() else {
                            continue;
                        };
                        let Some(old_j) = chosen[j].take() else {
                            chosen[i] = Some(old_i);
                            continue;
                        };
                        let cur_obj = weights[i] * (old_i.value / peaks[i])
                            + weights[j] * (old_j.value / peaks[j]);
                        set_reserved(&old_i.slots, &mut reserved, &mut owner_of, None);
                        set_reserved(&old_j.slots, &mut reserved, &mut owner_of, None);

                        let mut collect_pool = |idx: usize, current: &Candidate| {
                            let mut pool: Vec<_> = candidates[idx]
                                .iter()
                                .filter(|entry| disjoint_from(&entry.slots, &reserved))
                                .take(10)
                                .cloned()
                                .collect();
                            if pool.len() < 4 {
                                for plan in live_pool(idx, &reserved).iter() {
                                    if !pool.iter().any(|entry| entry.slots == plan.slots) {
                                        pool.push(plan.clone());
                                    }
                                }
                            }
                            pool.sort_by(Candidate::compare);
                            pool.truncate(10);
                            if !pool.iter().any(|entry| entry.slots == current.slots) {
                                pool.push(current.clone());
                            }
                            pool
                        };
                        let pool_i = collect_pool(i, &old_i);
                        let pool_j = collect_pool(j, &old_j);

                        let mut best_obj = cur_obj;
                        let mut best_rank = old_i.rank.combined(old_j.rank);
                        let mut best_waste = old_i.waste + old_j.waste;
                        let mut best_pair = None;
                        let mut consider = |a: &Candidate, b: &Candidate| {
                            // 同层交换不牺牲已分配的明确配装目标。
                            if (protect_target(i) && a.value < old_i.value)
                                || (protect_target(j) && b.value < old_j.value)
                            {
                                return;
                            }
                            let obj = weights[i] * (a.value / peaks[i])
                                + weights[j] * (b.value / peaks[j]);
                            let rank = a.rank.combined(b.rank);
                            let waste = a.waste + b.waste;
                            let better = obj
                                .total_cmp(&best_obj)
                                .then_with(|| best_rank.compare(rank))
                                .then_with(|| best_waste.total_cmp(&waste));
                            if better.is_gt() && disjoint_pair(&a.slots, &b.slots) {
                                best_rank = rank;
                                best_waste = waste;
                                best_obj = obj;
                                best_pair = Some((a.clone(), b.clone()));
                            }
                        };
                        for a in &pool_i {
                            for b in &pool_j {
                                consider(a, b);
                            }
                        }

                        // 分别固定一方最优方案，另一方在剩余装备中重算；两次均比较同一团队目标。
                        for (fixed, other, top) in [(i, j, &pool_i[0]), (j, i, &pool_j[0])] {
                            set_reserved(&top.slots, &mut reserved, &mut owner_of, Some(fixed));
                            for alternative in live_pool(other, &reserved).iter() {
                                if fixed == i {
                                    consider(top, alternative);
                                } else {
                                    consider(alternative, top);
                                }
                            }
                            set_reserved(&top.slots, &mut reserved, &mut owner_of, None);
                        }
                        if let Some((new_i, new_j)) = best_pair {
                            set_reserved(&new_i.slots, &mut reserved, &mut owner_of, Some(i));
                            set_reserved(&new_j.slots, &mut reserved, &mut owner_of, Some(j));
                            chosen[i] = Some(new_i);
                            chosen[j] = Some(new_j);
                            improved = true;
                        } else {
                            set_reserved(&old_i.slots, &mut reserved, &mut owner_of, Some(i));
                            set_reserved(&old_j.slots, &mut reserved, &mut owner_of, Some(j));
                            chosen[i] = Some(old_i);
                            chosen[j] = Some(old_j);
                        }
                    }
                }
                if !improved {
                    break;
                }
            }
        }

        drop(cache);
        drop(candidates);
        // 收尾时固定其余五件逐槽精搜，补回束搜索剪掉的散件。
        // 允许跨套装升级，不拿走其他人的装备，沿用原求解器的所有硬约束。
        for &idx in &assigned_indices {
            let current = chosen[idx].as_mut().unwrap();
            if !current.plan.approximate {
                continue;
            }
            let mut goal = targets[idx].1.clone();
            goal.plan_limit = PLAN_LIMIT_MIN;
            let mut mask = vec![true; working.items.len()];
            for slot in 0..6 {
                for (i, piece) in working.items.iter().enumerate() {
                    mask[i] = piece.slot != slot || reserved[i];
                }
                for &i in &current.slots {
                    mask[i] = false;
                }
                let Ok(options) = solve_for(idx, &goal, &mask) else {
                    continue;
                };
                if let Some(mut next) = options.into_iter().find(|entry| entry.improves(current)) {
                    reserved[current.slots[slot]] = false;
                    reserved[next.slots[slot]] = true;
                    std::sync::Arc::make_mut(&mut next.plan).approximate = true;
                    *current = next;
                }
            }
        }
        // 按原始请求顺序输出分配结果，并在混合池模式下还原每件装备的原始归属供预览对比。
        for index in 0..count {
            let (hero, goal, _) = &targets[index];
            if locked_flags[index]
                && let Some(locked_plan) = self.locked_plans.get(&hero.id)
            {
                report.assigned.push(Assignment {
                    hero: hero.id.clone(),
                    instance: hero.instance.clone(),
                    goal: goal.clone(),
                    plan: locked_plan.clone(),
                });
            } else if let Some(Candidate { plan, slots, .. }) = chosen[index].take() {
                let mut plan = std::sync::Arc::unwrap_or_clone(plan);
                if pooled_mode {
                    for (piece, orig) in plan.pieces.iter_mut().zip(slots) {
                        piece.owner.clone_from(&inventory.items[orig].owner);
                    }
                }
                report.assigned.push(Assignment {
                    hero: hero.id.clone(),
                    instance: hero.instance.clone(),
                    goal: goal.clone(),
                    plan,
                });
            } else if let Some(reason) = skip_reasons[index].take() {
                report.skipped.push((hero.id.clone(), reason));
            }
        }
        Ok(report)
    }
}

/// 在批量配装的精调弹层内，排除其余在批英雄（及锁定结果）已占用的装备，单独为目标英雄重新求解最优方案。
pub fn solve_single_in_batch(
    inventory: &Inventory,
    hero: &Hero,
    goal: &Goal,
    batch_heroes: &[Hero],
    reserved_ids: &HashSet<String>,
    pool_selected: bool,
) -> Result<Build, String> {
    if inventory
        .worn
        .iter()
        .filter(|entry| entry.matches(hero))
        .take(2)
        .count()
        > 1
    {
        return Err("存在多个同名实例".into());
    }
    let pooled = if pool_selected {
        let mut cloned = inventory.clone();
        let mut poolable: Vec<(&Hero, Option<&Worn>)> = Vec::with_capacity(batch_heroes.len() + 1);
        poolable.push((hero, Worn::for_hero(&inventory.worn, hero)));
        for h in batch_heroes {
            if h.id == hero.id && h.instance == hero.instance {
                continue;
            }
            if inventory
                .worn
                .iter()
                .filter(|entry| entry.matches(h))
                .take(2)
                .count()
                <= 1
            {
                poolable.push((h, Worn::for_hero(&inventory.worn, h)));
            }
        }
        for piece in &mut cloned.items {
            if !piece.owner.is_empty()
                && !reserved_ids.contains(&piece.id)
                && poolable
                    .iter()
                    .any(|(h, rec)| solver::owned_by(piece, h, *rec))
            {
                piece.owner.clear();
            }
        }
        Some(cloned)
    } else {
        None
    };
    let working = pooled.as_ref().unwrap_or(inventory);
    let reserved: Vec<bool> = working
        .items
        .iter()
        .map(|piece| reserved_ids.contains(&piece.id))
        .collect();
    let mut effective_goal = goal.clone();
    effective_goal.only_current = !pool_selected && !effective_goal.include_equipped;
    let plans = solver::solve_available(working, hero, &effective_goal, &reserved)?;
    // 单人重算沿用求解器的精确顺序，避免用取整后的展示分再次排序。
    let mut plan = plans.into_iter().next().ok_or("无可用方案")?;
    if pool_selected {
        let orig_owners: HashMap<&str, &str> = inventory
            .items
            .iter()
            .map(|p| (p.id.as_str(), p.owner.as_str()))
            .collect();
        for piece in &mut plan.pieces {
            if let Some(&owner) = orig_owners.get(piece.id.as_str()) {
                piece.owner = owner.to_owned();
            }
        }
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 通过 E7_BENCH_INVENTORY 显式提供本地快照，不回写配置或装备。
    #[test]
    #[ignore = "需要本地库存快照"]
    fn real_inventory_benchmark() {
        use std::time::Instant;
        let path = std::path::PathBuf::from(std::env::var_os("E7_BENCH_INVENTORY").unwrap());
        let inventory = Inventory::load(&path).unwrap();
        let catalog = Catalog::embedded().unwrap();
        let prefs = prefs::HeroPrefStore::load_from(path.with_file_name("hero-prefs.json"));
        let mut ids = imported(&catalog, &inventory);
        ids.retain(|id| {
            let hero = &catalog.heroes[id];
            let record = Worn::for_hero(&inventory.worn, hero);
            Worn::instances(&inventory.worn, hero).count() == 1
                && inventory
                    .items
                    .iter()
                    .filter(|p| solver::owned_by(p, hero, record))
                    .take(6)
                    .count()
                    == 6
        });
        ids.sort();
        let sizes = std::env::var("E7_BENCH_SIZES").unwrap_or_else(|_| "4,12".into());
        let repeats = std::env::var("E7_BENCH_RUNS")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(3usize);
        eprintln!(
            "items={} equipped={} threads={:?}",
            inventory.items.len(),
            ids.len(),
            std::thread::available_parallelism()
        );
        for n in sizes.split(',').map(|n| n.parse::<usize>().unwrap()) {
            assert!(n > 0 && ids.len() >= n);
            let mut request = Request {
                scope: Scope::Listed,
                pool_selected: true,
                respect_goal_flags: true,
                strict: false,
                priority: ids[..n].to_vec(),
                ..Default::default()
            };
            for id in &request.priority {
                let key = prefs::HeroPrefStore::key(inventory.key(), id, None);
                let mut goal = prefs.get(&key).cloned().unwrap_or_default().to_goal(0);
                if std::env::var_os("E7_BENCH_BORROW").is_some() {
                    goal.include_equipped = true;
                    goal.assume_reforge = true;
                }
                request.goals.insert(id.clone(), goal);
            }
            let mut previous = None;
            assert!(repeats > 0);
            for _ in 0..repeats {
                let start = Instant::now();
                let report = request.run(&catalog, &inventory).unwrap();
                let elapsed = start.elapsed();
                assert_eq!(report.assigned.len() + report.skipped.len(), n);
                let mut used = HashSet::new();
                let mut waste = 0.;
                let mut scores = Vec::new();
                let mut owners = HashSet::new();
                for a in &report.assigned {
                    assert!(owners.insert(&a.hero) && request.priority.contains(&a.hero));
                    let hero = &catalog.heroes[&a.hero];
                    let plan = &a.plan;
                    assert_eq!(plan.pieces.len(), 6);
                    for attr in 0..9 {
                        let raw = plan.stats[attr] + plan.overflow.amount(attr);
                        assert!(raw + 1e-4 >= a.goal.minimum[attr]);
                        assert!(a.goal.maximum[attr].is_none_or(|max| raw <= max + 1e-4));
                    }
                    for (slot, piece) in plan.pieces.iter().enumerate() {
                        assert_eq!(slot, piece.slot);
                        assert!(used.insert(&piece.id));
                    }
                    let projected: Vec<_> = plan
                        .pieces
                        .iter()
                        .map(|p| {
                            if a.goal.assume_reforge {
                                p.reforged_preview()
                            } else {
                                None
                            }
                        })
                        .collect();
                    waste += plan.wasted_points(
                        &a.goal.effective_attributes(hero),
                        std::array::from_fn(|i| projected[i].as_ref().unwrap_or(&plan.pieces[i])),
                    );
                    scores.push(plan.score);
                }
                eprintln!(
                    "n={n} ms={:.2} assigned={} score={:.3} waste={waste:.3} individual={scores:.2?}",
                    elapsed.as_secs_f64() * 1000.,
                    scores.len(),
                    scores.iter().sum::<f64>()
                );
                let snapshot = serde_json::to_vec(&report).unwrap();
                if let Some(prior) = previous.replace(snapshot) {
                    assert!(previous.as_ref() == Some(&prior));
                }
            }
        }
    }

    #[test]
    fn equal_objectives_prefer_less_waste_without_trading_damage() {
        let plan = std::sync::Arc::new(Build {
            accessories: Default::default(),
            imprint: None,
            stats: [0.; 9],
            overflow: Default::default(),
            score: 0.,
            score_detail: Default::default(),
            sets: vec![],
            pieces: vec![],
            approximate: false,
        });
        let candidate = |value, waste| Candidate {
            plan: plan.clone(),
            slots: [0; 6],
            value,
            rank: Default::default(),
            waste,
        };
        let mut choices = [
            candidate(100., 20.),
            candidate(99., 0.),
            candidate(100., 4.),
        ];
        choices.sort_by(Candidate::compare);
        assert_eq!(choices[0].waste, 4.);
        assert!(choices[0].improves(&choices[1]));
        assert!(!choices[2].improves(&choices[0]));
        let mut full = candidate(100., 0.);
        let mut faster = candidate(101., 20.);
        faster.rank.tier = 4;
        assert!(faster.improves(&full));
        full.value = 101.;
        assert!(full.improves(&faster));
        faster.rank.weighted = 0.01;
        assert!(faster.improves(&full));
    }
}
