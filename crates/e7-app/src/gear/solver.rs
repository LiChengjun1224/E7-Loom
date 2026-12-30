use super::*;

pub const PLAN_LIMIT: usize = 30;
pub const PLAN_LIMIT_MIN: usize = 10;
pub const PLAN_LIMIT_MAX: usize = 100;

fn default_plan_limit() -> usize {
    PLAN_LIMIT
}
const PREFERRED_SET_BONUS: i16 = 2;
const AVOIDED_SET_PENALTY: i16 = 4;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    Damage,
    Fast,
    Attack,
    Bruiser,
    Defense,
    Tank,
    Support,
    Control,
    Opener,
    Resist,
    Disruptor,
    Counter,
    Drain,
    BulkyAttack,
}

impl Hero {
    // 命中套不是命中收益的必要条件。弱化套表已筛选关键弱化/驱散，转职新增效果另查技能树。
    fn utility_hit(&self) -> bool {
        !self.avoid_sets.iter().any(|s| s == "HitSet")
            && (self.gear_sets.iter().any(|s| s == "WeakeningSet")
                // 推荐表已排除不吃命中的技能；另纳入主流面板明确堆命中的英雄。
                || (self.positioning.is_some() && self.reference(0, 6).is_some_and(|target| target >= 65.))
                || specialty::info(&self.id).is_some_and(|sc| {
                    sc.new_effects
                        .iter()
                        .flat_map(|effects| effects.iter())
                        .any(|name| {
                            skills::effect_by_name(name)
                                .is_some_and(|effect| effect.kind == "debuff")
                        })
                }))
    }

    /// 技能机制、转职符文、自阵刻印或推荐方案与夹攻相关，且面板夹攻率未达上限。
    pub(crate) fn utility_dual(&self) -> bool {
        if self.base[8] + self.passive[8] >= DUAL_CAP
            || self.avoid_sets.iter().any(|s| s == "UnitySet")
        {
            return false;
        }
        self.growth[8] > 0.
            || self.gear_sets.iter().any(|s| s == "UnitySet")
            || self.imprints.self_is_dual()
            // 技能机制自身吃夹攻率或发动夹攻触发强收益：
            // c3032 塔拉诺尔禁卫队员、c5009 暑假夏绿蒂、c1097 暴击型卡农、c1178 赫卡特。
            || matches!(self.id.as_str(), "c3032" | "c5009" | "c1097" | "c1178")
            // 转职技能树含夹攻率符文且未触顶（c4062 缪斯黎玛 +2%、c4103 自卫队队长格伦 +2%；
            // c4035 指挥官萝里娜 +27% 已触顶 30% 上限，由上方上限检查拦截避免再堆溢出）。
            || specialty::info(&self.id).is_some_and(|sc| sc.coop_bonus > 0.)
    }

    pub fn position_name(&self) -> &'static str {
        match self.recommended() {
            Style::Tank if self.utility_hit() => "承伤干扰",
            Style::Support if self.utility_hit() => "高速辅助干扰",
            Style::Resist if self.utility_hit() => "高抗辅助干扰",
            Style::Defense if !self.crit_needed() => "防御输出",
            style => style.name(),
        }
    }
}

impl Style {
    pub const ALL: [Self; 14] = [
        Self::Damage,
        Self::Fast,
        Self::Attack,
        Self::BulkyAttack,
        Self::Bruiser,
        Self::Defense,
        Self::Counter,
        Self::Drain,
        Self::Tank,
        Self::Resist,
        Self::Support,
        Self::Opener,
        Self::Control,
        Self::Disruptor,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Damage => "暴击输出",
            Self::Fast => "高速输出",
            Self::Attack => "纯攻击",
            Self::Bruiser => "生命斗士",
            Self::Defense => "防御输出",
            Self::Tank => "承伤",
            Self::Support => "高速辅助",
            Self::Control => "先手控制",
            Self::Opener => "极限抢速",
            Self::Resist => "高抗辅助",
            Self::Disruptor => "肉控干扰",
            Self::Counter => "反击斗士",
            Self::Drain => "吸血续航",
            Self::BulkyAttack => "攻血坦打",
        }
    }
    fn score(self, stats: Stats, hero: &Hero, automatic: bool, cap: f64) -> f64 {
        let [atk, hp, def, spd, chance, damage, hit, resist, dual] = stats;
        let crit = if !hero.crit || (automatic && !hero.crit_needed()) {
            1.
        } else if automatic && hero.crit_damage_only {
            damage / 100.
        } else {
            let chance = (chance + (100. - cap)).clamp(0., 100.);
            1. + chance * (damage - 100.) / 10000.
        };
        let speed = spd / 200.;
        let bulk = (hp * (1. + def / 300.) / 85000.).sqrt();
        // 同为输出也按角色的主要技能成长取值，不能把生命/防御输出按攻击英雄算。
        let power = match hero.scaling.as_str() {
            "生命" => hp * crit / 54000.,
            "防御" => def * crit / 4200.,
            _ => atk * crit / 8000.,
        };
        let dual_weight = match self {
            Self::Counter | Self::Drain | Self::Bruiser | Self::Defense => 0.35,
            Self::Damage | Self::Fast | Self::Attack | Self::BulkyAttack => 0.25,
            _ => 0.1,
        };
        dual_weight * (dual - hero.base[8])
            + match self {
                Self::Damage => power * 100. + speed * 14. + bulk * 4.,
                Self::Fast => power * 64. + speed * 75. + bulk * 4.,
                Self::Attack => atk / 45. + hit * 0.12 + speed * 43.,
                Self::Bruiser => hp * crit / 900. + bulk * 37. + speed * 32.,
                Self::Defense => def * crit / 70. + bulk * 36. + speed * 32.,
                Self::Tank => bulk * 95. + speed * 34. + resist * 0.09,
                Self::Support => bulk * 52. + speed * 85. + resist * 0.20,
                Self::Control => speed * 125. + hit.min(220.) * 0.24 + bulk * 18.,
                Self::Opener => spd * 2. + hit.min(150.) * 0.04 + bulk * 6.,
                Self::Resist => bulk * 65. + speed * 50. + resist * 0.32,
                Self::Disruptor => bulk * 73. + speed * 48. + hit.min(220.) * 0.27,
                Self::Counter => power * 56. + bulk * 77. + speed * 12.,
                Self::Drain => power * 72. + bulk * 48. + speed * 32. + resist * 0.12,
                Self::BulkyAttack => atk / 55. + bulk * 65. + speed * 26. + hit * 0.08,
            }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Goal {
    pub style: Option<Style>,
    #[serde(skip_serializing_if = "Tags::is_empty")]
    pub tags: Tags,
    pub reference_build: usize,
    pub damage_skill: Option<u8>,
    pub battle: battle::Battle,
    pub target_defense: Option<u32>,
    #[serde(deserialize_with = "read_stats")]
    pub minimum: Stats,
    #[serde(deserialize_with = "read_stats")]
    pub maximum: [Option<f64>; 9],
    pub main_stats: [Option<String>; 3],
    pub min_enhance: u8,
    pub min_score: u16,
    pub min_grade: u8,
    pub min_level: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_level: Option<u16>,
    #[serde(deserialize_with = "read_stats")]
    pub weights: [u8; 9],
    pub imprint: Option<ImprintChoice>,
    pub accessories: Accessories,
    pub sets: Vec<String>,
    pub excluded_sets: Vec<String>,
    pub include_equipped: bool,
    pub only_current: bool,
    pub strict: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full_sets: bool,
    /// 将未重铸的 Lv85 +15 可重铸装备按重铸后 Lv90 属性参与配装（仅配装界面预览用）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub assume_reforge: bool,
    #[serde(deserialize_with = "read_useful")]
    pub useful: Option<[bool; 9]>,
    #[serde(default = "default_plan_limit")]
    pub plan_limit: usize,
}

impl Goal {
    pub fn effective_plan_limit(&self) -> usize {
        if self.plan_limit == 0 {
            PLAN_LIMIT
        } else {
            self.plan_limit.clamp(PLAN_LIMIT_MIN, PLAN_LIMIT_MAX)
        }
    }
}

impl Goal {
    // 套装偏好与排除项不构成独立的正向配装目标。
    pub(super) fn has_build_target(&self) -> bool {
        self.style.is_some()
            || self.tags.iter().any(|tag| {
                !matches!(
                    tag,
                    Tag::Prefer(_) | Tag::NonCrit | Tag::Slow | Tag::Guaranteed
                )
            })
    }

    pub(super) fn has_active_weights(&self, useful: &[bool; 9]) -> bool {
        self.weights
            .iter()
            .zip(useful)
            .any(|(&w, &enabled)| w > 0 && enabled)
    }

    pub(super) fn speed_first(&self, useful: &[bool; 9]) -> bool {
        self.damage_skill.is_none()
            && useful[3]
            && !self.tags.contains(&Tag::Slow)
            && (self.tags.contains(&Tag::Opener)
                || (self.style == Some(Style::Opener) && !self.tags.contains(&Tag::Cycling))
                || (!self.has_build_target()
                    && self.weights[3] == 10
                    && self
                        .weights
                        .iter()
                        .zip(useful)
                        .filter(|&(&w, &enabled)| w == 10 && enabled)
                        .count()
                        == 1))
    }

    fn preferred_sets(&self) -> Vec<usize> {
        self.tags
            .iter()
            .filter_map(|&t| match t {
                Tag::Prefer(i) if i < SETS.len() => Some(i),
                _ => None,
            })
            .collect()
    }
    fn crit_damage_limit(
        &self,
        hero: &Hero,
        useful: &[bool; 9],
        twins: bool,
        speed: f64,
    ) -> Option<f64> {
        if !(useful[5] && hero.crit) {
            return None;
        }
        let base = hero.crit_damage_score_cap(self.battle);
        Some(if twins { base - speed * 0.3 } else { base })
    }

    fn wants_crit(
        &self,
        hero: &Hero,
        useful: &[bool; 9],
        profile: Option<&traits::Profile>,
        skill_needs_crit: bool,
    ) -> bool {
        let automatic = self.style.is_none();
        let style = self.style.unwrap_or_else(|| hero.recommended());
        let style_crit = if automatic {
            hero.crit_needed() && !hero.crit_damage_only
        } else {
            matches!(
                style,
                Style::Damage
                    | Style::Fast
                    | Style::Bruiser
                    | Style::Defense
                    | Style::Counter
                    | Style::Drain
            )
        };
        let needs_crit = profile.map_or(style_crit, |p| {
            (p.crit && !p.damage_only) || (!p.custom && style_crit)
        }) || self.tags.contains(&Tag::Reference(4))
            || skill_needs_crit;
        (needs_crit || self.damage_skill.is_some() || hero.id == "c2181")
            && useful[4]
            && useful[5]
            && !(hero.id == "c2188" && self.battle.alternate)
    }

    /// 预计算属性转换提示所需的英雄上下文，供方案对比表多行复用。
    pub fn conversion_context(
        &self,
        hero: &Hero,
        inventory: Option<&Inventory>,
    ) -> ConversionContext {
        let useful = self.effective_attributes(hero);
        let core = self.core_attributes(hero);
        let profile = (!self.tags.is_empty()).then(|| traits::Profile::new(self, hero));
        let mut skill_needs_crit = false;
        let mut uses_s3 = self.damage_skill == Some(3);
        for n in 1..=3 {
            if self.tags.iter().any(|t| t.uses_skill(n)) {
                if n == 3 {
                    uses_s3 = true;
                }
                if let Some(formula) = self.equipped_formula(hero, n, inventory) {
                    let expected = formula.expected();
                    skill_needs_crit |= expected.crit() && hero.skill_crit_chance(n, 0.) < 100.;
                }
            }
        }
        let needs_crit = self.wants_crit(hero, &useful, profile.as_ref(), skill_needs_crit);
        let twins = hero.id == "c2185" && (self.battle.alternate || uses_s3);
        let style = self.style.unwrap_or_else(|| hero.recommended());
        let scaling = match hero.scaling.as_str() {
            "生命" => 1,
            "防御" => 2,
            _ => 0,
        };
        let slow = self.tags.contains(&Tag::Slow);
        ConversionContext {
            useful,
            core,
            style,
            scaling,
            slow,
            hero_base: hero.base,
            // 预转换推荐面向常驻装备面板，不受临时战斗开关「属性克制（+15% 暴击）」影响。
            cr_cap: hero.crit_rate_score_cap(),
            cd_limit: self.crit_damage_limit(hero, &useful, twins, hero.base[3]),
            twins,
            cd_base: hero.crit_damage_score_cap(self.battle),
            needs_crit,
            minimum: self.minimum,
            maximum: self.maximum,
            stat_threshold: hero.stat_threshold().map(|(idx, target, _)| (idx, target)),
        }
    }

    pub fn effective_attributes(&self, hero: &Hero) -> [bool; 9] {
        let style = self.style.unwrap_or_else(|| hero.recommended());
        let mut useful = self.useful.unwrap_or_else(|| {
            let mut mask = match style {
                Style::Tank | Style::Support | Style::Resist => {
                    [false, true, true, true, false, false, false, true, false]
                }
                Style::Control | Style::Disruptor | Style::Opener => {
                    [false, true, true, true, false, false, true, false, false]
                }
                Style::Attack | Style::BulkyAttack => {
                    [true, true, true, true, false, false, true, false, false]
                }
                Style::Drain => [true, true, true, true, true, true, false, true, false],
                Style::Damage | Style::Fast | Style::Bruiser | Style::Defense | Style::Counter => {
                    [true, true, true, true, true, true, false, false, false]
                }
            };
            if self.style.is_none()
                && matches!(hero.scaling.as_str(), "生命" | "防御")
                && matches!(
                    style,
                    Style::Bruiser
                        | Style::Defense
                        | Style::Counter
                        | Style::Drain
                        | Style::Fast
                        | Style::Damage
                )
            {
                mask[0] = false;
            }
            if self.style.is_none() && hero.positioning.is_some() {
                mask[4] = hero.crit_needed() && !hero.crit_damage_only;
                mask[5] = hero.crit_needed();
                if hero.id == "c1133" {
                    mask[0] = true;
                    if self.tags.contains(&Tag::Damage) || self.tags.contains(&Tag::DamageCycle) {
                        mask[4..6].fill(true);
                    }
                }
                if hero.id == "c2181" {
                    mask[4..6].fill(true);
                }
                if hero.growth[0] >= 0.25 {
                    mask[0] = true;
                }
                if hero.growth[6] > 0.
                    || hero.gear_sets.iter().any(|key| key == "HitSet")
                    || hero.utility_hit()
                {
                    mask[6] = true;
                }
                if hero.growth[7] > 0. {
                    mask[7] = true;
                }
            }
            if hero.id == "c2128" {
                mask[7] = false;
            }
            if hero.utility_dual() {
                mask[8] = true;
            }
            mask[6] &= !hero.avoid_sets.iter().any(|key| key == "HitSet");
            if !self.tags.is_empty() {
                traits::Profile::new(self, hero).apply(&mut mask);
            }
            if let Some(skill) = self.skill_attributes(hero) {
                if self.style.is_none()
                    && !self.tags.contains(&Tag::Crit)
                    && !self.tags.contains(&Tag::Guaranteed)
                {
                    mask[4..6].fill(false);
                }
                for (flag, active) in mask.iter_mut().zip(skill) {
                    *flag |= active;
                }
            }
            if let Some((source, dest, _)) = hero.conversion(self.battle.alternate)
                && (mask[dest] || self.minimum[dest] > 0. || self.weights[dest] > 0)
            {
                mask[source] = true;
            }
            for (index, flag) in mask.iter_mut().enumerate() {
                *flag |= self.minimum[index] > 0. || self.weights[index] != 0;
            }
            for set in self.preferred_sets() {
                if let Some(i) = Self::set_attribute(set) {
                    mask[i] = true;
                }
            }
            for name in &self.sets {
                if let Some(set) = SETS.iter().position(|s| s.0 == name || s.1 == name)
                    && let Some(i) = Self::set_attribute(set)
                {
                    mask[i] = true;
                }
            }
            mask
        });
        for (index, flag) in useful.iter_mut().enumerate() {
            if self.tags.iter().any(|tag| tag.excludes(index)) {
                *flag = false;
            }
        }
        useful[4] &= self.score_cap(hero) > 0.;
        if hero.id == "c2188" && self.battle.alternate {
            useful[4..6].fill(false);
        }
        useful[5] &= hero.crit;
        useful[6] |= self.sets.iter().any(|name| matches_set(5, name));
        useful[8] |=
            self.sets.iter().any(|name| matches_set(UNITY_SET, name)) || self.minimum[8] > 0.;
        useful
    }

    pub fn core_attributes(&self, hero: &Hero) -> [bool; 9] {
        let mut core = [false; 9];
        let power = match hero.scaling.as_str() {
            "生命" => 1,
            "防御" => 2,
            _ => 0,
        };
        let style = self.style.unwrap_or_else(|| hero.recommended());
        let indexes: &[usize] = match style {
            Style::Damage | Style::Counter | Style::Drain => &[power, 4, 5],
            Style::Fast => &[power, 3, 4, 5],
            Style::Bruiser => &[1, 4, 5],
            Style::Defense => &[2, 4, 5],
            Style::Tank => &[1, 2],
            Style::Support => &[1, 3, 7],
            Style::Resist => &[1, 2, 7],
            Style::Control | Style::Disruptor => &[3, 6],
            Style::Opener => &[3],
            Style::Attack => &[0, 3],
            Style::BulkyAttack => &[0, 1],
        };
        for &index in indexes {
            core[index] = true;
        }
        if self.style.is_none() {
            if style == Style::Tank && hero.utility_hit() {
                core[3] = true;
            }
            if hero.positioning.is_some() && !hero.crit_needed() && hero.id != "c2181" {
                core[4..6].fill(false);
            }
            if hero.crit_damage_only && hero.id != "c2129" {
                core[4] = false;
            }
            if hero.growth[0] >= 0.25
                && matches!(style, Style::Control | Style::Opener | Style::Disruptor)
            {
                core[0] = true;
            }
            if let Some((idx, _, _)) = hero.stat_threshold() {
                core[idx] = true;
            }
        }
        core
    }

    fn inactive_set(&self, hero: &Hero, set: usize, useful: &[bool; 9]) -> bool {
        let key = SETS[set].0;
        if self.sets.iter().any(|name| matches_set(set, name)) {
            return false;
        }
        match key {
            "SpeedSet" if self.tags.contains(&Tag::Slow) => true,
            "CriticalSet"
                if self.tags.contains(&Tag::NonCrit) || self.tags.contains(&Tag::Guaranteed) =>
            {
                true
            }
            "DestructionSet" if self.tags.contains(&Tag::NonCrit) => true,
            "TorrentSet" if !useful[0] && !useful[5] && !self.tags.contains(&Tag::Prefer(set)) => {
                true
            }
            "HitSet" => !useful[6],
            "UnitySet" => !useful[8],
            "CriticalSet" => {
                hero.crit_rate_score_cap() == 0. || (hero.crit_damage_only && !useful[4])
            }
            "DestructionSet" => !hero.crit,
            _ => {
                !self.tags.contains(&Tag::Prefer(set))
                    && hero.avoid_sets.iter().any(|name| name == key)
            }
        }
    }

    fn clean_piece(piece: &Piece, useful: &[bool; 9]) -> bool {
        let set_attribute = Self::set_attribute(piece.set);
        (piece.slot < 3 || useful[piece.main.index])
            && piece.subs.iter().all(|stat| useful[stat.index])
            && set_attribute.is_none_or(|index| useful[index])
    }

    fn set_attribute(set: usize) -> Option<usize> {
        match set {
            0 | 20 => Some(1),
            1 => Some(2),
            2 => Some(0),
            3 | 14 | 18 | 22 => Some(3),
            4 => Some(4),
            5 => Some(6),
            6 => Some(5),
            9 => Some(7),
            UNITY_SET => Some(8),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn accepts(&self, piece: &Piece, hero: &Hero, record: Option<&Worn>) -> bool {
        self.piece_filter(hero, record)(piece).is_none()
    }

    /// 只计首个未通过条件，防止同一件重复出现在多个排除计数里。
    pub fn piece_filter<'a>(
        &'a self,
        hero: &'a Hero,
        record: Option<&'a Worn>,
    ) -> impl Fn(&Piece) -> Option<&'static str> + 'a {
        let excluded: [_; SETS.len()] =
            std::array::from_fn(|set| self.excluded_sets.iter().any(|name| matches_set(set, name)));
        let strict = self.strict.then(|| {
            let useful = self.effective_attributes(hero);
            let inactive: [_; SETS.len()] = std::array::from_fn(|set| {
                self.inactive_set(hero, set, &useful)
                    || (self.style.is_none()
                        && !self.sets.iter().any(|name| matches_set(set, name))
                        && matches!(Self::set_attribute(set), Some(i @ (4 | 5)) if !useful[i]))
            });
            (useful, inactive)
        });
        move |piece| {
            if piece.locked {
                return Some("已锁定");
            }
            if piece.owner == "归属冲突" {
                return Some("归属冲突");
            }
            if !piece.owner.is_empty()
                && !(if self.only_current {
                    owned_by(piece, hero, record)
                } else {
                    self.include_equipped
                })
            {
                return Some(if self.only_current {
                    "其他英雄已佩戴"
                } else {
                    "已佩戴"
                });
            }
            if piece.level < self.min_level
                || self
                    .max_level
                    .is_some_and(|max| piece.level == 0 || piece.level > max)
            {
                return Some("装备等级");
            }
            if piece.grade < self.min_grade {
                return Some("品质");
            }
            if piece.enhance < self.min_enhance {
                return Some("强化等级");
            }
            if excluded[piece.set] {
                return Some("排除套装");
            }
            if piece.slot >= 3
                && self.main_stats[piece.slot - 3]
                    .as_deref()
                    .is_some_and(|name| name != ATTRS[piece.main.key()])
            {
                return Some("主属性");
            }
            if self.min_score > 0 && piece.equipment_score() < u32::from(self.min_score) {
                return Some("单件分数");
            }
            if let Some((useful, inactive)) = &strict
                && (inactive[piece.set] || !Self::clean_piece(piece, useful))
            {
                return Some("纯净条件");
            }
            None
        }
    }

    fn validate(&self) -> Result<(), String> {
        for &tag in &self.tags {
            if matches!(tag,Tag::Skill(n)|Tag::Shield(n)|Tag::Heal(n) if !(1..=3).contains(&n))
                || matches!(tag,Tag::Reference(i) if i>=8)
                || matches!(tag,Tag::Link(link) if !link.valid())
            {
                return Err("无效的技能、面板参考或组合词条".into());
            }
            if let Tag::Prefer(id) = tag
                && id >= SETS.len()
            {
                return Err("未知偏好套装".into());
            }
            if self.tags.iter().any(|&other| tag.conflicts(other)) {
                return Err("配装目标互斥，请检查暴击、速度和自定义组合".into());
            }
        }
        if self
            .max_level
            .is_some_and(|max| max == 0 || max < self.min_level)
        {
            return Err("装备等级上限须为正数且不低于下限".into());
        }
        if self.battle.reduction > 100
            || self.battle.hit > 4
            || self.battle.pen_resist > 100
            || self.battle.flags & 3 == 3
            || self.battle.flags > 4095
            || (!self.battle.template && self.battle != battle::Battle::default())
        {
            return Err("请检查战斗参数".into());
        }
        if self.damage_skill.is_some_and(|v| !(1..=3).contains(&v))
            || self.target_defense.is_some_and(|v| v > 9999)
        {
            return Err("技能须选 S1 至 S3，目标防御须在 0 至 9999 之间".into());
        }
        let mut seen = [false; SETS.len()];
        for name in &self.sets {
            if let Some(index) = SETS.iter().position(|s| s.0 == name || s.1 == name)
                && single_effect_set(index)
                && std::mem::replace(&mut seen[index], true)
            {
                return Err(format!("{}套不可叠加，只能指定一组", SETS[index].1));
            }
        }
        if self.sets.len() > 3 || self.min_enhance > 15 || self.min_grade > 5 {
            return Err("请检查套装数量、最低强化和品质".into());
        }
        for name in &self.excluded_sets {
            let index = (0..SETS.len())
                .find(|index| matches_set(*index, name))
                .ok_or_else(|| format!("未知套装 {name}"))?;
            if self
                .sets
                .iter()
                .any(|required| matches_set(index, required))
            {
                return Err(format!("{}套装不能同时必选和排除", SETS[index].1));
            }
        }
        for (index, label) in LABELS.iter().enumerate() {
            if self.weights[index] > 10 {
                return Err(format!("{label}权重应为 0 至 10"));
            }
            let min = self.minimum[index];
            let cap = match index {
                4 | 5 => CRIT_CAPS[index - 4],
                8 => DUAL_CAP,
                _ => f64::INFINITY,
            };
            if min > cap {
                return Err(format!("{label}下限不能超过 {cap}%"));
            }
            if !min.is_finite()
                || min < 0.
                || self.maximum[index].is_some_and(|max| !max.is_finite() || max < min)
            {
                return Err(format!("{label}范围无效，请检查上下限"));
            }
        }
        for (index, name) in self.main_stats.iter().enumerate() {
            if name
                .as_ref()
                .is_some_and(|value| !ATTRS.contains(&value.as_str()))
            {
                return Err(format!("{}主属性无效", SLOTS[index + 3]));
            }
        }
        Ok(())
    }

    pub fn selected_imprint(&self, hero: &Hero, inventory: Option<&Inventory>) -> Option<Imprint> {
        match self.imprint {
            Some(choice) => hero.imprints.get(choice),
            None => inventory?.imprint(hero),
        }
    }
}

fn matches_set(index: usize, name: &str) -> bool {
    let (key, label, _) = SETS[index];
    name == key || name == label
}

pub(super) fn owned_by(piece: &Piece, hero: &Hero, record: Option<&Worn>) -> bool {
    !piece.owner.is_empty()
        && (hero.matches_export(&piece.owner) || record.is_some_and(|entry| entry.owns(piece)))
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Overflow {
    pub crit_rate: f64,
    pub crit_damage: f64,
    pub dual_attack: f64,
}

impl Overflow {
    fn from_raw(raw: Stats) -> Self {
        let extra = |index: usize, cap: f64| {
            let diff = raw[index] - cap;
            if diff > 1e-6 { diff } else { 0. }
        };
        Self {
            crit_rate: extra(4, CRIT_CAPS[0]),
            crit_damage: extra(5, CRIT_CAPS[1]),
            dual_attack: extra(8, DUAL_CAP),
        }
    }

    pub fn amount(self, index: usize) -> f64 {
        match index {
            4 => self.crit_rate,
            5 => self.crit_damage,
            8 => self.dual_attack,
            _ => 0.,
        }
    }
}

fn effective(mut raw: Stats) -> Stats {
    raw[4] = raw[4].min(CRIT_CAPS[0]);
    raw[5] = raw[5].min(CRIT_CAPS[1]);
    raw[8] = raw[8].min(DUAL_CAP);
    raw
}

pub(super) fn split_stats(raw: Stats) -> (Stats, Overflow) {
    (effective(raw), Overflow::from_raw(raw))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConversionKind {
    Purify,
    Overflow { attr: usize },
    Repair { attr: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConversionLoss {
    /// 转换后均分持平或净增（亏损 <= 0.5 分）
    None,
    /// 轻度亏损（0.5 < 亏损 <= 3.0 分）
    Low,
    /// 中度亏损（3.0 < 亏损 <= 6.0 分）
    Medium,
    /// 较高亏损（亏损 > 6.0 分）
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConversionTarget {
    /// 目标词条键（对应 `ATTRS` 0..11，区分固定值与百分比）
    pub key: usize,
    /// 上级变换石预期区间 `[min, max]`（对照 Fribbels E7 Optimizer `constants.js`）
    pub range: (u16, u16),
    /// 是否为核心属性
    pub core: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConversionHint {
    pub sub: usize,
    pub kind: ConversionKind,
    /// 若转换此槽位可同时补足缺口，记录推荐转入的属性与当前缺口量。
    pub suggest: Option<(usize, f64)>,
    /// 对应属性的溢出量（Overflow）或缺口量（Repair）。
    pub delta: f64,
    /// 仅用于 Overflow：按当前建议转换后的剩余溢出量。
    pub remaining: f64,
    /// 按角色定位及有效属性（核心优先）筛出的合法推荐转换目标（最多 3 个）。
    pub targets: Vec<ConversionTarget>,
    /// 已知强化次数（`None` 表示导入数据未记录，按数值估算）。
    pub enhances: Option<u8>,
    /// 按原词条与首选目标上级变换石均值计算的预计评分变化（正数 = 净增，负数 = 亏损）。
    pub score_delta: f64,
    /// 预计亏损等级。
    pub loss: ConversionLoss,
}

#[derive(Clone, Debug)]
pub struct ConversionContext {
    pub useful: [bool; 9],
    pub core: [bool; 9],
    pub style: Style,
    pub scaling: usize,
    pub slow: bool,
    pub hero_base: Stats,
    pub cr_cap: f64,
    pub cd_limit: Option<f64>,
    pub cd_base: f64,
    pub twins: bool,
    pub needs_crit: bool,
    pub minimum: Stats,
    pub maximum: [Option<f64>; 9],
    pub stat_threshold: Option<(usize, f64)>,
}

impl ConversionContext {
    pub(crate) fn crit_damage_cap(&self, speed: f64) -> Option<f64> {
        self.cd_limit.map(|_| {
            if self.twins {
                self.cd_base - speed * 0.3
            } else {
                self.cd_base
            }
        })
    }
}

fn key_to_attr(key: usize) -> usize {
    if key >= 8 { key - 8 } else { key }
}

/// 装备属性转换合法性（参照游戏规则及 Fribbels E7 Optimizer `modificationFilter.js`）：
/// - 武器不能出现防御（防御% / 固定防御）
/// - 护甲不能出现攻击（攻击% / 固定攻击）
/// - 不可与主属性或其余副属性完全重复（百分比与固定数值 key 不同，允许同属性共存）
/// - 不可原样替换为自身已有词条
fn can_convert_to_key(piece: &Piece, sub_idx: usize, key: usize) -> bool {
    if key >= ATTRS.len() {
        return false;
    }
    if piece.slot == 0 && matches!(key, 2 | 10) {
        return false;
    }
    if piece.slot == 2 && matches!(key, 0 | 8) {
        return false;
    }
    if key == piece.main.key() {
        return false;
    }
    if piece.subs.get(sub_idx).is_some_and(|s| s.key() == key) {
        return false;
    }
    piece
        .subs
        .iter()
        .enumerate()
        .all(|(j, stat)| j == sub_idx || stat.key() != key)
}

fn can_replace_sub_with_attr(piece: &Piece, sub_idx: usize, attr: usize) -> bool {
    let keys: &[usize] = match attr {
        0 => &[8, 0],
        1 => &[9, 1],
        2 => &[10, 2],
        3..=7 => &[attr],
        _ => return false,
    };
    keys.iter()
        .any(|&key| can_convert_to_key(piece, sub_idx, key))
}

fn has_valid_replacement(piece: &Piece, sub_idx: usize, useful: &[bool; 9]) -> bool {
    (0..ATTRS.len()).any(|key| useful[key_to_attr(key)] && can_convert_to_key(piece, sub_idx, key))
}

/// 上级变换石（Greater Modification Gem）按强化次数对应的数值区间 `[min, max]`。
/// 数据对照 Fribbels E7 Optimizer `app/js/lib/constants.js` (`modValues.{reforged,unreforged}.greater`)。
/// `enhances` 为 0..=5（0 = 初始未强化，1 = 强化 1 次……）。
fn greater_mod_range(key: usize, reforged: bool, enhances: u8) -> (u16, u16) {
    let idx = usize::from(enhances.min(5));
    const REFORGED: [[(u16, u16); 6]; 11] = [
        [
            (44, 58),
            (72, 99),
            (101, 134),
            (123, 153),
            (149, 184),
            (194, 217),
        ], // 0 Attack
        [
            (214, 259),
            (347, 448),
            (490, 590),
            (602, 685),
            (715, 858),
            (897, 995),
        ], // 1 Health
        [
            (37, 44),
            (50, 79),
            (78, 103),
            (96, 116),
            (118, 142),
            (148, 165),
        ], // 2 Defense
        [(2, 4), (4, 6), (6, 8), (8, 11), (10, 13), (11, 14)], // 3 Speed
        [(3, 5), (5, 8), (8, 11), (11, 14), (14, 16), (16, 18)], // 4 CR
        [(5, 8), (8, 11), (11, 15), (15, 19), (19, 22), (21, 24)], // 5 CD
        [(5, 9), (10, 14), (14, 18), (18, 22), (22, 25), (24, 27)], // 6 Eff
        [(5, 9), (10, 14), (14, 18), (18, 22), (22, 25), (24, 27)], // 7 Res
        [(5, 9), (10, 14), (14, 18), (18, 22), (22, 25), (24, 27)], // 8 Atk%
        [(5, 9), (10, 14), (14, 18), (18, 22), (22, 25), (24, 27)], // 9 Hp%
        [(5, 9), (10, 14), (14, 18), (18, 22), (22, 25), (24, 27)], // 10 Def%
    ];
    const UNREFORGED: [[(u16, u16); 6]; 11] = [
        [
            (33, 47),
            (50, 77),
            (68, 101),
            (79, 109),
            (94, 129),
            (128, 151),
        ], // 0 Attack
        [
            (158, 203),
            (235, 336),
            (322, 422),
            (378, 461),
            (435, 578),
            (561, 659),
        ], // 1 Health
        [(28, 35), (32, 61), (51, 76), (60, 80), (73, 97), (94, 111)], // 2 Defense
        [(2, 4), (3, 5), (4, 6), (5, 8), (6, 9), (7, 10)],             // 3 Speed
        [(2, 4), (3, 6), (5, 8), (7, 10), (9, 11), (10, 12)],          // 4 CR
        [(4, 7), (6, 9), (8, 12), (11, 15), (13, 16), (14, 17)],       // 5 CD
        [(4, 8), (7, 11), (10, 14), (13, 17), (15, 18), (16, 19)],     // 6 Eff
        [(4, 8), (7, 11), (10, 14), (13, 17), (15, 18), (16, 19)],     // 7 Res
        [(4, 8), (7, 11), (10, 14), (13, 17), (15, 18), (16, 19)],     // 8 Atk%
        [(4, 8), (7, 11), (10, 14), (13, 17), (15, 18), (16, 19)],     // 9 Hp%
        [(4, 8), (7, 11), (10, 14), (13, 17), (15, 18), (16, 19)],     // 10 Def%
    ];
    if key >= ATTRS.len() {
        return (0, 0);
    }
    if reforged {
        REFORGED[key][idx]
    } else {
        UNREFORGED[key][idx]
    }
}

fn substat_score(key: usize, amount: f64) -> f64 {
    const RATES: [f64; 11] = [0.0972, 0.02, 0.135, 2., 1.6, 1.14, 1., 1., 1., 1., 1.];
    RATES.get(key).copied().unwrap_or(0.) * amount
}

fn estimated_enhances(piece: &Piece, sub_idx: usize) -> u8 {
    if let Some(enhances) = piece.sub_enhances.get(sub_idx).copied().flatten() {
        return enhances.min(5);
    }
    let Some(stat) = piece.subs.get(sub_idx) else {
        return 0;
    };
    let reforged = piece.level >= 88;
    let single_max = match stat.key() {
        6..=10 => 9.,
        4 => 6.,
        5 => 8.,
        3 => 5.,
        0 => {
            if reforged {
                58.
            } else {
                47.
            }
        }
        1 => {
            if reforged {
                259.
            } else {
                203.
            }
        }
        2 => {
            if reforged {
                44.
            } else {
                35.
            }
        }
        _ => 9.,
    };
    u8::from(stat.amount > single_max + 1e-4)
}

fn role_attr_priority(ctx: &ConversionContext) -> [usize; 8] {
    let p = ctx.scaling.min(2);
    let mut order = match ctx.style {
        Style::Damage | Style::Counter | Style::Drain => [5, 4, p, 3, 7, 1, 2, 0],
        Style::Fast => [3, 5, 4, p, 1, 2, 0, 6],
        Style::Bruiser => [1, 5, 4, 2, 3, 0, 7, 6],
        Style::Defense => [2, 5, 4, 1, 3, 7, 0, 6],
        Style::Tank => [1, 2, 3, 7, 6, 0, 4, 5],
        Style::Support => [3, 1, 7, 2, 6, 0, 4, 5],
        Style::Resist => [7, 1, 2, 3, 6, 0, 4, 5],
        Style::Control | Style::Disruptor => [3, 6, 1, 2, 7, 0, 4, 5],
        Style::Opener => [3, 6, 1, 2, 0, 4, 5, 7],
        Style::Attack => [0, 3, 6, 1, 2, 7, 4, 5],
        Style::BulkyAttack => [0, 1, 2, 3, 6, 7, 4, 5],
    };
    // 去重并补齐剩余属性（例如 scaling == 1 时避免 1 重复、漏掉 6）。
    let mut seen = [false; 8];
    let mut dedup = [0usize; 8];
    let mut len = 0;
    for attr in order.into_iter().chain(0..8) {
        if !seen[attr] {
            seen[attr] = true;
            dedup[len] = attr;
            len += 1;
        }
    }
    order = dedup;
    // 慢速配装下，速度降权到其余属性之后。
    if ctx.slow
        && let Some(pos) = order.iter().position(|&a| a == 3)
    {
        let spd = order[pos];
        for i in pos..7 {
            order[i] = order[i + 1];
        }
        order[7] = spd;
    }
    order
}

fn recommend_conversion_targets(
    piece: &Piece,
    hint: &ConversionHint,
    ctx: &ConversionContext,
    raw: &Stats,
    cd_cap: Option<f64>,
) -> Vec<ConversionTarget> {
    const EPS: f64 = 1e-4;
    let reforged = piece.level >= 88;
    let enhances = estimated_enhances(piece, hint.sub);
    let order = role_attr_priority(ctx);
    let rank_of = |attr: usize| order.iter().position(|&a| a == attr).unwrap_or(8);
    let is_capped = |attr: usize| -> bool {
        (attr == 4 && ctx.cr_cap > 0. && raw[4] >= ctx.cr_cap - EPS)
            || (attr == 5 && cd_cap.is_some_and(|cap| raw[5] >= cap - EPS))
            || ctx.maximum[attr].is_some_and(|max| raw[attr] >= max - EPS)
    };

    let ban_attr = match hint.kind {
        ConversionKind::Overflow { attr } => Some(attr),
        _ => None,
    };
    let only_attr = match hint.kind {
        ConversionKind::Repair { attr } => Some(attr),
        _ => None,
    };
    let preferred_attr = hint.suggest.map(|(attr, _)| attr);

    let mut scored: Vec<((u8, u8, usize), ConversionTarget)> = Vec::new();
    for key in 0..ATTRS.len() {
        let attr = key_to_attr(key);
        if !ctx.useful[attr] || !can_convert_to_key(piece, hint.sub, key) {
            continue;
        }
        if ban_attr == Some(attr) {
            continue;
        }
        if only_attr.is_some_and(|target| target != attr) {
            continue;
        }
        let capped = is_capped(attr);
        // 溢出转换绝不推荐转入同样已达上限的属性。
        if ban_attr.is_some() && capped {
            continue;
        }
        let is_flat = key < 3;
        let is_core = ctx.core[attr];
        let tier = if preferred_attr == Some(attr) && !is_flat {
            0
        } else if preferred_attr == Some(attr) {
            1
        } else if !capped && is_core && !is_flat {
            2
        } else if !capped && !is_flat {
            3
        } else if !capped && is_core {
            4
        } else if !capped {
            5
        } else if is_core && !is_flat {
            6
        } else {
            7
        };
        let target = ConversionTarget {
            key,
            range: greater_mod_range(key, reforged, enhances),
            core: is_core,
        };
        scored.push(((tier, u8::from(is_flat), rank_of(attr)), target));
    }
    scored.sort_by_key(|(k, _)| *k);
    // 若已有未达上限的推荐目标，则过滤掉已满上限的兜底项。
    if scored.iter().any(|((tier, _, _), _)| *tier < 6) {
        scored.retain(|((tier, _, _), _)| *tier < 6);
    }
    scored.into_iter().take(3).map(|(_, t)| t).collect()
}

fn populate_conversion_details(
    piece: &Piece,
    hint: &mut ConversionHint,
    ctx: &ConversionContext,
    raw: &Stats,
    cd_cap: Option<f64>,
) {
    let targets = recommend_conversion_targets(piece, hint, ctx, raw, cd_cap);
    let enhances = piece.sub_enhances.get(hint.sub).copied().flatten();
    let old_gs = piece
        .subs
        .get(hint.sub)
        .map_or(0., |stat| substat_score(stat.key(), stat.amount));
    let new_gs = targets.first().map_or(old_gs, |t| {
        let mid = (f64::from(t.range.0) + f64::from(t.range.1)) / 2.;
        substat_score(t.key, mid)
    });
    let score_delta = new_gs - old_gs;
    let loss_amount = (-score_delta).max(0.);
    let loss = if loss_amount <= 0.5 {
        ConversionLoss::None
    } else if loss_amount <= 3.0 {
        ConversionLoss::Low
    } else if loss_amount <= 6.0 {
        ConversionLoss::Medium
    } else {
        ConversionLoss::High
    };
    hint.targets = targets;
    hint.enhances = enhances;
    hint.score_delta = score_delta;
    hint.loss = loss;
}

fn conversion_value_cap(stat: &GearStat) -> f64 {
    match stat.key() {
        // 效果命中 / 效果抗性 / 攻击% / 生命% / 防御%
        6..=10 => 15.,
        // 暴击率
        4 => 11.,
        // 暴击伤害
        5 => 13.,
        // 速度
        3 => 8.,
        // 固定攻击 / 固定生命 / 固定防御（对应 1 次强化常规上限）
        0 => 100.,
        1 => 450.,
        2 => 75.,
        _ => 0.,
    }
}

/// 副属性仅在强化次数 <= 1，或数值不超过转换阈值时适合提示转换；
/// 两者均超出时转换会大幅亏损属性且消耗变换石，不予推荐。
fn is_convertible_substat(piece: &Piece, sub_idx: usize) -> bool {
    const EPS: f64 = 1e-4;
    let Some(stat) = piece.subs.get(sub_idx) else {
        return false;
    };
    if piece
        .sub_enhances
        .get(sub_idx)
        .copied()
        .flatten()
        .is_some_and(|enhances| enhances <= 1)
    {
        return true;
    }
    stat.amount <= conversion_value_cap(stat) + EPS
}

fn gem_capacity(attr: usize, hero_base: &Stats) -> f64 {
    match attr {
        0 => (hero_base[0] * 0.09).max(46.),
        1 => (hero_base[1] * 0.09).max(240.),
        2 => (hero_base[2] * 0.09).max(34.),
        3 => 5.,
        4 => 6.,
        5 => 8.,
        6 | 7 => 9.,
        _ => 0.,
    }
}

fn stat_raw_loss(stat: &GearStat, hero_base: &Stats) -> f64 {
    if stat.percent && stat.index < 3 {
        hero_base[stat.index] * stat.amount / 100.
    } else {
        stat.amount
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Build {
    pub accessories: Accessories,
    pub imprint: Option<Imprint>,
    pub stats: Stats,
    pub overflow: Overflow,
    pub score: f64,
    pub score_detail: score::ScoreDetail,
    pub sets: Vec<String>,
    pub pieces: Vec<Piece>,
    pub approximate: bool,
}

pub fn effective_hp(stats: Stats) -> f64 {
    (stats[1] * (1. + stats[2] / 300.)).round()
}

impl Build {
    pub fn combination(&self) -> &'static str {
        let mut state = Partial::default();
        for piece in &self.pieces {
            state.add_set(piece.set, true);
        }
        SET_PATTERNS[state.tier()]
    }

    pub fn borrowed(&self, hero: &Hero, record: Option<&Worn>) -> usize {
        self.pieces
            .iter()
            .filter(|piece| !piece.owner.is_empty() && !owned_by(piece, hero, record))
            .count()
    }

    /// 同目标值时优先减少无效副属性和面板溢出，按装备分单位比较。
    pub(super) fn wasted_points(&self, useful: &[bool; 9], pieces: [&Piece; 6]) -> f64 {
        let unused = pieces
            .iter()
            .flat_map(|p| &p.subs)
            .filter(|stat| !useful[stat.index])
            .map(|stat| substat_score(stat.key(), stat.amount))
            .sum::<f64>();
        unused
            + [4, 5]
                .into_iter()
                .filter(|&i| useful[i])
                .map(|i| substat_score(i, self.overflow.amount(i)))
                .sum::<f64>()
    }

    pub fn mean_score(&self) -> f64 {
        self.pieces.iter().map(Piece::equipment_score).sum::<u32>() as f64 / 6.
    }

    /// 计算一套 6 件方案的属性转换提示：
    /// 1. 先检查纯净条件：任一件有 >=2 条无效副属性、右侧主属性无效、已激活套装提供无效属性、
    ///    唯一无效副属性不在已转换位上、无可用有效目标词条、或该无效副属性强化次数 > 1 且数值
    ///    超过转换阈值（命中/抗性/攻%/防%/生% 15%、暴击 11%、暴伤 13%、速度 8）时，整套返回
    ///    全 `None`（其余 5 件也不考虑转换）。
    /// 2. 接着处理属性溢出（特别是暴击率/暴伤/用户上限），优先在不掉出下限且不牺牲高强化
    ///    副属性的前提下贪心消除或压低溢出。
    /// 3. 最后修复属性达标缺口（特别是暴击率及用户下限，含深渊优芬妮 2000 防）：
    ///    先看现有净化位能否直接转入缺口属性，仍有缺口时再从空闲件的固定/非核心低强化副属性挑选。
    pub fn conversion_hints(&self, ctx: &ConversionContext) -> [Option<ConversionHint>; 6] {
        const EPS: f64 = 1e-4;
        let mut hints: [Option<ConversionHint>; 6] = std::array::from_fn(|_| None);
        if self.pieces.len() != 6 {
            return hints;
        }
        let mut set_counts = [0u8; SETS.len()];
        let mut seen = [false; 6];
        for piece in &self.pieces {
            if piece.slot >= 6 || seen[piece.slot] {
                return hints;
            }
            seen[piece.slot] = true;
            set_counts[piece.set] += 1;
        }
        if (0..SETS.len()).any(|set| {
            set_counts[set] >= SETS[set].2
                && Goal::set_attribute(set).is_some_and(|attr| !ctx.useful[attr])
        }) {
            return hints;
        }
        // 第一步：净化无效副属性（任一件不适配时整套不考虑转换）。
        for piece in &self.pieces {
            if piece.slot >= 3 && !ctx.useful[piece.main.index] {
                return std::array::from_fn(|_| None);
            }
            let mut invalid = piece
                .subs
                .iter()
                .enumerate()
                .filter(|(_, stat)| !ctx.useful[stat.index]);
            let Some((sub_idx, _)) = invalid.next() else {
                continue;
            };
            if sub_idx >= 4 || invalid.next().is_some() {
                return std::array::from_fn(|_| None);
            }
            let bit = 1u8 << sub_idx;
            if piece.mods != 0 && piece.mods != bit {
                return std::array::from_fn(|_| None);
            }
            if !is_convertible_substat(piece, sub_idx) {
                return std::array::from_fn(|_| None);
            }
            if !has_valid_replacement(piece, sub_idx, &ctx.useful) {
                return std::array::from_fn(|_| None);
            }
            hints[piece.slot] = Some(ConversionHint {
                sub: sub_idx,
                kind: ConversionKind::Purify,
                suggest: None,
                delta: 0.,
                remaining: 0.,
                targets: Vec::new(),
                enhances: None,
                score_delta: 0.,
                loss: ConversionLoss::None,
            });
        }

        let raw: Stats = std::array::from_fn(|i| self.stats[i] + self.overflow.amount(i));
        let cr_target = if ctx.useful[4] && ctx.cr_cap > 0. && ctx.needs_crit {
            ctx.cr_cap.max(ctx.minimum[4])
        } else {
            ctx.minimum[4]
        };
        let cd_cap = ctx.crit_damage_cap(self.stats[3]);
        let floor_for = |attr: usize| -> f64 {
            let mut floor = ctx.minimum[attr];
            if attr == 4 && cr_target > floor {
                floor = cr_target;
            } else if let Some((idx, target)) = ctx.stat_threshold
                && attr == idx
                && ctx.useful[idx]
                && floor < target
            {
                floor = target;
            }
            floor
        };
        let has_non_overflow_target = |piece: &Piece, sub_idx: usize, ban_attr: usize| -> bool {
            (0..ATTRS.len()).any(|key| {
                let attr = key_to_attr(key);
                if attr == ban_attr || !ctx.useful[attr] || !can_convert_to_key(piece, sub_idx, key)
                {
                    return false;
                }
                // 目标属性本身已达/超过上限时不再推荐转入。
                if attr == 4 && ctx.cr_cap > 0. && raw[4] >= ctx.cr_cap - EPS {
                    return false;
                }
                if attr == 5 && cd_cap.is_some_and(|cap| raw[5] >= cap - EPS) {
                    return false;
                }
                if ctx.maximum[attr].is_some_and(|max| raw[attr] >= max - EPS) {
                    return false;
                }
                true
            })
        };

        // 第二步：防溢出（优先暴击率、其次暴伤，再处理用户显式上限）。
        let mut overflow_targets: [(usize, f64, bool); 8] = [(0, f64::INFINITY, false); 8];
        for attr in 0..8 {
            let mut ceiling = ctx.maximum[attr].unwrap_or(f64::INFINITY);
            let mut allow_undershoot = ctx.maximum[attr].is_some() && !matches!(attr, 4 | 5);
            if attr == 4 && ctx.useful[4] && ctx.cr_cap > 0. && ctx.cr_cap < ceiling {
                ceiling = ctx.cr_cap;
                allow_undershoot = false;
            } else if attr == 5
                && let Some(cap) = cd_cap
                && cap < ceiling
            {
                ceiling = cap;
                allow_undershoot = false;
            }
            overflow_targets[attr] = (attr, ceiling, allow_undershoot);
        }
        // 暴击率优先，暴伤其次，其余按属性顺序。
        let mut assigned_gap = [0f64; 9];
        let order = [4, 5, 3, 0, 1, 2, 6, 7];
        for attr in order {
            let (_, ceiling, allow_undershoot) = overflow_targets[attr];
            if !ceiling.is_finite() || raw[attr] <= ceiling + EPS {
                continue;
            }
            let excess = raw[attr] - ceiling;
            let floor = floor_for(attr);
            let mut remaining = excess;
            let mut picked = Vec::new();
            let mut candidates: Vec<(usize, usize, f64)> = self
                .pieces
                .iter()
                .filter(|piece| hints[piece.slot].is_none())
                .flat_map(|piece| {
                    piece
                        .subs
                        .iter()
                        .enumerate()
                        .filter(|(sub_idx, stat)| {
                            *sub_idx < 4
                                && stat.index == attr
                                && (piece.mods == 0 || piece.mods == (1u8 << sub_idx))
                                && is_convertible_substat(piece, *sub_idx)
                                && has_non_overflow_target(piece, *sub_idx, attr)
                        })
                        .map(|(sub_idx, stat)| {
                            (piece.slot, sub_idx, stat_raw_loss(stat, &ctx.hero_base))
                        })
                })
                .collect();
            candidates.sort_by(|a, b| b.2.total_cmp(&a.2));
            let mut used = [false; 6];
            for (slot, sub_idx, loss) in candidates {
                if used[slot] || remaining <= EPS {
                    continue;
                }
                let after = ceiling + remaining - loss;
                if loss <= remaining + EPS && (allow_undershoot || after >= floor - EPS) {
                    used[slot] = true;
                    remaining = (remaining - loss).max(0.);
                    picked.push((slot, sub_idx, loss));
                }
            }
            // 用户显式硬上限（非双暴）若无法无损压线，则允许选最小超额项压至上限以内。
            if picked.is_empty() && allow_undershoot {
                let mut undershoot: Vec<(usize, usize, f64)> = self
                    .pieces
                    .iter()
                    .filter(|piece| hints[piece.slot].is_none())
                    .flat_map(|piece| {
                        piece
                            .subs
                            .iter()
                            .enumerate()
                            .filter(|(sub_idx, stat)| {
                                *sub_idx < 4
                                    && stat.index == attr
                                    && (piece.mods == 0 || piece.mods == (1u8 << sub_idx))
                                    && is_convertible_substat(piece, *sub_idx)
                                    && has_non_overflow_target(piece, *sub_idx, attr)
                            })
                            .map(|(sub_idx, stat)| {
                                (piece.slot, sub_idx, stat_raw_loss(stat, &ctx.hero_base))
                            })
                    })
                    .collect();
                undershoot.sort_by(|a, b| a.2.total_cmp(&b.2));
                if let Some((slot, sub_idx, loss)) = undershoot
                    .into_iter()
                    .find(|(_, _, loss)| ceiling + excess - loss >= floor - EPS)
                {
                    remaining = 0.;
                    picked.push((slot, sub_idx, loss));
                }
            }
            for (slot, sub_idx, loss) in picked {
                assigned_gap[attr] += loss;
                hints[slot] = Some(ConversionHint {
                    sub: sub_idx,
                    kind: ConversionKind::Overflow { attr },
                    suggest: None,
                    delta: excess,
                    remaining,
                    targets: Vec::new(),
                    enhances: None,
                    score_delta: 0.,
                    loss: ConversionLoss::None,
                });
            }
        }

        // 第三步：修复属性达标缺口（暴击率优先，再处理其他下限与深渊优芬妮 2000 防）。
        let repair_order = [4, 3, 2, 1, 0, 5, 6, 7];
        for attr in repair_order {
            let target = floor_for(attr);
            if target <= 0. || !ctx.useful[attr] || raw[attr] >= target - EPS {
                continue;
            }
            if attr == 4 && ctx.cr_cap <= 0. {
                continue;
            }
            let cap_per_piece = gem_capacity(attr, &ctx.hero_base);
            if cap_per_piece <= 0. {
                continue;
            }
            let missing = target - raw[attr];
            // 优先借用已标记「净化」的槽位直接转入该缺口属性。
            let mut covered = 0.;
            let mut purify_matches = Vec::new();
            for piece in &self.pieces {
                if let Some(hint) = &hints[piece.slot]
                    && hint.kind == ConversionKind::Purify
                    && hint.suggest.is_none()
                    && can_replace_sub_with_attr(piece, hint.sub, attr)
                {
                    purify_matches.push(piece.slot);
                }
            }
            let mut plan_purify = Vec::new();
            for slot in purify_matches {
                if covered >= missing - EPS {
                    break;
                }
                plan_purify.push(slot);
                covered += cap_per_piece;
            }
            let mut need_more = (missing - covered).max(0.);
            let mut plan_clean = Vec::new();
            if need_more > EPS {
                let mut spare: Vec<(u8, f64, usize, usize)> = Vec::new();
                for piece in &self.pieces {
                    if hints[piece.slot].is_some() {
                        continue;
                    }
                    for (sub_idx, stat) in piece.subs.iter().enumerate() {
                        if sub_idx >= 4
                            || stat.index == attr
                            || (piece.mods != 0 && piece.mods != (1u8 << sub_idx))
                            || !is_convertible_substat(piece, sub_idx)
                            || !can_replace_sub_with_attr(piece, sub_idx, attr)
                        {
                            continue;
                        }
                        let is_flat = !stat.percent && stat.index < 3;
                        let is_core = ctx.core[stat.index];
                        // 固定属性可作为最优先替换位；非固定属性不牺牲核心属性或速度。
                        if !is_flat && (is_core || stat.index == 3) {
                            continue;
                        }
                        let loss = stat_raw_loss(stat, &ctx.hero_base);
                        let other_floor = floor_for(stat.index);
                        if other_floor > 0.
                            && raw[stat.index] - assigned_gap[stat.index] - loss < other_floor - EPS
                        {
                            continue;
                        }
                        let tier = if is_flat { 0 } else { 1 };
                        let value_weight = if stat.percent {
                            stat.amount
                        } else if stat.index == 1 {
                            stat.amount / 50.
                        } else {
                            stat.amount / 10.
                        };
                        spare.push((tier, value_weight, piece.slot, sub_idx));
                    }
                }
                spare.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
                let mut used = [false; 6];
                let mut tentative_gap = assigned_gap;
                for (_, _, slot, sub_idx) in spare {
                    if used[slot] || need_more <= EPS {
                        continue;
                    }
                    let piece = self.pieces.iter().find(|p| p.slot == slot).unwrap();
                    let stat = &piece.subs[sub_idx];
                    let loss = stat_raw_loss(stat, &ctx.hero_base);
                    let other_floor = floor_for(stat.index);
                    if other_floor > 0.
                        && raw[stat.index] - tentative_gap[stat.index] - loss < other_floor - EPS
                    {
                        continue;
                    }
                    tentative_gap[stat.index] += loss;
                    used[slot] = true;
                    plan_clean.push((slot, sub_idx));
                    need_more = (need_more - cap_per_piece).max(0.);
                }
            }
            // 仅当最多补 2 件额外空闲部位内能切实达标（或净化位即可完全覆盖）时才提示，避免误导。
            if need_more <= EPS && plan_clean.len() <= 2 {
                for slot in plan_purify {
                    if let Some(hint) = &mut hints[slot] {
                        hint.suggest = Some((attr, missing));
                    }
                }
                for (slot, sub_idx) in plan_clean {
                    let piece = self.pieces.iter().find(|p| p.slot == slot).unwrap();
                    let loss = stat_raw_loss(&piece.subs[sub_idx], &ctx.hero_base);
                    assigned_gap[piece.subs[sub_idx].index] += loss;
                    hints[slot] = Some(ConversionHint {
                        sub: sub_idx,
                        kind: ConversionKind::Repair { attr },
                        suggest: Some((attr, missing)),
                        delta: missing,
                        remaining: 0.,
                        targets: Vec::new(),
                        enhances: None,
                        score_delta: 0.,
                        loss: ConversionLoss::None,
                    });
                }
            }
        }

        for piece in &self.pieces {
            if let Some(hint) = &mut hints[piece.slot] {
                populate_conversion_details(piece, hint, ctx, &raw, cd_cap);
            }
        }

        hints
    }

    /// 计算一套 6 件方案能否通过「单件最多转换 1 条副属性」达到最终面板纯净。
    /// 返回各槽位可转换的副属性下标（0..4）；若存在任一不适配条件（非 6 件、
    /// 激活套装提供无效属性、右侧主属性无效、单件存在超过 1 条无效副属性、
    /// 唯一无效副属性不是已转换槽位、超出强化次数与数值转换阈值、或无可用有效目标词条），
    /// 返回全 `[None; 6]`。6 件本身已纯净时同样返回全 `[None; 6]`。
    #[cfg(test)]
    pub fn purification_hints(&self, useful: &[bool; 9]) -> [Option<usize>; 6] {
        let ctx = ConversionContext {
            useful: *useful,
            core: [false; 9],
            style: Style::Damage,
            scaling: 0,
            slow: false,
            hero_base: [1000., 5000., 600., 100., 15., 150., 0., 0., 3.],
            cr_cap: 0.,
            cd_limit: None,
            cd_base: 350.,
            twins: false,
            needs_crit: false,
            minimum: [0.; 9],
            maximum: [None; 9],
            stat_threshold: None,
        };
        self.conversion_hints(&ctx).map(|hint| {
            hint.filter(|entry| entry.kind == ConversionKind::Purify)
                .map(|entry| entry.sub)
        })
    }
}

/// 批量配装沿用单人求解的未取整属性分、有效成套档位和套装偏好。
#[derive(Clone, Copy, Default)]
pub(super) struct PlanRank {
    pub(super) target: f64,
    pub(super) weighted: f64,
    pub(super) score: f64,
    pub(super) tier: usize,
    pub(super) preference: i16,
}

impl PlanRank {
    pub(super) fn compare(self, other: Self) -> std::cmp::Ordering {
        other
            .target
            .total_cmp(&self.target)
            .then_with(|| other.weighted.total_cmp(&self.weighted))
            .then_with(|| self.tier.cmp(&other.tier))
            .then_with(|| other.preference.cmp(&self.preference))
            .then_with(|| other.score.total_cmp(&self.score))
    }

    pub(super) fn combined(self, other: Self) -> Self {
        Self {
            target: self.target + other.target,
            weighted: self.weighted + other.weighted,
            score: self.score + other.score,
            tier: self.tier + other.tier,
            preference: self.preference + other.preference,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Partial {
    indices: [usize; 6],
    counts: [u8; 24],
    values: [f64; 12],
    guardian_bonus: bool,
    speed_priority: f64,
    target: f64,
    weighted: f64,
    score: f64,
    pairs: u8,
    four_piece: bool,
    preference: i16,
    unmatched_pairs: Option<u8>,
}

// 六件相同的两件套计三组，六件相同的四件套只生效四件。
const SET_PATTERNS: [&str; 5] = ["4+2", "2+2+2", "成套 4 件", "成套 2 件", "散件"];

// 导出 AEI 已合并神器、专属和刻印；仅供面板审计，不能再套用当前附件。
pub(super) fn export_panel(hero: &Hero, pieces: &[Piece], values: [f64; 12]) -> (Stats, Overflow) {
    let mut state = Partial {
        values,
        ..Default::default()
    };
    for piece in pieces {
        state.equip(piece);
    }
    split_stats(state.uncapped(hero))
}

impl Partial {
    fn initial(
        hero: &Hero,
        inventory: Option<&Inventory>,
        imprint: Option<Imprint>,
        accessories: &Accessories,
    ) -> Self {
        // 火花守护者的提升作用于被动百分比，不是附加基础攻击的 5%。
        let mut state = Self {
            guardian_bonus: hero.id == "c1141"
                && skills::exclusive(hero, inventory).is_some_and(|(_, index, _)| index == 1),
            ..Self::default()
        };
        if state.guardian_bonus {
            state.values[6] += 5.;
        }
        accessories.apply(hero, inventory, &mut state.values);
        if let Some(bonus) = imprint {
            bonus.apply(&mut state.values);
        }
        state
    }

    fn add_set(&mut self, set: usize, active: bool) {
        self.counts[set] += 1;
        if !active || (single_effect_set(set) && self.counts[set] > SETS[set].2) {
            self.unmatched_pairs = None;
            return;
        }
        let size = SETS[set].2;
        let complete = self.counts[set].is_multiple_of(size);
        if complete {
            if size == 4 {
                self.four_piece = true;
            } else {
                self.pairs += 1;
            }
        }
        self.unmatched_pairs = if size == 2 {
            self.unmatched_pairs
                .map(|count| if complete { count - 1 } else { count + 1 })
        } else {
            None
        };
    }

    fn equip(&mut self, piece: &Piece) {
        self.equip_for_score(piece, true);
    }

    fn equip_for_score(&mut self, piece: &Piece, active: bool) {
        self.add_set(piece.set, active);
        for (sum, value) in self.values.iter_mut().zip(piece.values) {
            *sum += value;
        }
    }

    fn plan_rank(&self) -> PlanRank {
        PlanRank {
            target: self.target,
            weighted: self.weighted,
            score: self.score,
            tier: self.tier(),
            preference: self.preference,
        }
    }

    fn tier(&self) -> usize {
        match (self.four_piece, self.pairs) {
            (true, 1) => 0,
            (false, 3) => 1,
            (true, _) | (_, 2) => 2,
            (_, 1) => 3,
            _ => 4,
        }
    }

    // 中间剪枝只算受约束的属性，最后的面板和预览也走相同的套装与取整公式。
    #[inline]
    fn set_gain(attr: usize, pieces: impl Fn(usize) -> u8) -> f64 {
        let bonus = |set: usize| f64::from(pieces(set) / SETS[set].2);
        match attr {
            0 => bonus(2) * 45.,
            1 => bonus(0) * 20. + bonus(20) * 20. - bonus(17) * 10.,
            2 => bonus(1) * 20.,
            3 => bonus(3) * 25. + bonus(14) * 12. + (bonus(18) + bonus(22)) * 15.,
            4 => bonus(4) * 12.,
            5 => bonus(6) * 60.,
            6 => bonus(5) * 20.,
            7 => bonus(9) * 20.,
            8 => bonus(UNITY_SET) * UNITY_BONUS,
            _ => unreachable!(),
        }
    }

    fn attribute(
        &self,
        hero: &Hero,
        attr: usize,
        extra: &[f64; 11],
        pieces: impl Fn(usize) -> u8,
    ) -> f64 {
        let set_gain = Self::set_gain(attr, pieces);
        let flat = if attr == 8 {
            self.values[11]
        } else {
            self.values[attr] + extra[attr]
        };
        if attr >= 4 {
            return hero.base[attr] + (hero.passive[attr] + flat + set_gain);
        }
        let percent = if attr < 3 {
            set_gain + (self.values[attr + 8] + extra[attr + 8])
        } else {
            set_gain
        };
        let passive = 100.
            + hero.passive[attr]
            + if attr == 0 && self.guardian_bonus {
                5.
            } else {
                0.
            };
        ((hero.base[attr] * (100. + percent) / 100. + flat) * passive / 100. + 1e-7).floor()
    }

    fn uncapped(&self, hero: &Hero) -> Stats {
        let stat = |attr| self.attribute(hero, attr, &[0.; 11], |set| self.counts[set]);
        [
            stat(0),
            stat(1),
            stat(2),
            stat(3),
            stat(4),
            stat(5),
            stat(6),
            stat(7),
            stat(8),
        ]
    }

    fn stats(&self, hero: &Hero) -> Stats {
        effective(self.uncapped(hero))
    }
}

impl Goal {
    pub fn preview_stats(
        &self,
        hero: &Hero,
        inventory: Option<&Inventory>,
        current: Option<&Build>,
    ) -> Result<Stats, String> {
        self.preview_panel(
            hero,
            inventory,
            current.into_iter().flat_map(|build| &build.pieces),
        )
        .map(|(stats, _)| stats)
    }

    pub fn preview_panel<'a>(
        &self,
        hero: &Hero,
        inventory: Option<&Inventory>,
        pieces: impl IntoIterator<Item = &'a Piece>,
    ) -> Result<(Stats, Overflow), String> {
        let accessories = self.accessories.resolve(hero, inventory)?;
        let mut state = Partial::initial(
            hero,
            inventory,
            self.selected_imprint(hero, inventory),
            &accessories,
        );
        for piece in pieces {
            state.equip(piece);
        }
        Ok(split_stats(state.uncapped(hero)))
    }
}

mod affinity;
pub(crate) use affinity::Affinity;
mod equipment_index;
pub(crate) use equipment_index::EquipmentIndex;

impl Inventory {
    /// 每槽位当前穿戴的单件装备（不要求六件齐全）：供现况预览逐槽显示，
    /// 已配的槽位显示该件专属图标，未配的槽位才用扁平占位。
    pub(crate) fn current_equipment(
        &self,
        hero: &Hero,
        goal: &Goal,
    ) -> (Option<Build>, [Option<&Piece>; 6]) {
        self.equipment_from(hero, goal, 0..self.items.len())
    }

    fn equipment_from(
        &self,
        hero: &Hero,
        goal: &Goal,
        candidates: impl IntoIterator<Item = usize>,
    ) -> (Option<Build>, [Option<&Piece>; 6]) {
        let mut records = self.worn.iter().filter(|record| record.matches(hero));
        let record = records.next();
        let mut conflict = records.next().is_some();
        let mut slots = [None; 6];
        let mut indices = [0; 6];
        if !conflict {
            for index in candidates {
                let piece = &self.items[index];
                if !owned_by(piece, hero, record) {
                    continue;
                }
                if slots[piece.slot].is_some() {
                    conflict = true;
                } else {
                    slots[piece.slot] = Some(piece);
                    indices[piece.slot] = index;
                }
            }
        }
        let build = if !conflict && slots.iter().all(Option::is_some) {
            self.build_from_slots(hero, goal, indices)
        } else {
            None
        };
        (build, slots)
    }

    // 还原已保存的六件，而不是用保存的条件重新搜索另一套装备。
    pub(crate) fn restore_build(
        &self,
        hero: &Hero,
        goal: &Goal,
        ids: &[String; 6],
        indices: &std::collections::HashMap<String, usize>,
    ) -> Option<Build> {
        let mut selected = [0; 6];
        for (slot, id) in ids.iter().enumerate() {
            let index = *indices.get(id)?;
            self.items
                .get(index)
                .filter(|piece| piece.slot == slot && piece.id == *id)?;
            selected[slot] = index;
        }
        self.build_from_slots(hero, goal, selected)
    }

    fn build_from_slots(&self, hero: &Hero, goal: &Goal, indices: [usize; 6]) -> Option<Build> {
        let imprint = goal.selected_imprint(hero, Some(self));
        let accessories = goal.accessories.resolve(hero, Some(self)).ok()?;
        let mut state = Partial::initial(hero, Some(self), imprint, &accessories);
        let base = state.stats(hero);
        state.indices = indices;
        let useful = goal.effective_attributes(hero);
        for index in indices {
            let piece = &self.items[index];
            state.equip_for_score(piece, !goal.inactive_set(hero, piece.set, &useful));
        }
        let score = score_parts(goal, hero, base, Some(self));
        Some(state.build(self, hero, imprint, &accessories, false, &score))
    }

    pub fn current_build(&self, hero: &Hero) -> Option<Build> {
        self.current_equipment(hero, &Goal::default()).0
    }
}

mod score;
mod search;
#[cfg(test)]
mod tests;

use score::score_parts;
#[cfg(test)]
use score::{CRIT_DEVIATION_RATIO, crit_deviation_burden, crit_deviation_factor, effective_scorer};
#[cfg(test)]
pub use search::analyze;
pub(crate) use search::set_shortage;
pub use search::{Analysis, Objective, solve};
#[cfg(test)]
use search::{Finalists, Frontier, full_search};
pub(super) use search::{ReforgePreview, solve_with_items};
pub(crate) use search::{analyze_available, solve_available};
