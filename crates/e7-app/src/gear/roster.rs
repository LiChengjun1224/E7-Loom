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
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Assignment {
    pub hero: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    pub goal: Goal,
    pub plan: Build,
}

#[derive(Debug, Serialize)]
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
        let pooled_mode = self.pool_selected && !self.include_equipped;
        let mut targets: Vec<(Hero, Goal, Option<usize>)> = Vec::with_capacity(order.len());
        for (pos, id) in order.iter().enumerate() {
            let mut hero = catalog.heroes[id].clone();
            if let Some(instance) = self.instances.get(id) {
                hero.instance = Some(instance.clone());
            }
            let mut goal = self.goals.get(id).cloned().unwrap_or_default();
            goal.strict = self.strict || goal.strict;
            if pooled_mode {
                // 混合池模式：已将参与英雄的装备清空归属，仅允许使用无归属件（未佩戴 + 参与英雄卸下件）。
                goal.include_equipped = false;
                goal.only_current = false;
            } else {
                goal.include_equipped = self.include_equipped;
                goal.only_current = !self.include_equipped;
            }
            let tier = if self.scope != Scope::Listed && pos < self.priority.len() {
                0usize
            } else {
                1usize
            };
            targets.push((hero, goal, Some(tier)));
        }

        let count = targets.len();
        let mut skip_reasons: Vec<Option<String>> = vec![None; count];
        let mut eligible = vec![true; count];
        for (index, (hero, goal, _)) in targets.iter().enumerate() {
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

        // 若启用混合池，仅把本次具备求解资格的英雄现有装备视作卸下，不碰跳过或无解英雄的装备。
        let mut target_owned_items: Vec<Vec<usize>> = vec![Vec::new(); count];
        let pooled_inventory = if pooled_mode {
            let mut cloned = inventory.clone();
            let worn_records: Vec<_> = targets
                .iter()
                .map(|(hero, _, _)| Worn::for_hero(&inventory.worn, hero))
                .collect();
            for (item_idx, piece) in cloned.items.iter_mut().enumerate() {
                if !piece.owner.is_empty() {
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
        let indices: HashMap<&str, usize> = working
            .items
            .iter()
            .enumerate()
            .map(|(index, piece)| (piece.id.as_str(), index))
            .collect();

        // 统一目标函数：指定伤害技能时以该技能预估伤害为优化目标，否则以有效分 score 为目标。
        let formulas: Vec<Option<battle::Formula<'_>>> = targets
            .iter()
            .map(|(hero, goal, _)| {
                goal.damage_skill
                    .and_then(|n| goal.formula(working, hero, n))
            })
            .collect();
        let objective = |index: usize, plan: &Build| -> f64 {
            formulas[index].map_or(plan.score, |formula| formula.estimate(plan))
        };

        type Candidate = (Build, [usize; 6], f64);
        let solve_for = |idx: usize, goal: &Goal, reserved: &[bool]| {
            let plans = solver::solve_available(working, &targets[idx].0, goal, reserved)?;
            let mapped: Vec<Candidate> = plans
                .into_iter()
                .filter_map(|plan| {
                    let slots = map_indices(&plan, &indices)?;
                    let value = objective(idx, &plan);
                    Some((plan, slots, value))
                })
                .collect();
            if mapped.is_empty() {
                return Err("无可用方案".to_owned());
            }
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
                    *result = Some(solve_for(index, &goal, &[]));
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
                    let peak = mapped
                        .iter()
                        .map(|(_, _, value)| *value)
                        .fold(0.0_f64, f64::max);
                    peaks[index] = peak.max(1e-6);
                    for (rank, (_, slots, _)) in mapped.iter().take(8).enumerate() {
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
        let tiers: Vec<usize> = targets
            .iter()
            .map(|(_, _, tier)| tier.unwrap_or(1))
            .collect();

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
                .1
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
                        let tight_a = candidates[a].len() < 12;
                        let tight_b = candidates[b].len() < 12;
                        tight_b.cmp(&tight_a)
                    })
                    .then_with(|| {
                        if candidates[a].len() < 12 && candidates[b].len() < 12 {
                            candidates[a].len().cmp(&candidates[b].len())
                        } else {
                            std::cmp::Ordering::Equal
                        }
                    })
                    .then_with(|| top_contention(b).total_cmp(&top_contention(a)))
                    .then_with(|| a.cmp(&b))
            });
        } else {
            active.sort_by_key(|&i| (tiers[i], i));
        }

        // 阶段 2：竞争感知贪心分配 + 单步让位救援（Augmenting Reassignment）。
        // 混合池中阶段 1 无解的英雄保留其原穿戴装备，防止被其他英雄剥走。
        let mut reserved = vec![false; working.items.len()];
        if pooled_mode {
            for index in 0..count {
                if candidates[index].is_empty() {
                    for &item_idx in &target_owned_items[index] {
                        reserved[item_idx] = true;
                    }
                }
            }
        }
        let mut owner_of: Vec<Option<usize>> = vec![None; working.items.len()];
        let mut chosen: Vec<Option<Candidate>> = vec![None; count];
        let mut remaining_demand = demand.clone();

        let pick_best = |target: usize,
                         pool: &[Candidate],
                         reserved: &[bool],
                         rem_demand: &[f64]|
         -> Option<Candidate> {
            let mut best_free: Option<f64> = None;
            for (_, slots, value) in pool {
                if disjoint_from(slots, reserved) {
                    best_free = Some(best_free.map_or(*value, |v| v.max(*value)));
                }
            }
            let best_free_val = best_free?;
            let floor = best_free_val * 0.90;
            let mut winner: Option<&Candidate> = None;
            let mut winner_util = f64::NEG_INFINITY;
            for entry in pool {
                if !disjoint_from(&entry.1, reserved) || entry.2 < floor {
                    continue;
                }
                let norm = entry.2 / peaks[target];
                let contention: f64 = entry.1.iter().map(|&item| rem_demand[item]).sum();
                let util = weights[target] * norm - 0.015 * contention;
                if util > winner_util {
                    winner_util = util;
                    winner = Some(entry);
                }
            }
            winner.cloned()
        };

        for &target in &active {
            // 移除自身对剩余竞争度的贡献。
            for (rank, (_, slots, _)) in candidates[target].iter().take(8).enumerate() {
                let weight = 1.0 / (rank as f64 + 1.0);
                for &item in slots {
                    remaining_demand[item] = (remaining_demand[item] - weight).max(0.0);
                }
            }

            if let Some(selected) =
                pick_best(target, &candidates[target], &reserved, &remaining_demand)
            {
                set_reserved(&selected.1, &mut reserved, &mut owner_of, Some(target));
                chosen[target] = Some(selected);
                continue;
            }

            // 缓存候选全撞件，基于当前剩余池实时重算。
            match solve_for(target, &targets[target].1, &reserved) {
                Ok(mapped) => {
                    if let Some(selected) = pick_best(target, &mapped, &reserved, &remaining_demand)
                    {
                        set_reserved(&selected.1, &mut reserved, &mut owner_of, Some(target));
                        chosen[target] = Some(selected);
                        continue;
                    }
                    skip_reasons[target] = Some("无可用方案".into());
                }
                Err(reason) => {
                    // 尝试单步让位救援：找到挡住当前英雄的单一已分配同层英雄，先放当前英雄再重算对方。
                    let mut rescued = false;
                    for (cand_plan, cand_slots, cand_val) in candidates[target].iter().take(8) {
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
                        set_reserved(&old_holder.1, &mut reserved, &mut owner_of, None);
                        set_reserved(cand_slots, &mut reserved, &mut owner_of, Some(target));
                        let retry = solve_for(holder, &targets[holder].1, &reserved)
                            .ok()
                            .and_then(|plans| plans.into_iter().next());
                        if let Some(new_holder) = retry {
                            set_reserved(&new_holder.1, &mut reserved, &mut owner_of, Some(holder));
                            chosen[holder] = Some(new_holder);
                            chosen[target] = Some((cand_plan.clone(), *cand_slots, *cand_val));
                            rescued = true;
                            break;
                        }
                        // 回滚尝试。
                        set_reserved(cand_slots, &mut reserved, &mut owner_of, None);
                        set_reserved(&old_holder.1, &mut reserved, &mut owner_of, Some(holder));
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
                        .flat_map(|(_, slots, _)| slots.iter().copied())
                        .collect()
                })
                .collect();

            // 缓存只活在本次联合搜索中。英雄下标固定了目标与实例，完整占用表区分每次换装。
            let mut cache = HashMap::new();
            let mut live_pool = |idx: usize, reserved: &[bool]| {
                let key = (idx, Box::<[bool]>::from(reserved));
                let plans = cache.entry(key).or_insert_with(|| {
                    let mut goal = targets[idx].1.clone();
                    goal.plan_limit = PLAN_LIMIT_MIN;
                    std::rc::Rc::<[Candidate]>::from(
                        solve_for(idx, &goal, reserved).unwrap_or_default(),
                    )
                });
                std::rc::Rc::clone(plans)
            };
            for _round in 0..3 {
                let mut improved = false;

                // 3a. 单人润色：释放当前 6 件后检查是否有更优解。
                for &i in &assigned_indices {
                    let Some(cur) = chosen[i].take() else {
                        continue;
                    };
                    if cur.2 >= peaks[i] * 0.999 {
                        chosen[i] = Some(cur);
                        continue;
                    }
                    set_reserved(&cur.1, &mut reserved, &mut owner_of, None);
                    let mut best = cur;
                    if let Some(better) = candidates[i]
                        .iter()
                        .filter(|(_, s, v)| *v > best.2 + 1e-4 && disjoint_from(s, &reserved))
                        .max_by(|a, b| a.2.total_cmp(&b.2))
                    {
                        best = better.clone();
                        improved = true;
                    }
                    set_reserved(&best.1, &mut reserved, &mut owner_of, Some(i));
                    chosen[i] = Some(best);
                }

                // 3b. 成对联合重分配：释放有竞争关系的两人共 12 件，求联合最优不撞件组合。
                let mut pairs: Vec<(usize, usize, f64)> = Vec::new();
                for pos_a in 0..assigned_indices.len() {
                    let i = assigned_indices[pos_a];
                    let ratio_i = chosen[i].as_ref().unwrap().2 / peaks[i];
                    for &j in &assigned_indices[pos_a + 1..] {
                        if tiers[i] != tiers[j] {
                            continue;
                        }
                        let ratio_j = chosen[j].as_ref().unwrap().2 / peaks[j];
                        if ratio_i >= 0.995 && ratio_j >= 0.995 {
                            continue;
                        }
                        let cur_i = &chosen[i].as_ref().unwrap().1;
                        let cur_j = &chosen[j].as_ref().unwrap().1;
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

                for (i, j, _) in pairs {
                    let Some(old_i) = chosen[i].take() else {
                        continue;
                    };
                    let Some(old_j) = chosen[j].take() else {
                        chosen[i] = Some(old_i);
                        continue;
                    };
                    let cur_obj =
                        weights[i] * (old_i.2 / peaks[i]) + weights[j] * (old_j.2 / peaks[j]);
                    set_reserved(&old_i.1, &mut reserved, &mut owner_of, None);
                    set_reserved(&old_j.1, &mut reserved, &mut owner_of, None);

                    let mut collect_pool = |idx: usize, current: &Candidate| {
                        let mut pool: Vec<_> = candidates[idx]
                            .iter()
                            .filter(|(_, s, _)| disjoint_from(s, &reserved))
                            .take(10)
                            .cloned()
                            .collect();
                        if pool.len() < 4 {
                            for plan in live_pool(idx, &reserved).iter() {
                                if !pool.iter().any(|entry| entry.1 == plan.1) {
                                    pool.push(plan.clone());
                                }
                            }
                        }
                        pool.sort_by(|a, b| b.2.total_cmp(&a.2));
                        pool.truncate(10);
                        if !pool.iter().any(|entry| entry.1 == current.1) {
                            pool.push(current.clone());
                        }
                        pool
                    };
                    let pool_i = collect_pool(i, &old_i);
                    let pool_j = collect_pool(j, &old_j);

                    let mut best_obj = cur_obj;
                    let mut best_pair = None;
                    let mut consider = |a: &Candidate, b: &Candidate| {
                        let obj = weights[i] * (a.2 / peaks[i]) + weights[j] * (b.2 / peaks[j]);
                        if obj > best_obj + 1e-4 && disjoint_pair(&a.1, &b.1) {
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
                        set_reserved(&top.1, &mut reserved, &mut owner_of, Some(fixed));
                        for alternative in live_pool(other, &reserved).iter() {
                            if fixed == i {
                                consider(top, alternative);
                            } else {
                                consider(alternative, top);
                            }
                        }
                        set_reserved(&top.1, &mut reserved, &mut owner_of, None);
                    }
                    if let Some((new_i, new_j)) = best_pair {
                        set_reserved(&new_i.1, &mut reserved, &mut owner_of, Some(i));
                        set_reserved(&new_j.1, &mut reserved, &mut owner_of, Some(j));
                        chosen[i] = Some(new_i);
                        chosen[j] = Some(new_j);
                        improved = true;
                    } else {
                        set_reserved(&old_i.1, &mut reserved, &mut owner_of, Some(i));
                        set_reserved(&old_j.1, &mut reserved, &mut owner_of, Some(j));
                        chosen[i] = Some(old_i);
                        chosen[j] = Some(old_j);
                    }
                }

                if !improved {
                    break;
                }
            }
        }

        // 按原始请求顺序输出分配结果，并在混合池模式下还原每件装备的原始归属供预览对比。
        for index in 0..count {
            let (hero, goal, _) = &targets[index];
            if let Some((mut plan, slots, _)) = chosen[index].take() {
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
