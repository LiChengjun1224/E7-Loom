use super::score::*;
use super::*;

pub fn solve(inventory: &Inventory, hero: &Hero, goal: &Goal) -> Result<Vec<Build>, String> {
    solve_available(inventory, hero, goal, &[])
}

pub(crate) fn solve_available(
    inventory: &Inventory,
    hero: &Hero,
    goal: &Goal,
    reserved: &[bool],
) -> Result<Vec<Build>, String> {
    search(inventory, hero, goal, reserved, None)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Objective {
    Score,
    Bulk,
    Stat(usize),
    Skill(u8),
}

impl Objective {
    pub fn value(self, stats: Stats, score: f64, damage: Option<f64>) -> f64 {
        match self {
            Self::Score => (score * 10.).round() / 10.,
            Self::Bulk => effective_hp(stats),
            Self::Stat(index) => stats[index],
            Self::Skill(_) => damage.unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Analysis {
    pub axis: usize,
    pub target: Objective,
}

// 每个实际面板值保留一个赢家，避免先截取常规排名而丢失极端配装。
#[derive(Default)]
pub(super) struct Frontier(std::collections::BTreeMap<i64, (f64, Partial)>);

impl Frontier {
    pub(super) fn insert(&mut self, axis: f64, value: f64, state: Partial) {
        self.0
            .entry((axis * 100.).round() as i64)
            .and_modify(|(best, prior)| {
                if value > *best || (value == *best && rank(&state, prior).is_lt()) {
                    *best = value;
                    *prior = state;
                }
            })
            .or_insert((value, state));
    }

    pub(super) fn finish(self, limit: usize) -> Vec<Partial> {
        let mut best = f64::NEG_INFINITY;
        let mut points = self
            .0
            .into_iter()
            .rev()
            .filter(|(_, (value, _))| {
                if *value <= best {
                    return false;
                }
                best = *value;
                true
            })
            .collect::<Vec<_>>();
        points.reverse();
        // 超限时保留两个端点，优先补入偏离相邻连线最大的拐点。
        if points.len() > limit {
            let mut kept = vec![0, points.len() - 1];
            while kept.len() < limit {
                let mut largest = -1.;
                let mut pick = 0;
                for pair in kept.windows(2) {
                    let [start, end] = [pair[0], pair[1]];
                    let (x, (y, _)) = points[start];
                    let (right, (last, _)) = points[end];
                    for (i, &(at, (value, _))) in
                        points.iter().enumerate().take(end).skip(start + 1)
                    {
                        let t = (at - x) as f64 / (right - x) as f64;
                        let gap = (value - (y + t * (last - y))).abs()
                            + 1e-9 * t * (1. - t) * (right - x) as f64;
                        if gap > largest {
                            largest = gap;
                            pick = i;
                        }
                    }
                }
                kept.insert(kept.partition_point(|&i| i < pick), pick);
            }
            return kept
                .into_iter()
                .map(|i| {
                    let (_, (_, state)) = points[i];
                    state
                })
                .collect();
        }
        points.into_iter().map(|(_, (_, state))| state).collect()
    }
}

#[cfg(test)]
pub fn analyze(
    inventory: &Inventory,
    hero: &Hero,
    goal: &Goal,
    analysis: Analysis,
) -> Result<Vec<Build>, String> {
    analyze_available(inventory, hero, goal, &[], analysis)
}

pub(crate) fn analyze_available(
    inventory: &Inventory,
    hero: &Hero,
    goal: &Goal,
    reserved: &[bool],
    analysis: Analysis,
) -> Result<Vec<Build>, String> {
    if analysis.axis >= LABELS.len()
        || matches!(analysis.target, Objective::Stat(i) if i >= LABELS.len())
    {
        return Err("分析属性无效".into());
    }
    let skill = match analysis.target {
        Objective::Skill(n) => Some(n),
        _ => None,
    };
    if skill != goal.damage_skill {
        return Err("分析技能与伤害目标不一致".into());
    }
    if analysis.target == Objective::Stat(analysis.axis) {
        return Err("请选两个不同的分析指标".into());
    }
    search(inventory, hero, goal, reserved, Some(analysis))
}

// 同一部位只能分给一个套装。至多三种需求，枚举非空子集即可检查部位争用。
// 返回冲突子集、可用部位和仍需件数，供界面预检与搜索剪枝共用。
pub(crate) fn set_shortage(
    required: &[(usize, u8)],
    slots: &[u8; SETS.len()],
    counts: &[u8; SETS.len()],
    remaining: u8,
) -> Option<(usize, u8, u32)> {
    for mask in 1..(1usize << required.len()) {
        let (mut covered, mut needed) = (0, 0);
        for (i, &(set, target)) in required.iter().enumerate() {
            if mask & (1 << i) != 0 {
                covered |= slots[set] & remaining;
                needed += u32::from(target.saturating_sub(counts[set]));
            }
        }
        if covered.count_ones() < needed {
            return Some((mask, covered, needed));
        }
    }
    None
}

const ALL_SLOTS: u8 = (1 << SLOTS.len()) - 1;

#[derive(Default)]
struct SlotRanges {
    slots: [u8; SETS.len()],
    low: [[f64; 11]; 6],
    high: [[f64; 11]; 6],
}

impl SlotRanges {
    fn new(items: &[&Piece], slots: &[Vec<usize>; 6]) -> Self {
        let mut ranges = Self::default();
        for (slot, indices) in slots.iter().enumerate() {
            ranges.low[slot].fill(f64::INFINITY);
            for &index in indices {
                let piece = items[index];
                ranges.slots[piece.set] |= 1 << slot;
                for (attr, value) in piece.values.into_iter().enumerate() {
                    ranges.low[slot][attr] = ranges.low[slot][attr].min(value);
                    ranges.high[slot][attr] = ranges.high[slot][attr].max(value);
                }
            }
        }
        ranges
    }

    fn remaining(&self, mask: u8) -> Remaining {
        let mut rest = Remaining::default();
        for slot in 0..SLOTS.len() {
            if mask & (1 << slot) != 0 {
                for attr in 0..11 {
                    rest.low[attr] += self.low[slot][attr];
                    rest.high[attr] += self.high[slot][attr];
                }
            }
        }
        let mut seen = 0;
        let mut shared = 0;
        for &slots in &self.slots {
            shared |= seen & slots;
            seen |= slots;
        }
        for (set, slots) in self.slots.iter().enumerate() {
            rest.possible[set] = (mask & slots).count_ones() as u8;
            rest.forced[set] = (mask & slots & !shared).count_ones() as u8;
        }
        rest
    }
}

#[derive(Default)]
struct Remaining {
    low: [f64; 11],
    high: [f64; 11],
    possible: [u8; SETS.len()],
    forced: [u8; SETS.len()],
}

#[derive(Clone, Copy)]
struct StatLimit {
    attr: usize,
    maximum: bool,
    target: f64,
}

impl StatLimit {
    fn for_goal(goal: &Goal, hero: &Hero) -> Vec<Self> {
        let mut limits = Vec::new();
        for attr in 0..LABELS.len() {
            if goal.minimum[attr] > 0. || hero.passive[attr] < 0. {
                limits.push(Self {
                    attr,
                    maximum: false,
                    target: goal.minimum[attr],
                });
            }
            if let Some(target) = goal.maximum[attr] {
                limits.push(Self {
                    attr,
                    maximum: true,
                    target,
                });
            }
        }
        limits
    }

    fn rejects(self, value: f64) -> bool {
        // validate 已保证下限不超过属性生效上限，因此两侧都可直接核对未封顶的值。
        if self.maximum {
            value > self.target + 1e-6
        } else {
            value + 1e-6 < self.target
        }
    }

    fn unreachable(
        self,
        state: &Partial,
        hero: &Hero,
        rest: &Remaining,
        required: &[u8; SETS.len()],
    ) -> Option<f64> {
        // 外部资料允许负倍率，遇到反向成长仅在完整面板上核对。
        if self.attr < 4 && hero.passive[self.attr] < -100. {
            return None;
        }
        let extra = if self.maximum { &rest.low } else { &rest.high };
        let bound = state.attribute(hero, self.attr, extra, |set| {
            let count = state.counts[set];
            // 激流扣生命，求生命下界时允许所有可能的激流，上界时只计必成套的激流。
            if self.maximum ^ (set == 17) {
                required[set].max(count + rest.forced[set])
            } else {
                count + rest.possible[set]
            }
        });
        self.rejects(bound).then_some(bound)
    }
}

/// 仅保存能重铸的装备，整批共享。索引始终对应原库存，返回方案仍持有原件。
pub(crate) struct ReforgePreview(Vec<(usize, Piece)>);

impl ReforgePreview {
    pub(crate) fn new(inventory: &Inventory) -> Self {
        Self(
            inventory
                .items
                .iter()
                .enumerate()
                .filter_map(|(i, piece)| piece.reforged_preview().map(|preview| (i, preview)))
                .collect(),
        )
    }

    pub(crate) fn items<'a>(&'a self, inventory: &'a Inventory) -> Vec<&'a Piece> {
        let mut items: Vec<_> = inventory.items.iter().collect();
        for (index, piece) in &self.0 {
            items[*index] = piece;
        }
        items
    }
}

fn search(
    inventory: &Inventory,
    hero: &Hero,
    goal: &Goal,
    reserved: &[bool],
    analysis: Option<Analysis>,
) -> Result<Vec<Build>, String> {
    let preview;
    let items = if goal.assume_reforge {
        preview = ReforgePreview::new(inventory);
        preview.items(inventory)
    } else {
        inventory.items.iter().collect()
    };
    search_items(inventory, &items, hero, goal, reserved, analysis)
        .map(|ranked| ranked.into_iter().map(|(build, _)| build).collect())
}

pub(in crate::gear) fn solve_with_items(
    inventory: &Inventory,
    items: &[&Piece],
    hero: &Hero,
    goal: &Goal,
    reserved: &[bool],
) -> Result<Vec<(Build, PlanRank)>, String> {
    search_items(inventory, items, hero, goal, reserved, None)
}

fn search_items(
    inventory: &Inventory,
    items: &[&Piece],
    hero: &Hero,
    goal: &Goal,
    reserved: &[bool],
    analysis: Option<Analysis>,
) -> Result<Vec<(Build, PlanRank)>, String> {
    goal.validate()?;
    let style = goal.style.unwrap_or_else(|| hero.recommended());
    let useful = goal.effective_attributes(hero);
    let speed_first = analysis.is_none() && goal.speed_first(&useful);
    let inactive: [bool; SETS.len()] =
        std::array::from_fn(|set| goal.inactive_set(hero, set, &useful));
    let preferred = goal.preferred_sets();
    let weights: [i16; 24] = std::array::from_fn(|set| {
        if preferred.contains(&set) && !inactive[set] {
            // 明确偏好优先于自动流派，同分时不让库存顺序决定偏好。
            return 16;
        }
        let key = SETS[set].0;
        if matches!(
            (style, key),
            (Style::Counter, "CounterSet") | (Style::Drain, "LifestealSet")
        ) {
            8
        } else if inactive[set] {
            -AVOIDED_SET_PENALTY
        } else if goal.style.is_some() || goal.sets.iter().any(|name| matches_set(set, name)) {
            0
        } else if (key == "CriticalSet" && !useful[4])
            || (key == "DestructionSet" && !useful[5])
            || (key == "PenetrationSet"
                && !hero.crit_needed()
                && matches!(
                    style,
                    Style::Tank
                        | Style::Support
                        | Style::Control
                        | Style::Opener
                        | Style::Resist
                        | Style::Disruptor
                ))
        {
            -AVOIDED_SET_PENALTY
        } else if let Some(rank) = hero.gear_sets.iter().position(|name| name == key) {
            PREFERRED_SET_BONUS + i16::from(rank < 2)
        } else {
            0
        }
    });
    let mut required = [0u8; 24];
    let damage = if let Some(n) = goal.damage_skill {
        let formula = goal
            .formula(inventory, hero, n)
            .ok_or("缺少可复核的导出面板或技能，无法按伤害排序")?;
        if let Some(reason) = formula.unsupported_hit() {
            return Err(reason);
        }
        Some(formula)
    } else {
        None
    };
    let damage_score = |state: &Partial, stats: Stats| {
        damage.map(|formula| {
            formula.score(
                stats,
                state.counts[13] >= 2,
                state.counts[17] / 2,
                state.counts[11] >= 4,
            )
        })
    };
    let record = Worn::for_hero(&inventory.worn, hero);
    let imprint = goal.selected_imprint(hero, Some(inventory));
    if goal.imprint.is_some_and(|choice| choice.grade != 0) && imprint.is_none() {
        return Err("该英雄没有所选刻印等级".into());
    }
    let accessories = goal.accessories.resolve(hero, Some(inventory))?;
    let mut initial = Partial::initial(hero, Some(inventory), imprint, &accessories);
    let base = initial.stats(hero);
    let score = score_parts(goal, hero, base, Some(inventory));
    let limits = StatLimit::for_goal(goal, hero);
    let has_minimum = goal.minimum != [0.; 9];
    for name in &goal.sets {
        let index = SETS
            .iter()
            .position(|entry| entry.0 == name || entry.1 == name)
            .ok_or_else(|| format!("未知套装 {name}"))?;
        required[index] += SETS[index].2;
    }
    if required.iter().sum::<u8>() > 6 {
        return Err("指定套装超过六件".into());
    }
    let required_sets: Vec<_> = required
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, count)| *count != 0)
        .collect();
    if !required
        .iter()
        .zip(SETS)
        .any(|(count, set)| *count > 0 && set.2 == 4)
    {
        initial.unmatched_pairs = Some(0);
    }
    let mut slots: [Vec<usize>; 6] = Default::default();
    let rejection = goal.piece_filter(hero, record);
    for (index, piece) in items.iter().enumerate() {
        if !reserved.get(index).copied().unwrap_or(false) && rejection(piece).is_none() {
            slots[piece.slot].push(index);
        }
    }
    for (slot, options) in slots.iter().enumerate() {
        if options.is_empty() {
            return Err(format!(
                "缺少可用{}，请检查筛选、锁定和已佩戴装备",
                SLOTS[slot]
            ));
        }
    }

    let violates_bounds = |state: &Partial, rest: &Remaining| {
        limits.iter().find_map(|&limit| {
            limit
                .unreachable(state, hero, rest, &required)
                .map(|value| (limit, value))
        })
    };
    let constrained = !limits.is_empty();
    // 在任何单件截断前，先把每件装备与其余五个部位的可达范围组合。
    // 例如单件未超速，但加上必穿的速度鞋就超速，不能占用候选名额。
    if (!required_sets.is_empty() || constrained) && !full_search(slots.each_ref().map(Vec::len)) {
        let ranges = SlotRanges::new(items, &slots);
        for (slot, indices) in slots.iter_mut().enumerate() {
            let mask = ALL_SLOTS ^ (1 << slot);
            let rest = ranges.remaining(mask);
            indices.retain(|&index| {
                let mut state = initial;
                state.equip(items[index]);
                set_shortage(&required_sets, &ranges.slots, &state.counts, mask).is_none()
                    && (!constrained || violates_bounds(&state, &rest).is_none())
            });
            if indices.is_empty() {
                return Err(format!(
                    "{}没有能同时满足指定套装和属性上下限的候选",
                    SLOTS[slot]
                ));
            }
        }
    }

    // 只要安全剪枝后的组合数可控，就完整枚举，保留所有符合硬条件的低分单件。
    let full = fits_exact_search(items, &slots, &required_sets);
    let partial_rank = |state: &Partial, raw: Stats, stats: Stats| {
        let mut rank = state.plan_rank();
        if let Some(a) = analysis {
            let points = if a.target == Objective::Score {
                score(raw, &state.counts, false).total
            } else {
                0.
            };
            rank.score = a.target.value(stats, points, damage_score(state, stats));
        } else if let Some(damage) = damage_score(state, stats) {
            rank.score = damage;
        } else {
            let parts = score(raw, &state.counts, false);
            rank.target = parts.target;
            rank.weighted = parts.weighted;
            rank.score = parts.total;
        }
        if analysis.is_some() || damage.is_some() {
            rank.weighted = rank.score;
        }
        rank
    };
    let mut approximate = false;
    if !full {
        for indices in &mut slots {
            let mut groups: [Vec<usize>; SETS.len()] = Default::default();
            for &index in indices.iter() {
                groups[items[index].set].push(index);
            }
            indices.clear();
            for group in groups {
                if group.len() <= PIECES_PER_SET {
                    indices.extend(group);
                    continue;
                }
                let mut ranked: Vec<_> = group
                    .into_iter()
                    .map(|index| {
                        let mut single = initial;
                        single.equip(items[index]);
                        let raw = single.uncapped(hero);
                        let stats = effective(raw);
                        let mut rank = partial_rank(&single, raw, stats);
                        if has_minimum {
                            rank.weighted += proximity(stats, goal);
                        }
                        (index, rank, raw)
                    })
                    .collect();
                let by_score = |a: &(usize, PlanRank, Stats), b: &(usize, PlanRank, Stats)| {
                    a.1.compare(b.1).then_with(|| a.0.cmp(&b.0))
                };
                // 有上下限时，单件可行仍不代表多件能同时可行。例如两个部位都只保留高速件，
                // 组合后可能全部超速。按每条约束额外保留一个最有余量的候选，分析轴也保留最高点。
                let start = indices.len();
                ranked.select_nth_unstable_by(PIECES_PER_SET, by_score);
                indices.extend(ranked[..PIECES_PER_SET].iter().map(|entry| entry.0));
                let extremes = limits
                    .iter()
                    .map(|limit| (limit.attr, limit.maximum))
                    .chain(analysis.map(|a| (a.axis, false)))
                    .chain(speed_first.then_some((3, false)))
                    .chain(
                        goal.weights
                            .iter()
                            .enumerate()
                            .filter_map(|(i, &w)| (w > 0 && useful[i]).then_some((i, false))),
                    );
                for (attr, prefer_low) in extremes {
                    let best = ranked
                        .iter()
                        .min_by(|a, b| {
                            let order = a.2[attr].total_cmp(&b.2[attr]);
                            let order = if prefer_low { order } else { order.reverse() };
                            order.then_with(|| by_score(a, b))
                        })
                        .unwrap();
                    if !indices[start..].contains(&best.0) {
                        indices.push(best.0);
                    }
                }
                approximate |= indices.len() - start < ranked.len();
            }
        }
    }
    let ranges = SlotRanges::new(items, &slots);
    let slot_pieces: [Vec<(usize, usize, [f64; 11])>; 6] = std::array::from_fn(|slot| {
        slots[slot]
            .iter()
            .map(|&index| {
                let piece = items[index];
                (index, piece.set, piece.values)
            })
            .collect()
    });
    let mut candidates = Vec::with_capacity(BEAM_WIDTH);
    candidates.push(initial);
    let mut next = Vec::new();
    let limit = goal.effective_plan_limit();
    let mut frontier = Frontier::default();
    let mut finalists = Finalists::with_limit(limit);
    let finish = |state: &Partial, approximate| {
        (
            state.build(inventory, hero, imprint, &accessories, approximate, &score),
            state.plan_rank(),
        )
    };
    let mut ranked = Vec::new();
    let mut damage_cutoff = f64::NEG_INFINITY;
    let ordered = |left: &(f64, Partial), right: &(f64, Partial)| {
        right
            .0
            .total_cmp(&left.0)
            .then_with(|| rank(&left.1, &right.1))
    };
    for (slot, options) in slot_pieces.iter().enumerate() {
        let last = slot == 5;
        // 只记录本轮每个组合最先未通过的一项，避免把部分候选的极值当成全局上限。
        let mut rejected = [[(0usize, 0.0_f64); 2]; LABELS.len()];
        let mut duplicate = None;
        let mask = ALL_SLOTS & (ALL_SLOTS << (slot + 1));
        let rest = ranges.remaining(mask);
        let combinations = candidates.len() * options.len();
        let rank_intermediate = !last && !full && combinations > BEAM_WIDTH;
        let speed_bound =
            (speed_first && rank_intermediate).then(|| SpeedBound::new(items, &slots[slot + 1..]));
        let mut spread = std::collections::BTreeMap::new();
        next.clear();
        if !last {
            next.reserve(combinations.min(BEAM_BATCH));
        }
        for previous in &candidates {
            for &(index, piece_set, piece_values) in options {
                if single_effect_set(piece_set)
                    && previous.counts[piece_set] >= if goal.full_sets { 2 } else { 3 }
                {
                    duplicate = Some(piece_set);
                    continue;
                }
                let mut state = *previous;
                state.indices[slot] = index;
                state.add_set(piece_set, !inactive[piece_set]);
                if goal.full_sets && !can_finish_sets(&state.counts, &rest.possible, 5 - slot as u8)
                {
                    continue;
                }
                for (dst, value) in state.values.iter_mut().zip(piece_values) {
                    *dst += value;
                }
                if !required_sets.is_empty()
                    && set_shortage(&required_sets, &ranges.slots, &state.counts, mask).is_some()
                {
                    continue;
                }
                let raw = last.then(|| state.uncapped(hero));
                let violation = if !constrained {
                    None
                } else if let Some(stats) = &raw {
                    limits.iter().find_map(|&limit| {
                        let value = stats[limit.attr];
                        limit.rejects(value).then_some((limit, value))
                    })
                } else {
                    violates_bounds(&state, &rest)
                };
                if let Some((limit, value)) = violation {
                    let attr = limit.attr;
                    let high = limit.maximum;
                    let (count, closest) = &mut rejected[attr][usize::from(high)];
                    if *count == 0 || (high && value < *closest) || (!high && value > *closest) {
                        *closest = value;
                    }
                    *count += 1;
                    continue;
                }
                let set = piece_set;
                let size = SETS[set].2;
                let weight = weights[set];
                let remainder = state.counts[set] % size;
                if weight < 0 {
                    state.preference += weight;
                } else if remainder == 0 {
                    state.preference += weight * i16::from(size);
                }
                if let Some(raw) = raw {
                    let stats = effective(raw);
                    let estimate = damage_score(&state, stats);
                    if estimate.is_some_and(|value| value < damage_cutoff) {
                        continue;
                    }
                    if speed_first {
                        state.speed_priority = stats[3];
                    }
                    let parts = score(raw, &state.counts, true);
                    state.score = parts.total;
                    if analysis.is_none() {
                        state.target = parts.target;
                        state.weighted = parts.weighted;
                    } else {
                        state.weighted = state.score;
                    }
                    if let Some(a) = analysis {
                        let value = a.target.value(stats, state.score, estimate);
                        frontier.insert(stats[a.axis], value, state);
                    } else if let Some(value) = estimate {
                        ranked.push((value, state));
                        if ranked.len() == 2 * limit {
                            damage_cutoff = ranked.select_nth_unstable_by(limit - 1, ordered).1.0;
                            ranked.truncate(limit);
                        }
                    } else {
                        finalists.push(state);
                    }
                    continue;
                }
                if rank_intermediate {
                    let raw = state.uncapped(hero);
                    let stats = effective(raw);
                    let priority = partial_rank(&state, raw, stats);
                    state.target = priority.target;
                    state.weighted = priority.weighted;
                    state.score = priority.score;
                    if let Some(bound) = &speed_bound {
                        state.speed_priority = bound
                            .best(&state, hero)
                            .min(goal.maximum[3].unwrap_or(f64::INFINITY));
                    }
                    if has_minimum {
                        state.weighted += proximity(stats, goal);
                    }
                    if let Some(a) = analysis {
                        let key = (stats[a.axis] * 100.).round() as i64;
                        let prior = spread.entry(key).or_insert(state);
                        if rank(&state, prior).is_lt() {
                            *prior = state;
                        }
                    }
                }
                next.push(state);
                // 各批使用相同的排名和套装保留条件，避免为整层分配数十万份状态。
                if rank_intermediate && next.len() == BEAM_BATCH {
                    approximate = true;
                    retain_candidates(&mut next, 5 - slot as u8, &rest.possible, &inactive);
                }
            }
        }
        if last && !frontier.0.is_empty() {
            return Ok(frontier
                .finish(limit)
                .into_iter()
                .map(|state| finish(&state, approximate))
                .collect());
        }
        if last && !ranked.is_empty() {
            ranked.sort_unstable_by(ordered);
            return Ok(ranked
                .into_iter()
                .take(limit)
                .map(|(_, state)| finish(&state, approximate))
                .collect());
        }
        if last && !finalists.plans.is_empty() {
            break;
        }
        if next.is_empty() {
            let scope = if approximate {
                "快速搜索"
            } else {
                "本次筛选"
            };
            if let Some((index, &(count, closest))) = rejected
                .iter()
                .flatten()
                .enumerate()
                .max_by_key(|(_, (n, _))| *n)
                && count > 0
            {
                let attr = index / 2;
                let unit = if attr >= 4 { "%" } else { "" };
                let (bound, target, best) = if index % 2 == 0 {
                    ("下限", goal.minimum[attr], "最高")
                } else {
                    ("上限", goal.maximum[attr].unwrap(), "最低")
                };
                return Err(format!(
                    "{}{bound} {target}{unit}，{scope}未通过\n筛到{}时，{count} 个组合因{}被排除，{best}为 {closest}{unit}",
                    LABELS[attr], SLOTS[slot], LABELS[attr]
                ));
            }
            if let Some(set) = duplicate {
                return Err(format!(
                    "{scope}无法完成配装：{}套不可叠加，请为{}或其他部位保留不同套装的装备",
                    SETS[set].1, SLOTS[slot]
                ));
            }
            if goal.full_sets {
                return Err(format!(
                    "{scope}未找到完整套装（4+2 或 2+2+2），请放宽条件或关闭「套装」"
                ));
            }
            let sets = required_sets
                .iter()
                .map(|&(id, n)| format!("{} {n}件", SETS[id].1))
                .collect::<Vec<_>>()
                .join("、");
            return Err(format!(
                "{scope}选到{}时，剩余部位无法凑齐{sets}",
                SLOTS[slot]
            ));
        }
        if rank_intermediate {
            if next.len() > BEAM_WIDTH {
                approximate = true;
                retain_candidates(&mut next, 5 - slot as u8, &rest.possible, &inactive);
            }
            if !spread.is_empty() {
                let existing: std::collections::HashSet<_> =
                    next.iter().map(|p| p.indices).collect();
                let stride = spread.len().div_ceil(96);
                next.extend(
                    spread
                        .into_values()
                        .rev()
                        .step_by(stride)
                        .filter(|state| !existing.contains(&state.indices)),
                );
            }
        }
        std::mem::swap(&mut candidates, &mut next);
    }
    Ok(finalists
        .ordered()
        .iter()
        .map(|state| finish(state, approximate))
        .collect())
}

// 按实穿件数判断，与「纯净」的有效属性判定分开。末槽 remaining 为 0 时等价于每组均完整。
pub(super) fn can_finish_sets(
    counts: &[u8; SETS.len()],
    available: &[u8; SETS.len()],
    remaining: u8,
) -> bool {
    let mut free = remaining;
    for (set, &count) in counts.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let size = SETS[set].2;
        let missing = (size - count % size) % size;
        if missing > free || missing > available[set] {
            return false;
        }
        free -= missing;
    }
    true
}

const EXACT_LIMIT: usize = 32_768;

pub fn full_search(counts: [usize; 6]) -> bool {
    counts.into_iter().fold(1usize, usize::saturating_mul) <= EXACT_LIMIT
}

// 按三种指定套装的已满足件数合并计数。相同计数下，后续部位的可选装备完全相同。
// 例：每个部位都有几百件散件时，指定 4+2 后仍可能只剩几十种搭配。
pub(super) fn fits_exact_search(
    items: &[&Piece],
    slots: &[Vec<usize>; 6],
    required: &[(usize, u8)],
) -> bool {
    if full_search(slots.each_ref().map(Vec::len)) {
        return true;
    }
    if required.is_empty() {
        return false;
    }
    let mut target = [0; 3];
    let mut group = [3; SETS.len()];
    for (i, &(set, need)) in required.iter().enumerate() {
        target[i] = need;
        group[set] = i;
    }
    let mut ways = std::collections::BTreeMap::from([([0u8; 3], 1usize)]);
    for indices in slots {
        let mut counts = [0usize; 4];
        for &index in indices {
            counts[group[items[index].set]] += 1;
        }
        let mut next = std::collections::BTreeMap::new();
        for (progress, n) in ways {
            for (i, count) in counts.into_iter().enumerate() {
                if count == 0 {
                    continue;
                }
                let mut reached = progress;
                if i < required.len() {
                    reached[i] = (reached[i] + 1).min(target[i]);
                }
                let total = next.entry(reached).or_insert(0usize);
                *total = total.saturating_add(n.saturating_mul(count));
            }
        }
        ways = next;
    }
    ways.get(&target).copied().unwrap_or_default() <= EXACT_LIMIT
}

const BEAM_WIDTH: usize = 384;
const BEAM_BATCH: usize = 4096;
const PIECES_PER_SET: usize = 18;

// 四种速度套装均需四件，最多激活其中一种。逐套计算剩余部位从最快散件
// 换成该套装的最小速度损失，避免漏掉尚未凑齐的高速组合。
struct SpeedBound {
    fastest: f64,
    costs: [[f64; 5]; 4],
}

impl SpeedBound {
    const SET_IDS: [usize; 4] = [3, 14, 18, 22];

    fn new(items: &[&Piece], remaining: &[Vec<usize>]) -> Self {
        let mut fastest = 0.;
        let mut losses = [[f64::INFINITY; 6]; 4];
        for (slot, options) in remaining.iter().enumerate() {
            let mut best = 0_f64;
            let mut by_set = [f64::NEG_INFINITY; SETS.len()];
            for &idx in options {
                let piece = items[idx];
                best = best.max(piece.values[3]);
                by_set[piece.set] = by_set[piece.set].max(piece.values[3]);
            }
            fastest += best;
            for (i, set) in Self::SET_IDS.into_iter().enumerate() {
                losses[i][slot] = best - by_set[set];
            }
        }
        let costs = losses.map(|mut loss| {
            loss.sort_unstable_by(f64::total_cmp);
            let mut costs = [0.; 5];
            for n in 1..=4 {
                costs[n] = costs[n - 1] + loss[n - 1];
            }
            costs
        });
        Self { fastest, costs }
    }

    fn best(&self, state: &Partial, hero: &Hero) -> f64 {
        let mut extra = [0.; 11];
        extra[3] = self.fastest;
        let mut best = state.attribute(hero, 3, &extra, |_| 0);
        for (i, set) in Self::SET_IDS.into_iter().enumerate() {
            let need = SETS[set].2.saturating_sub(state.counts[set]);
            let loss = self.costs[i][usize::from(need)];
            if loss.is_finite() {
                extra[3] = self.fastest - loss;
                best = best.max(
                    state.attribute(hero, 3, &extra, |s| if s == set { SETS[s].2 } else { 0 }),
                );
            }
        }
        best
    }
}

// 共用一个有界候选池，截断与输出采用同一排序，不给特定套装预留名额。
pub(super) struct Finalists {
    plans: Vec<Partial>,
    cutoff: Option<Partial>,
    limit: usize,
}

#[cfg(test)]
impl Default for Finalists {
    fn default() -> Self {
        Self::with_limit(PLAN_LIMIT)
    }
}

impl Finalists {
    fn with_limit(limit: usize) -> Self {
        let limit = limit.clamp(PLAN_LIMIT_MIN, PLAN_LIMIT_MAX);
        Self {
            plans: Vec::with_capacity(2 * limit),
            cutoff: None,
            limit,
        }
    }

    pub(super) fn push(&mut self, state: Partial) {
        if self
            .cutoff
            .as_ref()
            .is_some_and(|cutoff| rank(&state, cutoff).is_gt())
        {
            return;
        }
        self.plans.push(state);
        if self.plans.len() == 2 * self.limit {
            self.cutoff = Some(*self.plans.select_nth_unstable_by(self.limit - 1, rank).1);
            self.plans.truncate(self.limit);
        }
    }

    pub(super) fn ordered(mut self) -> Vec<Partial> {
        self.plans.sort_unstable_by(rank);
        self.plans.truncate(self.limit);
        self.plans
    }
}

pub(super) fn retain_candidates(
    next: &mut Vec<Partial>,
    remaining: u8,
    available: &[u8; 24],
    inactive: &[bool; SETS.len()],
) {
    if next.len() <= BEAM_WIDTH {
        return;
    }
    next.select_nth_unstable_by(BEAM_WIDTH, rank);
    // 不能让高分散件在第五槽之前就挤掉两种完整组合。检查已用套装能否补齐。
    let can_complete = |state: &Partial, four: bool| {
        if !four && !state.unmatched_pairs.is_some_and(|odd| odd <= remaining) {
            return false;
        }
        let mut seen = [false; 2];
        for (i, &count) in state.counts.iter().enumerate() {
            if count == 0 {
                continue;
            }
            if inactive[i] {
                return false;
            }
            let size = SETS[i].2;
            if four {
                let group = usize::from(size == 4);
                if seen[group] || count > size || count + available[i] < size {
                    return false;
                }
                seen[group] = true;
            } else if count % 2 > available[i] {
                return false;
            }
        }
        true
    };
    let mut keep = BEAM_WIDTH;
    for four in [true, false] {
        let fits = |p: &Partial| can_complete(p, four);
        let wanted = 48usize.saturating_sub(next[..BEAM_WIDTH].iter().filter(|p| fits(p)).count());
        if wanted == 0 {
            continue;
        }
        let mut end = keep;
        for index in keep..next.len() {
            if fits(&next[index]) {
                next.swap(index, end);
                end += 1;
            }
        }
        if end - keep > wanted {
            next[keep..end].select_nth_unstable_by(wanted, rank);
        }
        keep += wanted.min(end - keep);
    }
    next.truncate(keep);
}

impl Partial {
    pub(super) fn build(
        &self,
        inventory: &Inventory,
        hero: &Hero,
        imprint: Option<Imprint>,
        accessories: &Accessories,
        approximate: bool,
        score: &impl Fn(Stats, &[u8; 24], bool) -> Score,
    ) -> Build {
        let raw = self.uncapped(hero);
        let (stats, overflow) = split_stats(raw);
        let parts = score(raw, &self.counts, true);
        Build {
            accessories: accessories.clone(),
            imprint,
            stats,
            overflow,
            score: (parts.total * 10.).round() / 10.,
            score_detail: parts.into_detail(hero),
            approximate,
            sets: SETS
                .iter()
                .enumerate()
                .flat_map(|(index, entry)| {
                    std::iter::repeat_n(
                        entry.1.to_owned(),
                        usize::from(if single_effect_set(index) {
                            (self.counts[index] / entry.2).min(1)
                        } else {
                            self.counts[index] / entry.2
                        }),
                    )
                })
                .collect(),
            pieces: self
                .indices
                .iter()
                .map(|index| inventory.items[*index].clone())
                .collect(),
        }
    }
}

pub(super) fn rank(left: &Partial, right: &Partial) -> std::cmp::Ordering {
    right
        .speed_priority
        .total_cmp(&left.speed_priority)
        .then_with(|| left.plan_rank().compare(right.plan_rank()))
        .then_with(|| left.indices.cmp(&right.indices))
}

pub(super) fn proximity(stats: Stats, goal: &Goal) -> f64 {
    stats
        .iter()
        .zip(goal.minimum)
        .filter(|(_, min)| *min > 0.)
        .map(|(value, min)| (value / min).min(1.) * 130.)
        .sum()
}
