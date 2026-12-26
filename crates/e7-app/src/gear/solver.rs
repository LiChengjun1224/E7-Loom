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

fn read_useful<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<[bool; 9]>, D::Error> {
    Option::<Vec<bool>>::deserialize(input)?
        .map(|mask| stat_array(mask, true))
        .transpose()
        .map_err(serde::de::Error::custom)
}

impl Goal {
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
        let base = if hero.id == "c2181" {
            175.
        } else if self.battle.has(6) && hero.id != "c2128" {
            280.
        } else {
            350.
        };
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
        ConversionContext {
            useful,
            core,
            hero_base: hero.base,
            // 预转换推荐面向常驻装备面板，不受临时战斗开关「属性克制（+15% 暴击）」影响。
            cr_cap: hero.crit_rate_score_cap(),
            cd_limit: self.crit_damage_limit(hero, &useful, twins, hero.base[3]),
            twins,
            cd_base: if hero.id == "c2181" {
                175.
            } else if self.battle.has(6) && hero.id != "c2128" {
                280.
            } else {
                350.
            },
            needs_crit,
            minimum: self.minimum,
            maximum: self.maximum,
            abyssal_yufine: hero.id == "c2016",
        }
    }

    pub fn effective_attributes(&self, hero: &Hero) -> [bool; 9] {
        let style = self.style.unwrap_or_else(|| hero.recommended());
        let mut useful = self.useful.unwrap_or_else(|| {
            let mut mask = match style {
                Style::Tank | Style::Support | Style::Resist => {
                    [false, true, true, true, false, false, false, true, true]
                }
                Style::Control | Style::Disruptor | Style::Opener => {
                    [false, true, true, true, false, false, true, false, true]
                }
                Style::Attack | Style::BulkyAttack => {
                    [true, true, true, true, false, false, true, false, true]
                }
                Style::Drain => [true, true, true, true, true, true, false, true, true],
                Style::Damage | Style::Fast | Style::Bruiser | Style::Defense | Style::Counter => {
                    [true, true, true, true, true, true, false, false, true]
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
                if hero.growth[6] > 0. {
                    mask[6] = true;
                }
            }
            if hero.id == "c2128" {
                mask[7] = false;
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
        useful
    }

    pub fn core_attributes(&self, hero: &Hero) -> [bool; 9] {
        let mut core = [false; 9];
        let power = match hero.scaling.as_str() {
            "生命" => 1,
            "防御" => 2,
            _ => 0,
        };
        let indexes: &[usize] = match self.style.unwrap_or_else(|| hero.recommended()) {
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
}

#[derive(Clone, Debug)]
pub struct ConversionContext {
    pub useful: [bool; 9],
    pub core: [bool; 9],
    pub hero_base: Stats,
    pub cr_cap: f64,
    pub cd_limit: Option<f64>,
    pub cd_base: f64,
    pub twins: bool,
    pub needs_crit: bool,
    pub minimum: Stats,
    pub maximum: [Option<f64>; 9],
    pub abyssal_yufine: bool,
}

impl ConversionContext {
    fn crit_damage_cap(&self, speed: f64) -> Option<f64> {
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

fn can_replace_sub_with_attr(piece: &Piece, sub_idx: usize, attr: usize) -> bool {
    let keys: &[usize] = match attr {
        0 => &[0, 8],
        1 => &[1, 9],
        2 => &[2, 10],
        3..=7 => &[attr],
        _ => return false,
    };
    keys.iter().any(|&key| {
        key != piece.main.key()
            && piece
                .subs
                .iter()
                .enumerate()
                .all(|(j, stat)| j == sub_idx || stat.key() != key)
    })
}

fn has_valid_replacement(piece: &Piece, sub_idx: usize, useful: &[bool; 9]) -> bool {
    (0..ATTRS.len()).any(|key| {
        let attr = key_to_attr(key);
        useful[attr]
            && key != piece.main.key()
            && piece
                .subs
                .iter()
                .enumerate()
                .all(|(j, stat)| j == sub_idx || stat.key() != key)
    })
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
    pub score_detail: String,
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

    pub fn mean_score(&self) -> f64 {
        self.pieces.iter().map(Piece::equipment_score).sum::<u32>() as f64 / 6.
    }

    /// 计算一套 6 件方案的属性转换提示：
    /// 1. 先检查纯净条件：任一件有 >=2 条无效副属性、右侧主属性无效、已激活套装提供无效属性、
    ///    或唯一无效副属性不在已转换位上时，整套返回全 `None`（其余 5 件也不考虑转换）。
    /// 2. 接着处理属性溢出（特别是暴击率/暴伤/用户上限），优先在不掉出下限的前提下
    ///    贪心消除或压低溢出。
    /// 3. 最后修复属性达标缺口（特别是暴击率及用户下限，含深渊优芬妮 2000 防）：
    ///    先看现有净化位能否直接转入缺口属性，仍有缺口时再从空闲件的固定/非核心副属性挑选。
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
            if !has_valid_replacement(piece, sub_idx, &ctx.useful) {
                return std::array::from_fn(|_| None);
            }
            hints[piece.slot] = Some(ConversionHint {
                sub: sub_idx,
                kind: ConversionKind::Purify,
                suggest: None,
                delta: 0.,
                remaining: 0.,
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
            } else if attr == 2 && ctx.abyssal_yufine && ctx.useful[2] && floor < 2000. {
                floor = 2000.;
            }
            floor
        };
        let has_non_overflow_target = |piece: &Piece, sub_idx: usize, ban_attr: usize| -> bool {
            (0..ATTRS.len()).any(|key| {
                let attr = key_to_attr(key);
                if attr == ban_attr || !ctx.useful[attr] {
                    return false;
                }
                if key == piece.main.key()
                    || piece
                        .subs
                        .iter()
                        .enumerate()
                        .any(|(j, s)| j != sub_idx && s.key() == key)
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
                    });
                }
            }
        }

        hints
    }

    /// 计算一套 6 件方案能否通过「单件最多转换 1 条副属性」达到最终面板纯净。
    /// 返回各槽位可转换的副属性下标（0..4）；若存在任一不适配条件（非 6 件、
    /// 激活套装提供无效属性、右侧主属性无效、单件存在超过 1 条无效副属性、
    /// 唯一无效副属性不是已转换槽位、或无可用有效目标词条），返回全 `[None; 6]`。
    /// 6 件本身已纯净时同样返回全 `[None; 6]`。
    #[cfg(test)]
    pub fn purification_hints(&self, useful: &[bool; 9]) -> [Option<usize>; 6] {
        let ctx = ConversionContext {
            useful: *useful,
            core: [false; 9],
            hero_base: [1000., 5000., 600., 100., 15., 150., 0., 0., 3.],
            cr_cap: 0.,
            cd_limit: None,
            cd_base: 350.,
            twins: false,
            needs_crit: false,
            minimum: [0.; 9],
            maximum: [None; 9],
            abyssal_yufine: false,
        };
        self.conversion_hints(&ctx).map(|hint| {
            hint.filter(|entry| entry.kind == ConversionKind::Purify)
                .map(|entry| entry.sub)
        })
    }
}

#[derive(Clone, Copy, Default)]
struct Partial {
    indices: [usize; 6],
    counts: [u8; 24],
    values: [f64; 12],
    guardian_bonus: bool,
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
        if !active {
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
    fn attribute(
        &self,
        hero: &Hero,
        attr: usize,
        extra: &[f64; 11],
        pieces: impl Fn(usize) -> u8,
    ) -> f64 {
        let bonus = |set: usize| f64::from(pieces(set) / SETS[set].2);
        let set_gain = match attr {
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
        };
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

impl Inventory {
    /// 每槽位当前穿戴的单件装备（不要求六件齐全）：供现况预览逐槽显示，
    /// 已配的槽位显示该件专属图标，未配的槽位才用扁平占位。
    pub(crate) fn current_equipment(
        &self,
        hero: &Hero,
        goal: &Goal,
    ) -> (Option<Build>, [Option<&Piece>; 6]) {
        let mut records = self.worn.iter().filter(|record| record.matches(hero));
        let record = records.next();
        let mut conflict = records.next().is_some();
        let mut slots = [None; 6];
        let mut indices = [0; 6];
        if !conflict {
            for (index, piece) in self.items.iter().enumerate() {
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

struct Score {
    total: f64,
    growth: f64,
    growth_mask: [bool; 9],
    conversion: Option<(usize, usize, f64, f64)>,
    sets: f64,
    threshold: f64,
    turn: f64,
    crit_shortfall: f64,
    excess_crit: [f64; 2],
    dual_overflow: f64,
    cap: f64,
}

impl Score {
    fn detail(&self, hero: &Hero) -> String {
        let mut lines = vec![format!(
            "总计 {:.1} 分（按装备带来的属性提升评分）",
            self.total
        )];
        if self.growth > 0. {
            let attrs = (0..9)
                .filter(|&i| self.growth_mask[i])
                .map(|i| LABELS[i])
                .collect::<Vec<_>>()
                .join("、");
            lines.push(format!("核心属性加分 +{:.1}（{attrs}）", self.growth));
        }
        if let Some((source, dest, delta, points)) = self.conversion {
            let recipient = if source == dest { "后排队友" } else { "" };
            let unit = if dest >= 4 { "%" } else { "" };
            lines.push(format!(
                "被动转化：装备{}转为{recipient}{}{delta:+.1}{unit}，加分 {points:+.1}",
                LABELS[source], LABELS[dest]
            ));
        }
        if self.sets != 0. {
            lines.push(format!("套装加分 {:+.1}", self.sets));
        }
        if self.turn > 0. {
            lines.push("暴击率达标（触发额外回合）+3".into());
        }
        if self.threshold != 0. {
            lines.push(format!("防御达到 2000，加分 +{:.1}", self.threshold));
        } else if hero.id == "c2016" {
            lines.push("防御不足 2000，扣 5%".into());
        }
        if self.cap < 100. && self.cap > 0. && self.crit_shortfall == 0. {
            lines.push(format!("本英雄暴击率满标为 {}%", self.cap));
        }
        if self.crit_shortfall > 0. {
            lines.push(format!(
                "暴击率不满 {}%（差 {:.1}%），扣 {:.2}%",
                self.cap,
                self.crit_shortfall,
                100. * (1. - crit_deviation_factor(self.crit_shortfall, 0., 0.))
            ));
        }
        let [rate, damage] = self.excess_crit;
        if rate + damage > 0. {
            let mut parts = Vec::new();
            if rate > 0. {
                parts.push(format!("暴击率溢出 {rate:.1}%"));
            }
            if damage > 0. {
                parts.push(format!("暴伤溢出 {damage:.1}%"));
            }
            lines.push(format!(
                "{}，扣 {:.2}%",
                parts.join("、"),
                100. * (1. - crit_deviation_factor(0., rate, damage))
            ));
        }
        if self.dual_overflow < 1. {
            lines.push(format!(
                "夹攻率溢出，扣 {:.2}%",
                (1. - self.dual_overflow) * 100.
            ));
        }
        if let Some(note) = hero.scoring_note() {
            lines.push(format!("机制提示：{note}"));
        }
        lines.join("\n")
    }
}

const CRIT_DEVIATION_STEP: f64 = 2.5;
const CRIT_DEVIATION_BASE: f64 = 0.01;
const CRIT_DEVIATION_RATIO: f64 = 1.22;

/// 双暴偏离标准点的指数惩罚负担：基础扣分极少，每超 2.5% 惩罚增量按指数级放大。
fn crit_deviation_burden(delta: f64) -> f64 {
    if delta <= 0. {
        return 0.;
    }
    let steps = (delta / CRIT_DEVIATION_STEP).min(120.);
    CRIT_DEVIATION_BASE * (CRIT_DEVIATION_RATIO.powf(steps) - 1.)
}

fn crit_deviation_factor(shortfall: f64, excess_rate: f64, excess_damage: f64) -> f64 {
    1. / (1.
        + crit_deviation_burden(shortfall)
        + crit_deviation_burden(excess_rate)
        + crit_deviation_burden(excess_damage))
}

#[cfg(test)]
fn effective_scorer<'a>(
    goal: &Goal,
    hero: &'a Hero,
    base: Stats,
    inventory: Option<&'a Inventory>,
) -> impl Fn(Stats, &[u8; 24], bool) -> f64 + use<'a> {
    let score = score_parts(goal, hero, base, inventory);
    move |stats, counts, complete| score(stats, counts, complete).total
}

fn score_parts<'a>(
    goal: &Goal,
    hero: &'a Hero,
    mut base: Stats,
    inventory: Option<&'a Inventory>,
) -> impl Fn(Stats, &[u8; 24], bool) -> Score + use<'a> {
    let style = goal.style.unwrap_or_else(|| hero.recommended());
    let cap = goal.score_cap(hero);
    let starting = base;
    base[4] = base[4].min(cap);
    let units = [
        hero.base[0] * 0.08,
        hero.base[1] * 0.08,
        hero.base[2] * 0.08,
        4.,
        5.,
        7.,
        8.,
        8.,
        UNITY_BONUS,
    ];
    let core = goal.core_attributes(hero);
    let preferred = goal.preferred_sets();
    let factors: Stats =
        // 每次等价强化保留少量基础收益，手动纳入的非主攻属性也有价值。
        std::array::from_fn(|index| {
            let weight = f64::from(goal.weights[index]);
            let tier = if core[index] && weight == 0. { 0.5 } else { 0.25 };
            (tier + weight) / units[index].max(1.)
        });
    let useful = goal.effective_attributes(hero);
    let automatic = goal.style.is_none();
    let profile = (!goal.tags.is_empty()).then(|| traits::Profile::new(goal, hero));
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
    let mut needs_crit = profile.as_ref().map_or(style_crit, |p| {
        (p.crit && !p.damage_only) || (!p.custom && style_crit)
    }) || goal.tags.contains(&Tag::Reference(4));
    let custom = profile.as_ref().is_some_and(|p| p.custom);
    let value = move |stats, skills| match &profile {
        None => style.score(stats, hero, automatic, cap),
        Some(p) if p.custom => p.value(stats, cap, skills),
        Some(p) => style.score(stats, hero, automatic, cap) + p.value(stats, cap, skills),
    };
    // 每个槽位只算一次，单项偏好与任意数量的联动共享同一份期望伤害。
    let mut starts = [None; 3];
    let skills: Vec<_> = (1..=3)
        .filter_map(|n| {
            if !goal.tags.iter().any(|t| t.uses_skill(n)) {
                return None;
            }
            let formula = goal.equipped_formula(hero, n, inventory)?.expected();
            needs_crit |= formula.crit() && hero.skill_crit_chance(n, 0.) < 100.;
            let initial = formula.score(base, false, 0, false);
            let idx = usize::from(n - 1);
            let unit = initial.max(1000.);
            starts[idx] = Some(initial / unit);
            Some((
                idx,
                formula,
                initial,
                unit,
                goal.tags.contains(&Tag::Skill(n)),
            ))
        })
        .collect();
    let needs_crit = (needs_crit || goal.damage_skill.is_some() || hero.id == "c2181")
        && useful[4]
        && useful[5]
        && !(hero.id == "c2188" && goal.battle.alternate);
    let baseline = value(base, starts);
    let alternate = goal.battle.alternate;
    let selected_skill = !skills.is_empty() || goal.damage_skill.is_some();
    let auto_fit = automatic && !custom && !selected_skill;
    let growth: Stats = std::array::from_fn(|i| {
        if auto_fit
            && useful[i]
            && goal.weights[i] == 0
            && !goal.tags.iter().any(|t| {
                matches!(t, Tag::Heal(_) | Tag::Shield(_)) && hero.sustain_stat(*t) == Some(i)
            })
        {
            hero.growth[i] / units[i].max(1.)
        } else {
            0.
        }
    });
    let set_fit: Vec<_> = SETS
        .iter()
        .enumerate()
        .filter_map(|(i, &(key, _, size))| {
            if !auto_fit
                || preferred.contains(&i)
                || goal.sets.iter().any(|name| matches_set(i, name))
            {
                return None;
            }
            let points = if goal.inactive_set(hero, i, &useful) {
                if matches!(i, 4 | 6) {
                    return None;
                }
                -2.
            } else {
                let rank = hero.gear_sets.iter().position(|name| name == key)?;
                if Goal::set_attribute(i).is_some_and(|j| !useful[j]) {
                    return None;
                }
                if rank < 2 { 1.5 } else { 0.75 }
            };
            Some((i, size, points))
        })
        .collect();
    let non_crit = !hero.crit;
    let guaranteed_crit = hero.crit_damage_only && cap == 0.;
    let rate_target = if non_crit || guaranteed_crit {
        Some(0.)
    } else if useful[4] && cap > 0. {
        Some(cap)
    } else {
        // 不需要暴击的角色/方案同样要惩罚超出 100% 硬上限的无效暴击溢出。
        Some(CRIT_CAPS[0])
    };
    let cd_limit: f64 = if hero.id == "c2181" {
        175.
    } else if goal.battle.has(6) && hero.id != "c2128" && useful[5] {
        280.
    } else {
        350.
    };
    let cd_target_base = if non_crit { Some(0.) } else { Some(cd_limit) };
    let twins = hero.id == "c2185"
        && (alternate || skills.iter().any(|s| s.0 == 2) || goal.damage_skill == Some(3));
    let rule = hero.conversion(twins).filter(|&(source, dest, _)| {
        useful[source] && (auto_fit || useful[dest]) && !(selected_skill && matches!(dest, 0 | 5))
    });
    let trigger = hero.growth[4] > 0. && auto_fit && useful[4];
    let growth_mask = growth.map(|weight| weight != 0.);
    // 只比装备给本英雄带来的增益。裸面板、刻印和神器不抬高分母。
    // 传入未封顶合计值：先拆出生效面板和溢出，双暴偏离标准点按指数级扣分；
    // 排除项既不进乘区也不加权。
    move |raw: Stats, counts: &[u8; 24], complete| {
        let (mut stats, overflow) = split_stats(raw);
        let dual_overflow = 1. / (1. + overflow.dual_attack.max(0.) * 0.01);
        let threshold = if hero.id == "c2016" && stats[2] >= 2000. {
            3.
        } else {
            0.
        };
        let cd_target =
            cd_target_base.map(|limit| if twins { limit - stats[3] * 0.3 } else { limit });
        let excess_crit = [
            rate_target.map_or(0., |target| (raw[4] - starting[4].max(target)).max(0.)),
            cd_target.map_or(0., |target| (raw[5] - starting[5].max(target)).max(0.)),
        ];
        stats[4] = stats[4].min(cap);
        if let Some(target) = cd_target {
            stats[5] = stats[5].min(target.max(base[5]));
        }
        // 单件预排和未穿齐的中间组合仍可能补满暴击，不能提前压掉暴击件。
        let crit_shortfall = rate_target
            .filter(|&target| complete && needs_crit && raw[4] < target && raw[4] > starting[4])
            .map_or(0., |target| target - raw[4]);
        let multiplier = hero.score_multiplier(stats[2])
            * dual_overflow
            * crit_deviation_factor(crit_shortfall, excess_crit[0], excess_crit[1]);
        let sets = preferred
            .iter()
            .map(|&i| f64::from(counts[i] / SETS[i].2 * SETS[i].2) * 8.)
            .sum::<f64>()
            + set_fit
                .iter()
                .map(|&(i, size, points)| f64::from(counts[i] / size) * points)
                .sum::<f64>();
        let turn = if trigger && stats[4] >= cap && starting[4] < cap {
            3.
        } else {
            0.
        };
        let mut extra = sets + threshold + turn;
        for i in 0..stats.len() {
            if useful[i] {
                // 期望伤害已经包含暴击概率，只校正独立的暴伤词条分。
                let gain = (stats[i] - base[i]) * factors[i];
                extra += if i == 5 && needs_crit && gain > 0. {
                    gain * (stats[4] + 100. - cap).clamp(0., 100.) / 100.
                } else {
                    gain
                };
            } else {
                stats[i] = base[i];
            }
        }
        let mut values = [None; 3];
        for &(idx, formula, start, unit, standalone) in &skills {
            let damage = formula.score(stats, counts[13] >= 2, counts[17] / 2, counts[11] >= 4);
            values[idx] = Some(damage / unit);
            if standalone {
                extra += 40. * (damage - start) / unit;
            }
        }
        let growth = (0..9)
            .map(|i| (stats[i] - base[i]) * growth[i])
            .sum::<f64>();
        let conversion = rule.and_then(|(source, dest, ratio)| {
            let mut delta = (stats[source] - base[source]) * ratio;
            if dest == 5 {
                delta = delta.min((cd_limit - stats[5] - base[source] * ratio).max(0.));
            }
            (delta != 0.).then(|| (source, dest, delta, 0.5 * delta / units[dest]))
        });
        let points = conversion.map_or(0., |(_, _, _, points)| points);
        Score {
            total: (value(stats, values) - baseline + extra + growth + points).max(0.) * multiplier,
            growth,
            growth_mask,
            conversion,
            sets,
            threshold,
            turn,
            crit_shortfall,
            excess_crit,
            dual_overflow,
            cap: if useful[4] { cap } else { 0. },
        }
    }
}

pub fn solve(inventory: &Inventory, hero: &Hero, goal: &Goal) -> Result<Vec<Build>, String> {
    solve_available(inventory, hero, goal, &[])
}

pub(super) fn solve_available(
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
struct Frontier(std::collections::BTreeMap<i64, (f64, Partial)>);

impl Frontier {
    fn insert(&mut self, axis: f64, value: f64, state: Partial) {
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

    fn finish(self, limit: usize) -> Vec<Partial> {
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

pub fn analyze(
    inventory: &Inventory,
    hero: &Hero,
    goal: &Goal,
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
    search(inventory, hero, goal, &[], Some(analysis))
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
    fn new(inventory: &Inventory, slots: &[Vec<usize>; 6]) -> Self {
        let mut ranges = Self::default();
        for (slot, indices) in slots.iter().enumerate() {
            ranges.low[slot].fill(f64::INFINITY);
            for &index in indices {
                let piece = &inventory.items[index];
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

fn search(
    inventory: &Inventory,
    hero: &Hero,
    goal: &Goal,
    reserved: &[bool],
    analysis: Option<Analysis>,
) -> Result<Vec<Build>, String> {
    goal.validate()?;
    let style = goal.style.unwrap_or_else(|| hero.recommended());
    let useful = goal.effective_attributes(hero);
    let inactive: [bool; SETS.len()] =
        std::array::from_fn(|set| goal.inactive_set(hero, set, &useful));
    let preferred = goal.preferred_sets();
    let weights: [i16; 24] = std::array::from_fn(|set| {
        if preferred.contains(&set) && !inactive[set] {
            return 8;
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
    for (index, piece) in inventory.items.iter().enumerate() {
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
        let ranges = SlotRanges::new(inventory, &slots);
        for (slot, indices) in slots.iter_mut().enumerate() {
            let mask = ALL_SLOTS ^ (1 << slot);
            let rest = ranges.remaining(mask);
            indices.retain(|&index| {
                let mut state = initial;
                state.equip(&inventory.items[index]);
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
    let full = fits_exact_search(inventory, &slots, &required_sets);
    let partial_score = |state: &Partial, raw: Stats, stats: Stats| {
        let evaluate = || score(raw, &state.counts, false).total;
        match analysis {
            Some(a) => {
                let points = if a.target == Objective::Score {
                    evaluate()
                } else {
                    0.
                };
                a.target.value(stats, points, damage_score(state, stats))
            }
            None => damage_score(state, stats).unwrap_or_else(evaluate),
        }
    };
    let mut approximate = false;
    if !full {
        for indices in &mut slots {
            let mut groups: [Vec<usize>; SETS.len()] = Default::default();
            for &index in indices.iter() {
                groups[inventory.items[index].set].push(index);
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
                        single.equip(&inventory.items[index]);
                        let raw = single.uncapped(hero);
                        let stats = effective(raw);
                        let mut rank = partial_score(&single, raw, stats);
                        if has_minimum {
                            rank += proximity(stats, goal);
                        }
                        (index, rank, raw)
                    })
                    .collect();
                let by_score = |a: &(usize, f64, Stats), b: &(usize, f64, Stats)| {
                    b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0))
                };
                // 有上下限时，单件可行仍不代表多件能同时可行。例如两个部位都只保留高速件，
                // 组合后可能全部超速。按每条约束额外保留一个最有余量的候选，分析轴也保留最高点。
                let start = indices.len();
                ranked.select_nth_unstable_by(PIECES_PER_SET, by_score);
                indices.extend(ranked[..PIECES_PER_SET].iter().map(|entry| entry.0));
                let extremes = limits
                    .iter()
                    .map(|limit| (limit.attr, limit.maximum))
                    .chain(analysis.map(|a| (a.axis, false)));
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
    let ranges = SlotRanges::new(inventory, &slots);
    let slot_pieces: [Vec<(usize, usize, [f64; 11])>; 6] = std::array::from_fn(|slot| {
        slots[slot]
            .iter()
            .map(|&index| {
                let piece = &inventory.items[index];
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
        let mask = ALL_SLOTS & (ALL_SLOTS << (slot + 1));
        let rest = ranges.remaining(mask);
        let combinations = candidates.len() * options.len();
        let rank_intermediate = !last && !full && combinations > BEAM_WIDTH;
        let mut spread = std::collections::BTreeMap::new();
        next.clear();
        if !last {
            next.reserve(combinations.min(BEAM_BATCH));
        }
        for previous in &candidates {
            for &(index, piece_set, piece_values) in options {
                let mut state = *previous;
                state.indices[slot] = index;
                state.add_set(piece_set, !inactive[piece_set]);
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
                    state.score = score(raw, &state.counts, true).total;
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
                    state.score = partial_score(&state, raw, stats);
                    if remainder > 0 && weight > 0 && size - remainder <= rest.possible[set] {
                        state.score += f64::from(weight) * f64::from(remainder);
                    }
                    if has_minimum {
                        state.score += proximity(stats, goal);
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
                .map(|state| {
                    state.build(inventory, hero, imprint, &accessories, approximate, &score)
                })
                .collect());
        }
        if last && !ranked.is_empty() {
            ranked.sort_unstable_by(ordered);
            return Ok(ranked
                .into_iter()
                .take(limit)
                .map(|(_, state)| {
                    state.build(inventory, hero, imprint, &accessories, approximate, &score)
                })
                .collect());
        }
        if last && finalists.buckets.iter().any(|bucket| !bucket.is_empty()) {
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
        .map(|state| state.build(inventory, hero, imprint, &accessories, approximate, &score))
        .collect())
}

const EXACT_LIMIT: usize = 32_768;

pub fn full_search(counts: [usize; 6]) -> bool {
    counts.into_iter().fold(1usize, usize::saturating_mul) <= EXACT_LIMIT
}

// 按三种指定套装的已满足件数合并计数。相同计数下，后续部位的可选装备完全相同。
// 例：每个部位都有几百件散件时，指定 4+2 后仍可能只剩几十种搭配。
fn fits_exact_search(
    inventory: &Inventory,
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
            counts[group[inventory.items[index].set]] += 1;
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

// 各档只保留能进入前 limit 的方案，避免最后一槽生成十几万份完整状态。
struct Finalists {
    buckets: [Vec<Partial>; SET_PATTERNS.len()],
    cutoffs: [f64; SET_PATTERNS.len()],
    limit: usize,
}

impl Default for Finalists {
    fn default() -> Self {
        Self::with_limit(PLAN_LIMIT)
    }
}

impl Finalists {
    fn with_limit(limit: usize) -> Self {
        Self {
            buckets: std::array::from_fn(|_| Vec::new()),
            cutoffs: [f64::NEG_INFINITY; SET_PATTERNS.len()],
            limit: limit.clamp(PLAN_LIMIT_MIN, PLAN_LIMIT_MAX),
        }
    }

    fn push(&mut self, state: Partial) {
        let limit = self.limit;
        let tier = state.tier();
        // 只跳过严格低于截断分的组合，同分还需比较套装倾向和装备序号。
        if state.score < self.cutoffs[tier] {
            return;
        }
        let bucket = &mut self.buckets[tier];
        bucket.push(state);
        if bucket.len() == limit * 2 {
            self.cutoffs[tier] = bucket.select_nth_unstable_by(limit - 1, rank).1.score;
            bucket.truncate(limit);
        }
    }

    fn ordered(mut self) -> Vec<Partial> {
        let limit = self.limit;
        for bucket in &mut self.buckets {
            bucket.sort_unstable_by(|a, b| rank(b, a));
        }
        let mut result = Vec::with_capacity(limit);
        // 两两比较会循环（100、125、150）。每轮用剩余最高分作唯一基准。
        while result.len() < limit {
            let Some(best) = self
                .buckets
                .iter()
                .filter_map(|b| b.last().map(|p| p.score))
                .max_by(f64::total_cmp)
            else {
                break;
            };
            let winner = self
                .buckets
                .iter_mut()
                .find(|bucket| bucket.last().is_some_and(|p| best <= p.score * 1.30 + 1e-9))
                .unwrap();
            result.push(winner.pop().unwrap());
        }
        // 保留两条三组两件套的备选，不能替换榜首。
        let missing = 2usize.saturating_sub(result.iter().filter(|p| p.tier() == 1).count());
        for _ in 0..missing {
            let Some(extra) = self.buckets[1].pop() else {
                break;
            };
            if result.len() < limit {
                result.push(extra);
            } else if let Some(index) = result
                .iter()
                .rposition(|p| p.tier() != 1)
                .filter(|&index| index > 0)
            {
                result.remove(index);
                result.push(extra);
            } else {
                break;
            }
        }
        result
    }
}

fn retain_candidates(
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
    fn build(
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
            score_detail: parts.detail(hero),
            approximate,
            sets: SETS
                .iter()
                .enumerate()
                .flat_map(|(index, entry)| {
                    std::iter::repeat_n(
                        entry.1.to_owned(),
                        usize::from(self.counts[index] / entry.2),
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

fn rank(left: &Partial, right: &Partial) -> std::cmp::Ordering {
    right
        .score
        .total_cmp(&left.score)
        .then_with(|| right.preference.cmp(&left.preference))
        .then_with(|| left.indices.cmp(&right.indices))
}

fn proximity(stats: Stats, goal: &Goal) -> f64 {
    stats
        .iter()
        .zip(goal.minimum)
        .filter(|(_, min)| *min > 0.)
        .map(|(value, min)| (value / min).min(1.) * 130.)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_change_scoring_without_changing_skill_stats() {
        use Tag::*;
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c2016"];
        let gain = |tags: &[Tag], changes: &[(usize, f64)]| {
            let goal = Goal {
                tags: tags.iter().copied().collect(),
                ..Default::default()
            };
            let mut stats = hero.base;
            for &(i, n) in changes {
                stats[i] += n;
            }
            effective_scorer(&goal, hero, hero.base, None)(stats, &[0; 24], true)
        };
        let atk = [(0, 500.)];
        let def = [(2, 250.)];
        let rate = [(4, 20.)];
        let cd = [(5, 40.)];
        assert!(gain(&[Damage, Attack], &atk) > gain(&[Damage, Attack], &def));
        assert!(gain(&[Damage, Defense], &atk) < gain(&[Damage, Defense], &def));
        assert_eq!(gain(&[Damage, Guaranteed], &rate), 0.);
        assert!(gain(&[Damage, Guaranteed], &cd) > 0.);
        assert_eq!(gain(&[Damage, NonCrit], &cd), 0.);
        assert_eq!(gain(&[Damage, NonCrit], &rate), 0.);
        assert!(gain(&[Control, BurnBomb], &atk) > gain(&[Control], &atk));
        let tags = [Tank, HealthCycle];
        assert!(
            gain(&tags, &[(1, 3000.), (3, 50.)])
                > gain(&tags, &[(1, 3000.)]) + gain(&tags, &[(3, 50.)])
        );
        assert_eq!(gain(&[Support, Slow], &[(3, 50.)]), 0.);
    }

    #[test]
    fn skill_and_reference_tags_affect_scores_but_are_not_hard_filters() {
        let db = Catalog::embedded().unwrap();
        let hero = &db.heroes["c1003"];
        let gain = |extra: Option<Tag>, defense: f64| {
            let mut goal = Goal::default();
            goal.tags.insert(Tag::Support);
            goal.tags.extend(extra);
            let score = effective_scorer(&goal, hero, hero.base, None);
            let mut stats = hero.base;
            stats[2] = defense;
            score(stats, &[0; 24], true)
        };
        let delta = |d| gain(Some(Tag::Reference(2)), d) - gain(None, d);
        let target = hero.reference(0, 2).unwrap();
        assert!(delta(target - 50.) < delta(target));
        assert!((delta(target + 50.) - delta(target)).abs() < 1e-8);
        assert!(gain(Some(Tag::Shield(2)), 1650.) > gain(None, 1650.));
        let goal = Goal {
            tags: Tags::from([
                Tag::Tank,
                Tag::Skill(1),
                Tag::Link(Link {
                    factors: 0b1010,
                    ..Default::default()
                }),
            ]),
            ..Default::default()
        };
        assert!(goal.validate().is_ok());
        assert!(goal.effective_attributes(hero)[0]);
        let score = effective_scorer(&goal, hero, hero.base, None);
        let mut changed = hero.base;
        changed[0] += 1000.;
        assert!(score(changed, &[0; 24], true) > score(hero.base, &[0; 24], true) + 5.);
        for tag in [Tag::Skill(0), Tag::Reference(8), Tag::Link(Link::default())] {
            assert!(
                Goal {
                    tags: Tags::from([tag]),
                    ..Default::default()
                }
                .validate()
                .is_err()
            );
        }
    }

    #[test]
    fn linking_a_skill_uses_its_scaling_once_and_survives_save() {
        let db = Catalog::embedded().unwrap();
        let hero = &db.heroes["c1003"];
        let link = Link {
            factors: (1 << 12) | (1 << 3),
            ..Default::default()
        };
        let mut goal = Goal {
            tags: Tags::from([Tag::Tank, Tag::Link(link)]),
            ..Default::default()
        };
        assert!(goal.effective_attributes(hero)[0]);
        assert!(goal.effective_attributes(hero)[3]);
        let mut changed = hero.base;
        changed[0] += 1000.;
        let score = |g: &Goal| effective_scorer(g, hero, hero.base, None)(changed, &[0; 24], true);
        let linked = score(&goal);
        assert!(linked > 5., "{linked}");
        let saved: Goal = serde_json::from_str(&serde_json::to_string(&goal).unwrap()).unwrap();
        assert_eq!(linked, score(&saved));
        goal.tags.insert(Tag::Skill(1));
        assert!(score(&goal) > linked);
        goal.tags.insert(Tag::Slow);
        assert!(goal.validate().is_err());
    }

    #[test]
    fn recommendations_require_skills_that_benefit_from_the_set() {
        let catalog = Catalog::embedded().unwrap();
        let auto = Goal::default();
        for hero in catalog.heroes.values() {
            let useful = auto.effective_attributes(hero);
            for name in &hero.gear_sets {
                let index = SETS.iter().position(|set| set.0 == name).unwrap();
                assert!(
                    !auto.inactive_set(hero, index, &useful),
                    "{} {name}",
                    hero.name
                );
            }
        }
        for id in [
            "c1007", "c1060", "c1128", "c1152", "c1170", "c1178", "c2009", "c2188", "c6024",
        ] {
            let hero = &catalog.heroes[id];
            assert!(!hero.gear_sets.iter().any(|set| set == "HitSet"), "{id}");
            assert!(!auto.effective_attributes(hero)[6], "{id}");
        }
        for id in [
            "c1125", "c1168", "c2048", "c3001", "c3074", "c5112", "c6065",
        ] {
            let hero = &catalog.heroes[id];
            assert!(hero.gear_sets.iter().any(|set| set == "HitSet"), "{id}");
            assert!(auto.effective_attributes(hero)[6], "{id}");
        }
        // 无法获得强化的旁观者和英：排除免疫、抵抗与守护（护盾）套。
        for set in ["ImmunitySet", "ResistSet", "ProtectionSet"] {
            assert!(
                catalog.heroes["c2128"].avoid_sets.iter().any(|s| s == set),
                "c2128 should avoid {set}"
            );
        }
        // 命中必暴角色（非全技能必暴的 c2129 除外）显式排除暴击套。
        for id in ["c1009", "c2009", "c5110"] {
            assert!(
                catalog.heroes[id]
                    .avoid_sets
                    .iter()
                    .any(|s| s == "CriticalSet"),
                "{id} should avoid CriticalSet"
            );
        }
        assert!(
            !catalog.heroes["c2129"]
                .avoid_sets
                .iter()
                .any(|s| s == "CriticalSet")
        );
        // 弱化套：回收满概率控制（含自晕 c1168），保留未满概率无法行动控制，并推广到 85% 关键弱化/驱散。
        for id in [
            "c1037", "c1050", "c1111", "c1015", "c1118", "c1147", "c2006", "c5001", "c5069",
            "c5082", "c5111",
        ] {
            assert!(
                catalog.heroes[id]
                    .gear_sets
                    .iter()
                    .any(|s| s == "WeakeningSet"),
                "{id} should recommend WeakeningSet"
            );
        }
        for id in [
            "c1012", "c1049", "c1081", "c1126", "c1168", "c1189", "c2109", "c4004", "c5072",
        ] {
            assert!(
                !catalog.heroes[id]
                    .gear_sets
                    .iter()
                    .any(|s| s == "WeakeningSet"),
                "{id} should not recommend WeakeningSet"
            );
        }
        for id in [
            "c1106", "c1128", "c1137", "c1162", "c4158", "c5070", "c5112",
        ] {
            assert!(
                catalog.heroes[id]
                    .gear_sets
                    .iter()
                    .any(|s| s == "PursuitSet"),
                "{id} should recommend PursuitSet"
            );
        }
        for id in ["c2002", "c2049", "c3158"] {
            assert!(
                !catalog.heroes[id]
                    .gear_sets
                    .iter()
                    .any(|s| s == "PursuitSet"),
                "{id} should not recommend PursuitSet"
            );
        }
        for id in [
            "c1067", "c1159", "c1173", "c1178", "c1191", "c2012", "c2079", "c2181",
        ] {
            assert!(
                catalog.heroes[id]
                    .gear_sets
                    .iter()
                    .any(|s| s == "WarfareSet"),
                "{id} should recommend WarfareSet"
            );
        }
        for id in ["c2188", "c1007", "c1178"] {
            assert!(
                !catalog.heroes[id]
                    .gear_sets
                    .iter()
                    .any(|set| set == "PenetrationSet"),
                "{id}"
            );
        }
        let hero = &catalog.heroes["c1128"];
        let mut by_minimum = Goal::default();
        by_minimum.minimum[6] = 40.;
        let mut by_weight = Goal::default();
        by_weight.weights[6] = 1;
        let by_attr = Goal {
            useful: Some([true; 9]),
            ..Goal::default()
        };
        let by_set = Goal {
            sets: vec!["命中".into()],
            ..Goal::default()
        };
        for manual in [by_minimum, by_weight, by_attr, by_set] {
            let useful = manual.effective_attributes(hero);
            assert!(useful[6]);
            assert!(!manual.inactive_set(hero, 5, &useful));
        }
    }

    #[test]
    fn inactive_set_cannot_outrank_better_stats_by_completing_a_pair() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1007"];
        let piece = |slot: usize, set: &str, speed: u8, id: usize| {
            Piece::parse(
                &json!({
                    "gear": SLOT_KEYS[slot], "set":set, "level":90, "enhance":15, "id":id+1,
                    "main":{"type":"Health","value":525},
                    "substats":[{"type":"Speed","value":speed}]
                }),
                id,
            )
            .unwrap()
        };
        for inactive in ["HitSet", "PenetrationSet"] {
            let mut inventory = Inventory {
                audit: Default::default(),
                local: Default::default(),
                path: Default::default(),
                skipped: 0,
                worn: vec![],
                items: (0..6)
                    .map(|slot| piece(slot, if slot < 4 { "SpeedSet" } else { inactive }, 10, slot))
                    .collect(),
            };
            inventory.items.push(piece(5, "DefenseSet", 12, 6));
            let plans = solve(&inventory, hero, &Goal::default()).unwrap();
            assert_eq!(plans[0].sets, ["速度"], "{inactive}");
            assert!(plans[0].score > plans[1].score);
            let manual = Goal {
                sets: vec![inactive.into()],
                ..Goal::default()
            };
            let requested = solve(&inventory, hero, &manual).unwrap();
            assert_eq!(requested[0].combination(), "4+2");
            let strict = Goal {
                strict: true,
                ..Goal::default()
            };
            assert!(!strict.accepts(&inventory.items[4], hero, None));
        }
    }

    #[test]
    fn overflow_is_scored_globally_and_only_explicit_maximum_filters_raw_totals() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let inventory = |rate: f64, damage: f64| {
            Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: Default::default(),
            worn: vec![],
            skipped: 0,
            items: SLOT_KEYS.iter().enumerate().map(|(slot, key)| {
                // 破灭与暴击套同时生效，第一件承担待测的尾差。
                let chance = if slot == 0 { rate - hero.base[4] - 12. - 5. * 14. } else { 14. };
                let crit_damage = if slot == 0 { damage - hero.base[5] - 60. - 5. * 25. } else { 25. };
                let set = if slot < 4 { "DestructionSet" } else { "CriticalSet" };
                Piece::parse(&json!({
                    "id":slot+1, "gear":key, "set":set, "level":90, "enhance":15,
                    "main":{"type":"Attack","value":100},
                    "substats":[{"type":ATTRS[4],"value":chance}, {"type":ATTRS[5],"value":crit_damage}]
                }),slot).unwrap()
            }).collect(),
        }
        };
        for strict in [false, true] {
            let mut goal = Goal {
                strict,
                style: Some(Style::Damage),
                useful: Some([true; 9]),
                ..Default::default()
            };
            goal.weights[4] = 10;
            goal.weights[5] = 10;
            goal.minimum[4] = 100.;
            goal.minimum[5] = 350.;
            let capped = solve(&inventory(100., 350.), hero, &goal)
                .unwrap()
                .remove(0);
            let full = solve(&inventory(120., 400.), hero, &goal)
                .unwrap()
                .remove(0);
            assert_eq!(capped.stats, full.stats);
            assert!(full.score < capped.score);
            assert_eq!(capped.overflow, Overflow::default());
            assert_eq!(full.overflow.crit_rate, 20.);
            assert_eq!(full.overflow.crit_damage, 50.);
            assert_eq!(
                goal.preview_panel(hero, None, &full.pieces).unwrap(),
                (full.stats, full.overflow)
            );
            // 不再有 120/400/30 的固定硬上限：更多溢出仍可求解，但有效分继续下降。
            let more = solve(&inventory(130., 420.), hero, &goal)
                .unwrap()
                .remove(0);
            assert!(more.score < full.score);
            assert!(solve(&inventory(120.1, 350.), hero, &goal).is_ok());
            assert!(solve(&inventory(100., 400.1), hero, &goal).is_ok());
            assert!(solve(&inventory(99.9, 400.), hero, &goal).is_err());
            assert!(solve(&inventory(120., 349.9), hero, &goal).is_err());
            goal.maximum[4] = Some(100.);
            let message = solve(&inventory(100.1, 400.), hero, &goal).unwrap_err();
            assert!(
                message.contains("上限 100%") && message.contains("100.1%"),
                "{message}"
            );
            assert!(solve(&inventory(100., 400.), hero, &goal).is_ok());
            goal.maximum[4] = None;
            goal.maximum[5] = Some(400.);
            let message = solve(&inventory(100., 400.1), hero, &goal).unwrap_err();
            assert!(
                message.contains("上限 400%") && message.contains("400.1%"),
                "{message}"
            );
            goal.maximum[5] = Some(362.);
            assert!(solve(&inventory(100., 362.1), hero, &goal).is_err());
            goal.maximum[5] = Some(390.);
            assert!(solve(&inventory(100., 390.), hero, &goal).is_ok());
            assert!(solve(&inventory(100., 390.1), hero, &goal).is_err());
            // 显式上限可以高于旧的 400/30 硬限制。
            goal.maximum[5] = Some(401.);
            assert!(goal.validate().is_ok());
            let above = solve(&inventory(100., 401.), hero, &goal)
                .unwrap()
                .remove(0);
            assert_eq!(above.overflow.crit_damage, 51.);
            goal.maximum[5] = None;
            goal.minimum[5] = 351.;
            assert!(goal.validate().is_err());
        }
        // 溢出折减对所有属性全局生效，且随溢出量严格递减。
        let goal = Goal {
            style: Some(Style::Damage),
            useful: Some([true; 9]),
            ..Default::default()
        };
        let scorer = effective_scorer(&goal, hero, hero.base, None);
        let mut stats = hero.base;
        stats[0] += 2000.;
        stats[4] = 100.;
        stats[5] = 350.;
        stats[8] = 30.;
        for (index, values) in [
            (4, [100., 101., 120.]),
            (5, [350., 351., 400.]),
            (8, [30., 31., 60.]),
        ] {
            let scores: Vec<_> = values
                .into_iter()
                .map(|value| {
                    let mut changed = stats;
                    changed[index] = value;
                    scorer(changed, &[0; 24], true)
                })
                .collect();
            assert!(
                scores[0] > scores[1] && scores[1] > scores[2],
                "{index} {scores:?}"
            );
        }
        assert_eq!(crit_deviation_factor(0., 0., 0.), 1.);
        assert!(crit_deviation_factor(0., 20., 50.) < 1.);
        let mut current = inventory(125., 402.);
        for piece in &mut current.items {
            piece.owner.clone_from(&hero.id);
        }
        let worn = current.current_build(hero).unwrap();
        assert_eq!(worn.overflow.crit_rate, 25.);
        assert_eq!(worn.overflow.crit_damage, 52.);
    }

    #[test]
    fn set_bonuses_follow_the_static_table_including_negative_health_and_speed() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let table = catalog::inflate(include_bytes!("../../../../assets/heroes.json.gz")).unwrap();
        let mut checked = 0;
        for item in table["itemSets"].as_object().unwrap().values() {
            let name = item["name"]
                .as_str()
                .unwrap()
                .trim_end_matches("套装")
                .trim_end_matches('值');
            let Some(set) = SETS.iter().position(|(_, label, _)| *label == name) else {
                continue;
            };
            let size = SETS[set].2;
            assert_eq!(item["set_number"], size);
            let mut state = Partial::default();
            state.counts[set] = size;
            let mut expected = hero.base;
            for field in 1..=4 {
                let kind = &item[format!("type{field}")];
                let Some(index) = [
                    "att_rate",
                    "max_hp_rate",
                    "def_rate",
                    "speed_rate",
                    "cri",
                    "cri_dmg",
                    "acc",
                    "res",
                    "coop",
                ]
                .iter()
                .position(|label| kind == *label) else {
                    continue;
                };
                let rate = item[format!("effect{field}")].as_f64().unwrap();
                if index < 4 {
                    expected[index] = (expected[index] * (1. + rate) + 1e-7).floor();
                } else {
                    expected[index] += rate * 100.;
                }
            }
            assert_eq!(state.uncapped(hero), expected, "{name}");
            checked += 1;
        }
        assert_eq!(checked, SETS.len());
    }

    #[test]
    fn maximum_permanent_bonuses_apply_once_to_the_panel() {
        let catalog = Catalog::embedded().unwrap();
        let luna = &catalog.heroes["c1066"];
        let senya = &catalog.heroes["c1106"];
        assert_eq!(
            Goal::default().preview_stats(luna, None, None).unwrap()[4],
            45.
        );
        let mut goal = Goal::default();
        goal.accessories.artifact = Some("efk01".into());
        goal.accessories.level = Some(30);
        assert_eq!(goal.preview_stats(senya, None, None).unwrap()[0], 1597.);
    }

    #[test]
    fn smart_crit_preference_keeps_the_real_panel_and_manual_choices() {
        let catalog = Catalog::embedded().unwrap();
        let automatic = Goal::default();
        for (code, style, mask) in [
            ("c2089", Style::Opener, [false, false]),
            ("c2073", Style::Support, [false, false]),
            ("c1137", Style::Defense, [false, false]),
            ("c2188", Style::Defense, [false, false]),
            ("c1036", Style::Tank, [false, false]),
            ("c1111", Style::Fast, [true, true]),
            ("c1145", Style::Bruiser, [true, true]),
            ("c1170", Style::Bruiser, [true, true]),
            ("c1009", Style::Damage, [false, true]),
            ("c5110", Style::Damage, [false, true]),
        ] {
            let hero = &catalog.heroes[code];
            assert_eq!(hero.recommended(), style, "{code}");
            assert_eq!(automatic.effective_attributes(hero)[4..=5], mask, "{code}");
            let base = automatic.preview_stats(hero, None, None).unwrap();
            let mut rate = base;
            rate[4] += 15.;
            let mut damage = base;
            damage[5] += 30.;
            let score = |stats| style.score(stats, hero, true, hero.crit_rate_score_cap());
            assert_eq!(score(rate) > score(base), mask[0], "{code}");
            assert_eq!(score(damage) > score(base), mask[1], "{code}");
            if hero.crit_damage_only {
                assert!(base[4] < 100.);
                assert!(!hero.gear_sets.iter().any(|set| set == "CriticalSet"));
                assert!(hero.gear_sets.iter().any(|set| set == "DestructionSet"));
                let manual = Goal {
                    style: Some(style),
                    ..Default::default()
                };
                assert!(!manual.effective_attributes(hero)[4]);
                assert_eq!(
                    style.score(rate, hero, false, hero.crit_rate_score_cap()),
                    style.score(base, hero, false, hero.crit_rate_score_cap())
                );
            }
        }
    }

    #[test]
    fn special_crit_and_defense_scoring_does_not_change_stats() {
        let db = Catalog::embedded().unwrap();
        let mut count = 0;
        for hero in db
            .heroes
            .values()
            .filter(|h| h.crit_rate_score_cap() == 50.)
        {
            count += 1;
            let goal = Goal {
                style: Some(Style::Damage),
                useful: Some([true; 9]),
                ..Default::default()
            };
            let scorer = effective_scorer(&goal, hero, hero.base, None);
            let score = |s| scorer(s, &[0; 24], true);
            let mut panel = hero.base;
            panel[4] = 49.;
            let low = score(panel);
            assert!(
                (low - crit_deviation_factor(1., 0., 0.) * scorer(panel, &[0; 24], false)).abs()
                    < 1e-8
            );
            panel[4] = 50.;
            let full = score(panel);
            panel[4] = 52.5;
            let slight_over = score(panel);
            panel[4] = 60.;
            let more_over = score(panel);
            panel[4] = 90.;
            let heavy_over = score(panel);
            assert!(full > low);
            assert!(full > slight_over && slight_over > more_over && more_over > heavy_over);
            assert!((slight_over - full * crit_deviation_factor(0., 2.5, 0.)).abs() < 1e-8);
            assert!((heavy_over - full * crit_deviation_factor(0., 40., 0.)).abs() < 1e-8);
            assert_eq!(panel[4], 90.);
        }
        assert!(count >= 3);

        // 斗神（诺托斯）：常态与变身均按 50% 暴击率、175% 暴伤计分；
        // 暴击率不足/溢出 50% 均扣分，暴伤不满 175% 不扣分、溢出 175% 指数级扣分。
        let notos = &db.heroes["c2181"];
        for alternate in [false, true] {
            let mut goal = Goal::default();
            goal.battle.alternate = alternate;
            let scorer = effective_scorer(&goal, notos, notos.base, None);
            let score = |rate, cd| {
                let mut panel = notos.base;
                panel[1] += 10000.;
                panel[4] = rate;
                panel[5] = cd;
                scorer(panel, &[0; 24], true)
            };
            let exact = score(50., 175.);
            assert!(exact > score(49., 175.));
            assert!(score(49., 175.) > score(45., 175.));
            assert!(score(45., 175.) > score(35., 175.));
            assert!(exact > score(51., 175.));
            assert!(score(51., 175.) > score(55., 175.));
            assert!(score(55., 175.) > score(65., 175.));
            assert!(score(50., 175.) > score(50., 165.));
            assert!(exact > score(50., 176.));
            assert!(score(50., 176.) > score(50., 180.));
            assert!(score(50., 180.) > score(50., 195.));
            let small_drop = 1. - score(51., 175.) / exact;
            assert!(small_drop < 0.002);
            let b1 = crit_deviation_burden(2.5);
            let b2 = crit_deviation_burden(5.0) - b1;
            let b3 = crit_deviation_burden(7.5) - crit_deviation_burden(5.0);
            assert!((b2 / b1 - CRIT_DEVIATION_RATIO).abs() < 1e-8);
            assert!((b3 / b2 - CRIT_DEVIATION_RATIO).abs() < 1e-8);
        }

        let hero = &db.heroes["c1007"];
        let goal = Goal {
            style: Some(Style::Damage),
            ..Default::default()
        };
        let base = hero.base[4] + hero.passive[4];
        let scorer = effective_scorer(&goal, hero, hero.base, None);
        let score = |rate, complete| {
            let mut panel = hero.base;
            panel[0] += 2000.;
            panel[4] = rate;
            panel[5] = 290.;
            scorer(panel, &[0; 24], complete)
        };
        assert_eq!(score(100., true), score(100., false));
        assert_eq!(score(base, true), score(base, false));
        for rate in [base + 1., 50., 70., 95., 99.] {
            let expected = crit_deviation_factor(100. - rate, 0., 0.);
            assert!((score(rate, true) - score(rate, false) * expected).abs() < 1e-8);
        }
        assert!(score(100., true) > score(97.5, true));
        assert!(score(97.5, true) > score(90., true));
        assert!(score(90., true) > score(70., true));
        assert!(score(70., true) > score(base + 1., true));
        assert!(score(100., true) > score(105., true));
        assert!(score(105., true) > score(115., true));
        let guaranteed = &db.heroes["c2009"];
        assert_eq!(goal.effective_attributes(guaranteed)[4..=5], [false, true]);
        // 不可暴击英雄增加暴击率/暴伤按溢出扣分；必暴英雄增加暴击率按溢出扣分，暴伤仍有效。
        let non_crit = db.heroes.values().find(|h| !h.crit).unwrap();
        let non_crit_scorer = effective_scorer(&Goal::default(), non_crit, non_crit.base, None);
        let mut base_panel = non_crit.base;
        base_panel[0] += 1500.;
        let mut with_rate = base_panel;
        with_rate[4] += 15.;
        let mut with_cd = base_panel;
        with_cd[5] += 20.;
        assert!(
            non_crit_scorer(base_panel, &[0; 24], true)
                > non_crit_scorer(with_rate, &[0; 24], true)
        );
        assert!(
            non_crit_scorer(base_panel, &[0; 24], true) > non_crit_scorer(with_cd, &[0; 24], true)
        );
        let guaranteed_scorer =
            effective_scorer(&Goal::default(), guaranteed, guaranteed.base, None);
        let mut guaranteed_panel = guaranteed.base;
        guaranteed_panel[0] += 1500.;
        guaranteed_panel[5] = 250.;
        let mut guaranteed_more_cd = guaranteed_panel;
        guaranteed_more_cd[5] = 300.;
        assert!(
            guaranteed_scorer(guaranteed_more_cd, &[0; 24], true)
                > guaranteed_scorer(guaranteed_panel, &[0; 24], true)
        );
        let mut guaranteed_with_rate = guaranteed_more_cd;
        guaranteed_with_rate[4] += 15.;
        assert!(
            guaranteed_scorer(guaranteed_more_cd, &[0; 24], true)
                > guaranteed_scorer(guaranteed_with_rate, &[0; 24], true)
        );
        let hero = &db.heroes["c2016"];
        assert_eq!(hero.score_multiplier(1999.), 0.95);
        assert_eq!(hero.score_multiplier(2000.), 1.);
    }
    #[test]
    fn smart_recommendation_follows_table_for_defense_knight() {
        let catalog = Catalog::embedded().unwrap();
        // 深渊优芬妮（c2016）：骑士、防御成长极强，推荐表定位为防御输出
        // （斗士输出，需要暴击）；与拉斯（承伤、不需要暴击）区分开。
        let hero = &catalog.heroes["c2016"];
        assert_eq!(hero.recommended(), Style::Defense);
        assert!(hero.crit_needed());
        // 同主属性、只换副属性，隔离方向差异：暴击向 / 承伤向 / 高速向各一件。
        let variants: [&[(&str, u32)]; 3] = [
            &[
                ("AttackPercent", 30),
                ("CriticalHitChancePercent", 20),
                ("CriticalHitDamagePercent", 40),
            ],
            &[("HealthPercent", 35), ("Defense", 120)],
            &[("Speed", 22), ("EffectivenessPercent", 30)],
        ];
        let mut items = Vec::new();
        for (slot, gear_name) in SLOT_KEYS.iter().enumerate() {
            for variant in variants {
                let subs: Vec<_> = variant
                    .iter()
                    .map(|(kind, value)| json!({"type": kind, "value": value}))
                    .collect();
                items.push(
                    Piece::parse(
                        &json!({
                            "gear": gear_name, "set": "HealthSet", "level": 85, "enhance": 15,
                            "main": {"type": "Attack", "value": 525},
                            "substats": subs,
                        }),
                        slot,
                    )
                    .unwrap(),
                );
            }
        }
        let inventory = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: PathBuf::new(),
            worn: vec![],
            skipped: 0,
            items,
        };
        let smart = solve(&inventory, hero, &Goal::default()).unwrap().remove(0);
        let tank = solve(
            &inventory,
            hero,
            &Goal {
                style: Some(Style::Tank),
                ..Default::default()
            },
        )
        .unwrap()
        .remove(0);
        // 智能推荐首次生成即按推荐表方向选件，与手动同方向结果一致。
        let defense = solve(
            &inventory,
            hero,
            &Goal {
                style: Some(Style::Defense),
                ..Default::default()
            },
        )
        .unwrap()
        .remove(0);
        assert_eq!(smart.stats, defense.stats);
        assert_ne!(smart.stats, tank.stats);
        assert!(smart.stats[4] > tank.stats[4], "防御斗士应需要暴击率");
        assert!(tank.stats[1] > smart.stats[1], "承伤方向应优先生命");
    }

    #[test]
    fn torrent_is_not_attack_and_strict_does_not_change_score() {
        assert_eq!(Goal::set_attribute(17), None);
        let db = Catalog::embedded().unwrap();
        let hero = &db.heroes["c1119"];
        let mut goal = Goal::default();
        goal.tags.insert(Tag::Prefer(17));
        let mut counts = [0; 24];
        counts[17] = 2;
        let mut raw = hero.base;
        raw[4] = 100.;
        raw[5] = 350.;
        let score =
            |g: &Goal, stats| effective_scorer(g, hero, hero.base, None)(stats, &counts, true);
        let start = score(&goal, raw);
        assert!(start > 0.);
        goal.strict = !goal.strict;
        assert_eq!(score(&goal, raw), start);
        raw[4] += 20.;
        raw[5] += 50.;
        let expected =
            start * crit_deviation_factor(0., 70., 50.) / crit_deviation_factor(0., 50., 0.);
        assert!((score(&goal, raw) - expected).abs() < 1e-6);
        assert!(score(&goal, raw) < start);
    }

    #[test]
    fn only_strict_mode_bans_ineffective_sets_before_ranking() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"]; // 拉斯：守护骑士、承伤、不需要暴击
        assert_eq!(hero.recommended(), Style::Tank);
        assert!(!hero.crit_needed());
        let crit_set = SETS
            .iter()
            .position(|entry| entry.0 == "CriticalSet")
            .unwrap();
        let mut items = Vec::new();
        for (slot, gear_name) in SLOT_KEYS.iter().enumerate() {
            // 暴击套一件：副属性更强（生命35+防御120）；速度套一件稍弱（生命30+防御100）。
            for (set, hp, def) in [("CriticalSet", 35, 120), ("SpeedSet", 30, 100)] {
                items.push(
                    Piece::parse(
                        &json!({
                            "gear": gear_name, "set": set, "level": 85, "enhance": 15,
                            "main": {"type": "Health", "value": 525},
                            "substats": [
                                {"type": "HealthPercent", "value": hp},
                                {"type": "Defense", "value": def},
                            ],
                        }),
                        slot,
                    )
                    .unwrap(),
                );
            }
        }
        let inventory = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: PathBuf::new(),
            worn: vec![],
            skipped: 0,
            items,
        };
        // 暴击本身不加有效分，但 4+2 必须优先于只有速度四件的散搭。
        let smart = solve(&inventory, hero, &Goal::default()).unwrap().remove(0);
        assert_eq!(smart.sets, ["速度", "暴击"]);
        let strict = Goal {
            strict: true,
            ..Goal::default()
        };
        assert!(
            solve(&inventory, hero, &strict).unwrap()[0]
                .pieces
                .iter()
                .all(|p| p.set != crit_set)
        );
        let manual = solve(
            &inventory,
            hero,
            &Goal {
                style: Some(Style::Damage),
                ..Default::default()
            },
        )
        .unwrap()
        .remove(0);
        assert!(manual.pieces.iter().any(|piece| piece.set == crit_set));
    }

    #[test]
    fn worn_pieces_shows_partial_current_gear_per_slot() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let mut inventory = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: PathBuf::new(),
            worn: vec![],
            skipped: 0,
            items: SLOT_KEYS
                .iter()
                .enumerate()
                .map(|(index, slot)| {
                    Piece::parse(
                        &json!({"gear":slot, "set":"HealthSet", "level":85, "enhance":15,
                    "main":{"type":"Attack","value":100}, "substats":[]}),
                        index,
                    )
                    .unwrap()
                })
                .collect(),
        };
        for slot in [0, 1, 3] {
            inventory.items[slot].owner = hero.id.clone();
        }
        // 六件未齐时完整现况方案不存在，但已配槽位仍能逐件显示。
        assert!(inventory.current_build(hero).is_none());
        let worn = inventory
            .current_equipment(hero, &Goal::default())
            .1
            .map(|piece| piece.cloned());
        assert!(worn[0].is_some() && worn[1].is_some() && worn[3].is_some());
        assert!(worn[2].is_none() && worn[4].is_none() && worn[5].is_none());
        assert_eq!(worn[3].as_ref().unwrap().slot, 3);
        let preview = Goal::default()
            .preview_panel(hero, Some(&inventory), worn.iter().flatten())
            .unwrap()
            .0;
        let expected = inventory
            .items
            .iter()
            .take(2)
            .chain([&inventory.items[3]])
            .fold(Partial::default(), |mut state, piece| {
                state.equip(piece);
                state
            });
        assert_eq!(preview, expected.stats(hero));
        assert_ne!(preview, hero.base);
    }

    #[test]
    fn unity_stacks_and_self_imprint_are_capped_and_legacy_goals_still_load() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1028"];
        let mut goal: Goal = serde_json::from_value(json!({
            "minimum":[0,0,0,0,0,0,0,0], "maximum":[null,null,null,null,null,null,null,null],
            "weights":[1,0,0,0,0,0,0,0], "useful":[true,true,true,true,true,true,true,true]
        }))
        .unwrap();
        assert_eq!(goal.minimum[8], 0.);
        assert_eq!(goal.weights[8], 0);
        assert_eq!(goal.maximum[8], None);
        assert!(goal.useful.unwrap()[8]);
        let inventory = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: Default::default(),
            skipped: 0,
            worn: vec![],
            items: SLOT_KEYS
                .iter()
                .enumerate()
                .map(|(index, slot)| {
                    Piece::parse(&json!({
                "id":index.to_string(),"gear":slot,"set":"UnitySet","level":90,"enhance":15,
                "main":{"type":"Attack","value":525},"substats":[]
            }),index).unwrap()
                })
                .collect(),
        };
        let mut partial = Partial::default();
        assert_eq!(partial.stats(hero)[8], 3.);
        for (piece, expected) in inventory.items.iter().zip([3., 11., 11., 19., 19., 27.]) {
            partial.equip(piece);
            assert_eq!(partial.stats(hero)[8], expected);
        }
        goal.minimum[8] = 28.;
        assert!(solve(&inventory, hero, &goal).is_err());
        goal.imprint = Some(ImprintChoice {
            team: false,
            grade: 7,
        });
        assert_eq!(
            solve(&inventory, hero, &goal).unwrap()[0].stats[8],
            DUAL_CAP
        );
        goal.strict = true;
        let overflowing = solve(&inventory, hero, &goal).unwrap().remove(0);
        assert_eq!(overflowing.stats[8], DUAL_CAP);
        assert!(overflowing.overflow.dual_attack > 0.);
        goal.strict = false;
        goal.imprint = Some(ImprintChoice {
            team: true,
            grade: 7,
        });
        goal.minimum[8] = 27.;
        assert_eq!(solve(&inventory, hero, &goal).unwrap()[0].stats[8], 27.);
        goal.minimum[8] = 0.;
        goal.maximum[8] = Some(26.);
        assert!(solve(&inventory, hero, &goal).is_err());
        goal.maximum[8] = Some(DUAL_CAP + 1.);
        assert!(goal.validate().is_ok());
        goal.maximum[8] = Some(100.);
        assert!(solve(&inventory, hero, &goal).is_ok());
    }

    #[test]
    fn same_inventory_respects_hero_scaling_and_explicit_masks() {
        let catalog = Catalog::embedded().unwrap();
        let defense = &catalog.heroes["c2016"];
        let mut attacker = defense.clone();
        attacker.scaling = "攻击".into();
        attacker.positioning = Some(Style::Damage);
        let mut inventory = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: Default::default(),
            skipped: 0,
            worn: vec![],
            items: vec![],
        };
        for (i, slot) in SLOT_KEYS.iter().enumerate() {
            let piece = |amount: u32| {
                Piece::parse(&json!({
                "id":format!("{i}-{amount}"), "gear":slot, "set":"HealthSet", "level":85,"enhance":15,
                "main":{"type":"Health","value":100},"substats":[{"type":"AttackPercent","value":amount}]
            }),i).unwrap()
            };
            inventory.items.push(piece(1));
            if i == 0 {
                inventory.items.push(piece(25));
            }
        }
        let goal = Goal::default();
        let plans = solve(&inventory, defense, &goal).unwrap();
        assert_ne!(plans[0].stats[0], plans[1].stats[0]);
        assert_eq!(plans[0].score, plans[1].score);
        let plans = solve(&inventory, &attacker, &goal).unwrap();
        assert!(plans[0].score > plans[1].score);
        let mut mask = goal.effective_attributes(&attacker);
        mask[0] = false;
        let plans = solve(
            &inventory,
            &attacker,
            &Goal {
                useful: Some(mask),
                ..goal
            },
        )
        .unwrap();
        assert_eq!(plans[0].score, plans[1].score);
    }

    #[test]
    fn only_a_strict_thirty_percent_lead_breaks_set_priority() {
        let order = |scores: [f64; 5]| {
            let mut finalists = Finalists::default();
            for (score, (four_piece, pairs)) in
                scores
                    .into_iter()
                    .zip([(true, 1), (false, 3), (true, 0), (false, 1), (false, 0)])
            {
                finalists.push(Partial {
                    score,
                    four_piece,
                    pairs,
                    ..Default::default()
                });
            }
            finalists
                .ordered()
                .iter()
                .map(Partial::tier)
                .collect::<Vec<_>>()
        };
        assert_eq!(order([100., 130., 130., 130., 130.]), [0, 1, 2, 3, 4]);
        assert_eq!(order([100., 130.01, 0., 0., 0.])[0], 1);
        assert_eq!(order([100., 125., 150., 0., 0.])[0], 1);
        assert_eq!(order([0., 100., 130., 0., 0.])[0], 1);
        assert_eq!(order([0., 100., 130.01, 0., 0.])[0], 2);
        assert_eq!(order([0., 0., 0., 100., 130.01])[0], 4);
        assert_eq!(order([0.; 5]), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn set_tiers_count_only_activated_pieces() {
        let mut piece = Piece::parse(
            &json!({
                "gear":"Weapon", "set":"SpeedSet", "level":85, "enhance":15,
                "main":{"type":"Attack","value":525}, "substats":[]
            }),
            0,
        )
        .unwrap();
        for (sets, expected) in [
            ([3, 3, 3, 3, 0, 0], 0),
            ([0, 0, 1, 1, 4, 4], 1),
            ([0, 0, 0, 0, 0, 0], 1),
            ([3, 3, 3, 3, 3, 3], 2),
            ([3, 0, 3, 1, 3, 0], 3),
            ([0, 1, 2, 3, 4, 5], 4),
        ] {
            let mut state = Partial::default();
            for set in sets {
                piece.set = set;
                state.equip(&piece);
            }
            assert_eq!(state.tier(), expected, "{sets:?}");
        }
    }

    #[test]
    fn sustain_styles_reward_complete_sets_and_respect_explicit_requirements() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1117"];
        let mut inventory = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: Default::default(),
            skipped: 0,
            worn: vec![],
            items: vec![],
        };
        for slot in SLOT_KEYS {
            for set in ["CounterSet", "LifestealSet"] {
                let index = inventory.items.len();
                inventory.items.push(
                    Piece::parse(
                        &json!({
                            "id":format!("{index}"), "gear":slot, "set":set,
                            "level":85, "enhance":15, "main":{"type":"AttackPercent","value":10},
                            "substats":[]
                        }),
                        index,
                    )
                    .unwrap(),
                );
            }
        }
        let mut goal = Goal::default();
        for (style, expected) in [(None, "反击"), (Some(Style::Drain), "吸血")] {
            goal.style = style;
            let plans = solve(&inventory, hero, &goal).unwrap();
            assert_eq!(plans[0].sets, [expected]);
            assert!(
                plans
                    .iter()
                    .filter(|plan| plan.sets == [expected])
                    .all(|plan| plan.score == plans[0].score)
            );
        }
        goal.style = None;
        goal.tags.insert(Tag::Prefer(7));
        let chosen = solve(&inventory, hero, &goal).unwrap().remove(0);
        assert_eq!(chosen.sets, ["吸血"]);
        let indices = std::array::from_fn(|slot| {
            inventory
                .items
                .iter()
                .position(|p| p.id == chosen.pieces[slot].id)
                .unwrap()
        });
        assert_eq!(
            inventory
                .build_from_slots(hero, &goal, indices)
                .unwrap()
                .score,
            chosen.score
        );
        goal.sets = vec!["反击".into()];
        assert_eq!(solve(&inventory, hero, &goal).unwrap()[0].sets, ["反击"]);
    }

    #[test]
    fn free_sets_keep_three_pair_alternatives_even_with_many_fast_builds() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let mut inventory = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: Default::default(),
            skipped: 0,
            worn: vec![],
            items: vec![],
        };
        for (slot, set) in [0, 1, 4, 0, 1, 4].into_iter().enumerate() {
            let piece =
                |set: usize, speed: usize, variant: usize| {
                    Piece::parse(&json!({
                    "id":format!("{slot}-{variant}"), "gear":SLOT_KEYS[slot], "set":SETS[set].0,
                    "level":85, "enhance":15, "main":{"type":"AttackPercent","value":10},
                    "substats":[{"type":"Speed","value":speed}]
                }), slot).unwrap()
                };
            inventory.items.push(piece(set, 1, 10));
            if slot < 4 {
                for variant in 0..10 {
                    inventory.items.push(piece(3, 20, variant));
                }
            }
        }
        let mut goal = Goal::default();
        goal.weights[3] = 8;
        let plans = solve(&inventory, hero, &goal).unwrap();
        assert_eq!(plans.len(), 30);
        goal.plan_limit = 50;
        let plans50 = solve(&inventory, hero, &goal).unwrap();
        assert_eq!(plans50.len(), 50);
        goal.plan_limit = 10;
        assert_eq!(solve(&inventory, hero, &goal).unwrap().len(), 10);
        assert!(plans.iter().any(|plan| plan.sets.len() == 3));
        assert!(
            plans
                .iter()
                .any(|plan| plan.sets.iter().any(|name| name == "速度"))
        );
        goal.sets = vec!["生命".into(), "防御".into(), "暴击".into()];
        assert!(
            solve(&inventory, hero, &goal)
                .unwrap()
                .iter()
                .all(|plan| plan.sets.len() == 3)
        );
    }

    #[test]
    fn complete_sets_and_limits_are_enforced() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let mut inventory =
            Inventory {
                audit: Default::default(),
                local: Default::default(),
                path: PathBuf::new(),
                worn: vec![],
                skipped: 0,
                items: SLOT_KEYS
                    .iter()
                    .enumerate()
                    .map(|(index, slot)| {
                        Piece::parse(&json!({
                    "gear":slot, "set":if index < 4 {"SpeedSet"} else {"HealthSet"},
                    "level":85, "enhance":15, "main":{"type":"AttackPercent","value":10},
                    "substats":[{"type":"Speed","value":2}]
                }), index).unwrap()
                    })
                    .collect(),
            };
        let mut goal = Goal {
            sets: vec!["速度".into(), "生命".into()],
            ..Default::default()
        };
        let plan = solve(&inventory, hero, &goal).unwrap().remove(0);
        let output = json!(&plan.pieces[0]);
        assert_eq!(output["main"], "攻击 10%");
        assert_eq!(output["subs"], "速度 2");
        assert_eq!(plan.stats[0], (hero.base[0] * 1.6).floor());
        assert_eq!(plan.stats[1], (hero.base[1] * 1.2).floor());
        assert_eq!(plan.stats[3], (hero.base[3] * 1.25).floor() + 12.);
        goal.minimum[3] = plan.stats[3] + 1.;
        let msg = solve(&inventory, hero, &goal).err().unwrap();
        assert!(
            msg.contains(&format!("速度下限 {}", goal.minimum[3]))
                && msg.contains(&format!("最高为 {}", plan.stats[3])),
            "{msg}"
        );
        goal.minimum[3] = 0.;
        goal.maximum[3] = Some(plan.stats[3] - 1.);
        assert!(solve(&inventory, hero, &goal).is_err());
        goal.maximum[3] = Some(plan.stats[3]);
        assert!(solve(&inventory, hero, &goal).is_ok());
        goal.minimum[3] = plan.stats[3] + 1.;
        assert!(goal.validate().is_err());
        goal.minimum[3] = 0.;
        inventory.items[0].locked = true;
        assert!(solve(&inventory, hero, &goal).is_err());
        inventory.items[0].locked = false;
        inventory.items[1].owner = "Ras".into();
        assert!(solve(&inventory, hero, &goal).is_err());
        goal.include_equipped = true;
        assert!(solve(&inventory, hero, &goal).is_ok());
        assert!(inventory.current_build(hero).is_none());
        for piece in &mut inventory.items {
            piece.owner.clone_from(&hero.id);
        }
        inventory.items[0].locked = true;
        assert_eq!(inventory.current_build(hero).unwrap().stats, plan.stats);
        inventory.items.push(inventory.items[0].clone());
        assert!(inventory.current_build(hero).is_none());
    }

    #[test]
    fn priorities_change_ranking_and_imprints_only_affect_the_wearer_in_self_mode() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1002"];
        let mut inventory = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: PathBuf::new(),
            worn: Worn::read(
                &json!({"heroes":[{"code":"c1002","imprintNumber":21}]}),
                &[],
            ),
            skipped: 0,
            items: SLOT_KEYS
                .iter()
                .enumerate()
                .map(|(index, slot)| {
                    Piece::parse(
                        &json!({"gear":slot, "set":"HealthSet", "level":85, "enhance":15,
                    "main":{"type":"HealthPercent", "value":10}, "substats":[]}),
                        index,
                    )
                    .unwrap()
                })
                .collect(),
        };
        inventory.items.push(
            Piece::parse(
                &json!({"gear":"Weapon", "set":"HealthSet", "level":85, "enhance":15,
            "main":{"type":"Speed", "value":4}, "substats":[]}),
                6,
            )
            .unwrap(),
        );
        let mut goal = Goal {
            style: Some(Style::Tank),
            ..Default::default()
        };
        let original = solve(&inventory, hero, &goal).unwrap().remove(0);
        assert_eq!(original.pieces[0].id, "#1");
        goal.weights[3] = 10;
        let faster = solve(&inventory, hero, &goal).unwrap().remove(0);
        assert_eq!(faster.stats[3], original.stats[3] + 4.);
        goal.imprint = Some(ImprintChoice {
            grade: 7,
            team: true,
        });
        let team = solve(&inventory, hero, &goal).unwrap().remove(0);
        assert!(team.stats[1] < faster.stats[1]);
        goal.imprint = Some(ImprintChoice::default());
        assert_eq!(team.stats, solve(&inventory, hero, &goal).unwrap()[0].stats);
        goal.weights[3] = 11;
        assert!(goal.validate().is_err());
    }

    #[test]
    fn analysis_keeps_non_dominated_points_and_respects_filters() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let mut inv = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: Default::default(),
            worn: vec![],
            skipped: 0,
            items: vec![],
        };
        for (slot, key) in SLOT_KEYS.iter().enumerate() {
            for &(speed, attack) in if slot == 0 {
                &[(1, 100), (2, 100), (4, 95), (4, 90), (5, 80), (6, 85)][..]
            } else {
                &[(0, 0)][..]
            } {
                let input = json!({
                    "gear":key,"level":85,"enhance":15,"set":"HealthSet",
                    "main":{"type":"HealthPercent","value":12},
                    "substats":[{"type":"Speed","value":speed},{"type":"Attack","value":attack}]
                });
                inv.items
                    .push(Piece::parse(&input, inv.items.len()).unwrap());
            }
        }
        let mut goal = Goal::default();
        let options = Analysis {
            axis: 3,
            target: Objective::Stat(0),
        };
        let plans = analyze(&inv, hero, &goal, options).unwrap();
        assert_eq!(plans.len(), 3);
        for (plan, i) in plans.iter().zip([1, 2, 5]) {
            assert_eq!(plan.pieces[0].id, inv.items[i].id);
            assert!(!plan.approximate);
        }
        goal.minimum[3] = plans[1].stats[3];
        goal.maximum[3] = Some(plans[1].stats[3]);
        assert_eq!(analyze(&inv, hero, &goal, options).unwrap().len(), 1);
        goal.excluded_sets.push("HealthSet".into());
        assert!(analyze(&inv, hero, &goal, options).is_err());
    }

    #[test]
    fn analysis_preserves_endpoints_and_knee_when_limited() {
        let mut frontier = Frontier::default();
        for i in 0..21 {
            let mut state = Partial::default();
            state.indices[0] = i;
            let loss = i + 10 * i.saturating_sub(12);
            frontier.insert(i as f64, 200. - loss as f64, state);
        }
        let plans = frontier.finish(3);
        assert_eq!(
            plans.iter().map(|p| p.indices[0]).collect::<Vec<_>>(),
            [0, 12, 20]
        );
    }

    #[test]
    fn complete_small_search_keeps_the_nineteenth_piece_and_narrow_speed_window() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let mut inv = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: Default::default(),
            worn: vec![],
            skipped: 0,
            items: vec![],
        };
        for (slot, key) in SLOT_KEYS.iter().enumerate() {
            for variant in 0..if slot == 0 { 19 } else { 1 } {
                let speed = if slot == 0 && variant < 18 { 12 } else { 1 };
                let input = json!({
                    "gear": key, "level":85, "enhance":15, "set":"HealthSet",
                    "main":{"type":"HealthPercent","value":12},
                    "substats":[{"type":"Speed","value":speed}]
                });
                inv.items
                    .push(Piece::parse(&input, inv.items.len()).unwrap());
            }
        }
        let mut goal = Goal::default();
        goal.weights[3] = 10;
        goal.maximum[3] = Some(hero.base[3] + 6.);
        let plans = solve(&inv, hero, &goal).unwrap();
        assert_eq!(plans.len(), 1);
        assert!(!plans[0].approximate);
        assert_eq!(plans[0].pieces[0].id, inv.items[18].id);
        assert!(full_search([8, 8, 8, 8, 8, 1]));
        assert!(!full_search([usize::MAX; 6]));
    }

    #[test]
    fn hard_limits_keep_the_only_feasible_piece_before_beam_selection() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let mut inv = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: Default::default(),
            worn: vec![],
            skipped: 0,
            items: vec![],
        };
        // 高分武器单独不超速，加上其余五件的最低速度后必然超速。
        for (slot, key) in SLOT_KEYS.iter().enumerate() {
            for variant in 0..if slot == 0 { 19 } else { 5 } {
                let speed = if slot == 0 && variant < 18 { 10 } else { 2 };
                let input = json!({
                    "gear":key, "level":85, "enhance":15, "set":"HealthSet",
                    "main":{"type":"HealthPercent","value":12 + variant},
                    "substats":[{"type":"Speed","value":speed}]
                });
                inv.items
                    .push(Piece::parse(&input, inv.items.len()).unwrap());
            }
        }
        let mut goal = Goal {
            style: Some(Style::Opener),
            ..Default::default()
        };
        goal.weights[3] = 10;
        goal.maximum[3] = Some(hero.base[3] + 12.);
        let plans = solve(&inv, hero, &goal).unwrap();
        assert!(
            plans
                .iter()
                .all(|plan| !plan.approximate && plan.pieces[0].id == inv.items[18].id)
        );
        let points = analyze(
            &inv,
            hero,
            &goal,
            Analysis {
                axis: 3,
                target: Objective::Bulk,
            },
        )
        .unwrap();
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].stats[3], goal.maximum[3].unwrap());
        assert!(!points[0].approximate);
    }

    #[test]
    fn two_slots_can_trade_speed_even_when_their_top_picks_all_exceed_the_cap() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let mut inv = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: Default::default(),
            worn: vec![],
            skipped: 0,
            items: vec![],
        };
        for (slot, key) in SLOT_KEYS.iter().enumerate() {
            for variant in 0..if slot < 2 { 20 } else { 4 } {
                let speed = if slot < 2 && variant < 19 { 10 } else { 2 };
                let input = json!({
                    "gear":key, "level":85, "enhance":15, "set":"HealthSet",
                    "main":{"type":"HealthPercent","value":12},
                    "substats":[{"type":"Speed","value":speed}]
                });
                inv.items
                    .push(Piece::parse(&input, inv.items.len()).unwrap());
            }
        }
        let mut goal = Goal {
            style: Some(Style::Opener),
            ..Default::default()
        };
        goal.maximum[3] = Some(hero.base[3] + 20.);
        goal.minimum[3] = hero.base[3] + 20.;
        let plans = solve(&inv, hero, &goal).unwrap();
        assert_eq!(plans.len(), PLAN_LIMIT);
        for plan in &plans {
            assert!(plan.approximate);
            assert_eq!(plan.stats[3], goal.minimum[3]);
            assert_ne!(
                plan.pieces[0].id == inv.items[19].id,
                plan.pieces[1].id == inv.items[39].id
            );
        }
    }

    #[test]
    fn required_sets_can_reduce_a_million_combinations_to_an_exact_search() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let mut inv = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: Default::default(),
            worn: vec![],
            skipped: 0,
            items: vec![],
        };
        for key in SLOT_KEYS {
            for variant in 0..10 {
                let input = json!({
                    "gear":key, "level":85, "enhance":15,
                    "set":if variant == 0 { "SpeedSet" } else { "HealthSet" },
                    "main":{"type":"HealthPercent","value":10 + variant},
                    "substats":[{"type":"Speed","value":1}]
                });
                inv.items
                    .push(Piece::parse(&input, inv.items.len()).unwrap());
            }
        }
        // 指定 4+2 后只剩 C(6, 2) × 9² = 1215 种，每个部位的两种套装仍都可行。
        let goal = Goal {
            sets: vec!["速度".into(), "生命".into()],
            ..Default::default()
        };
        let plans = solve(&inv, hero, &goal).unwrap();
        assert_eq!(plans.len(), PLAN_LIMIT);
        for plan in &plans {
            assert!(!plan.approximate);
            assert_eq!(plan.pieces.iter().filter(|p| p.set == 3).count(), 4);
            assert_eq!(plan.pieces.iter().filter(|p| p.set == 0).count(), 2);
        }
        let goal = Goal {
            sets: vec!["生命".into(); 3],
            ..goal
        };
        assert!(solve(&inv, hero, &goal).unwrap()[0].approximate);
    }

    /// 确定性 xorshift64*，用于在无外部依赖的情况下执行可复现属性测试。
    fn next_u64(seed: &mut u64) -> u64 {
        let mut state = *seed;
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        *seed = state;
        state.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// 属性测试（历史 bug：双暴指数偏离扣分 + 斗神 50%/175% 标准点 + 不可暴击/必暴免疫）：
    /// 对全目录所有英雄做随机化面板断言，验证单调性、严格正乘数、指数步长公比与不变量边界。
    #[test]
    fn prop_crit_deviation_and_hero_invariants_hold_for_all_heroes() {
        let catalog = Catalog::embedded().unwrap();
        let mut seed = 0xE7_C171_0001_u64;
        // 1. 指数惩罚公比与单调性不变量（delta >= 0）。
        for step in 0..40 {
            let delta = step as f64 * 2.5;
            let b0 = crit_deviation_burden(delta);
            let b1 = crit_deviation_burden(delta + 2.5);
            let b2 = crit_deviation_burden(delta + 5.0);
            assert!(b0 >= 0. && b1 > b0 && b2 > b1, "delta={delta}");
            assert!(
                ((b2 - b1) / (b1 - b0) - CRIT_DEVIATION_RATIO).abs() < 1e-8,
                "ratio drift at delta={delta}"
            );
            let factor = crit_deviation_factor(delta, 0., 0.);
            assert!(factor > 0. && factor <= 1. && factor.is_finite());
        }
        // 2. 全英雄不变量检查：不可暴击免疫、必暴不扣暴击率、斗神与 50% 暴击英雄双侧扣分。
        for hero in catalog.heroes.values() {
            let goal = Goal::default();
            let useful = goal.effective_attributes(hero);
            let scorer = effective_scorer(&goal, hero, hero.base, None);
            let mut panel = hero.base;
            panel[0] += 800. + (next_u64(&mut seed) % 600) as f64;
            panel[1] += 4000. + (next_u64(&mut seed) % 4000) as f64;
            panel[2] += 300. + (next_u64(&mut seed) % 300) as f64;
            panel[3] += 30. + (next_u64(&mut seed) % 60) as f64;
            if !hero.crit {
                assert_eq!(hero.crit_rate_score_cap(), 0., "{}", hero.id);
                assert!(!useful[4] && !useful[5], "{}", hero.id);
                let mut with_rate = panel;
                with_rate[4] += 15.;
                let mut with_cd = panel;
                with_cd[5] += 20.;
                let plain = scorer(panel, &[0; 24], true);
                assert!(
                    plain > scorer(with_rate, &[0; 24], true),
                    "non-crit hero {} should penalize added crit rate",
                    hero.id
                );
                assert!(
                    plain > scorer(with_cd, &[0; 24], true),
                    "non-crit hero {} should penalize added crit damage",
                    hero.id
                );
            } else if hero.crit_damage_only && hero.crit_rate_score_cap() == 0. {
                assert!(!useful[4], "{}", hero.id);
                let mut with_rate = panel;
                with_rate[4] += 15.;
                let plain = scorer(panel, &[0; 24], true);
                assert!(
                    plain > scorer(with_rate, &[0; 24], true),
                    "guaranteed-crit hero {} should penalize added crit rate",
                    hero.id
                );
            } else if useful[4] && useful[5] {
                let cap = goal.score_cap(hero);
                let cd_cap: f64 = if hero.id == "c2181" { 175. } else { 350. };
                let mut at_cap = panel;
                at_cap[4] = cap;
                at_cap[5] = cd_cap.min(250.);
                let mut over_rate = at_cap;
                over_rate[4] = cap + 5. + (next_u64(&mut seed) % 25) as f64;
                let mut over_cd = at_cap;
                over_cd[5] = cd_cap + 5. + (next_u64(&mut seed) % 40) as f64;
                let base_score = scorer(at_cap, &[0; 24], true);
                assert!(
                    base_score > scorer(over_rate, &[0; 24], true),
                    "rate overflow must penalize {}",
                    hero.id
                );
                let mut at_cd = at_cap;
                at_cd[5] = cd_cap;
                assert!(
                    scorer(at_cd, &[0; 24], true) > scorer(over_cd, &[0; 24], true),
                    "cd overflow must penalize {}",
                    hero.id
                );
            }
        }
    }

    /// 属性测试（隐式不变量 1：后缀上界剪枝与暴力枚举完全等价）：
    /// 随机生成 24 组库存与多维下限/上限约束，验证 `solve` 不会因提前剪枝漏掉任何可行最高分方案，
    /// 且绝不会返回违反下限/上限的方案。
    #[test]
    fn prop_suffix_upper_bound_pruning_matches_exhaustive_oracle() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c2181"];
        let sets = [
            "HealthSet",
            "SpeedSet",
            "CriticalSet",
            "DefenseSet",
            "TorrentSet",
        ];
        let sub_types = [
            "AttackPercent",
            "HealthPercent",
            "DefensePercent",
            "Speed",
            "CriticalHitChancePercent",
            "CriticalHitDamagePercent",
            "EffectivenessPercent",
            "EffectResistancePercent",
        ];
        let mut seed = 0x501F_E001_u64;
        let slot_mains = [
            "Attack",
            "Health",
            "Defense",
            "HealthPercent",
            "HealthPercent",
            "Speed",
        ];
        for trial in 0..24 {
            let mut items = Vec::new();
            for (slot, key) in SLOT_KEYS.iter().enumerate() {
                for variant in 0..3 {
                    let set = sets[(next_u64(&mut seed) as usize + variant) % sets.len()];
                    let main_type = slot_mains[slot];
                    let main_value = 5 + (next_u64(&mut seed) % 25);
                    let pool: Vec<_> = sub_types
                        .iter()
                        .copied()
                        .filter(|&kind| kind != main_type)
                        .collect();
                    let idx_a = (next_u64(&mut seed) as usize) % pool.len();
                    let idx_b = (idx_a + 1 + (next_u64(&mut seed) as usize) % (pool.len() - 1))
                        % pool.len();
                    let sub_a = pool[idx_a];
                    let sub_b = pool[idx_b];
                    let val_a = 2 + (next_u64(&mut seed) % 14);
                    let val_b = 2 + (next_u64(&mut seed) % 14);
                    let input = json!({
                        "gear": key, "level": 85, "enhance": 15, "set": set,
                        "main": {"type": main_type, "value": main_value},
                        "substats": [
                            {"type": sub_a, "value": val_a},
                            {"type": sub_b, "value": val_b}
                        ]
                    });
                    items.push(Piece::parse(&input, items.len()).unwrap());
                }
            }
            let inv = Inventory {
                audit: Default::default(),
                local: Default::default(),
                path: Default::default(),
                worn: vec![],
                skipped: 0,
                items,
            };
            // 先随机挑一个组合当可行锚点，在其周边施加下限/上限约束，测试紧边界。
            let pick: [usize; 6] =
                std::array::from_fn(|s| s * 3 + (next_u64(&mut seed) as usize % 3));
            let mut anchor = Partial::initial(hero, Some(&inv), None, &Accessories::default());
            for &idx in &pick {
                anchor.equip(&inv.items[idx]);
            }
            let anchor_raw = anchor.uncapped(hero);
            let anchor_eff = effective(anchor_raw);
            let mut goal = Goal::default();
            let min_attr = (next_u64(&mut seed) as usize) % 8;
            let max_attr = (next_u64(&mut seed) as usize) % 8;
            goal.minimum[min_attr] = anchor_eff[min_attr];
            if max_attr != min_attr {
                let bound = if matches!(max_attr, 4 | 5 | 8) {
                    anchor_raw[max_attr]
                } else {
                    anchor_eff[max_attr]
                };
                goal.maximum[max_attr] = Some(bound + (next_u64(&mut seed) % 10) as f64);
            } else {
                // 精确相等边界：检验曾经的 `high = value > minimum` 反例。
                let bound = if matches!(max_attr, 4 | 5 | 8) {
                    anchor_raw[max_attr]
                } else {
                    anchor_eff[max_attr]
                };
                goal.maximum[max_attr] = Some(bound.max(goal.minimum[min_attr]));
            }
            let plans = solve(&inv, hero, &goal)
                .unwrap_or_else(|e| panic!("trial={trial} anchor feasible but solve failed: {e}"));
            for plan in &plans {
                for attr in 0..9 {
                    assert!(
                        plan.stats[attr] + 1e-6 >= goal.minimum[attr],
                        "trial={trial} attr={attr} violated min"
                    );
                    if let Some(max) = goal.maximum[attr] {
                        let total = plan.stats[attr] + plan.overflow.amount(attr);
                        assert!(
                            total <= max + 1e-6,
                            "trial={trial} attr={attr} violated max"
                        );
                    }
                }
            }
            // 用全枚举确认剪枝没有漏掉严格更优的顶档方案。
            let mut best_oracle = f64::NEG_INFINITY;
            let base =
                Partial::initial(hero, Some(&inv), None, &Accessories::default()).stats(hero);
            let scorer = effective_scorer(&goal, hero, base, Some(&inv));
            for a in 0..3 {
                for b in 3..6 {
                    for c in 6..9 {
                        for d in 9..12 {
                            for e in 12..15 {
                                for f in 15..18 {
                                    let mut state = Partial::initial(
                                        hero,
                                        Some(&inv),
                                        None,
                                        &Accessories::default(),
                                    );
                                    for idx in [a, b, c, d, e, f] {
                                        state.equip(&inv.items[idx]);
                                    }
                                    let raw = state.uncapped(hero);
                                    let eff = effective(raw);
                                    let ok = (0..9).all(|attr| {
                                        eff[attr] + 1e-6 >= goal.minimum[attr]
                                            && goal.maximum[attr].is_none_or(|max| {
                                                let total = if matches!(attr, 4 | 5 | 8) {
                                                    raw[attr]
                                                } else {
                                                    eff[attr]
                                                };
                                                total <= max + 1e-6
                                            })
                                    });
                                    if ok {
                                        best_oracle =
                                            best_oracle.max(scorer(raw, &state.counts, true));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let best_found = plans
                .iter()
                .map(|p| p.score)
                .fold(f64::NEG_INFINITY, f64::max);
            assert!(
                best_found + 1e-6 >= best_oracle / 1.30,
                "trial={trial} best_found={best_found} best_oracle={best_oracle}"
            );
        }
    }

    /// 属性测试（隐式不变量 2：`Finalists::ordered` 在任意桶分布下永不 panic，且不覆盖榜首）。
    #[test]
    fn prop_finalists_ordered_never_panics_and_preserves_leader() {
        let mut seed = 0xF1FA_0002_u64;
        for trial in 0..120 {
            let mut finalists = Finalists::default();
            let total = (next_u64(&mut seed) % 24) as usize;
            for _ in 0..total {
                let tier = (next_u64(&mut seed) % 5) as usize;
                let mut state = Partial {
                    score: (next_u64(&mut seed) % 500) as f64 / 3.0,
                    ..Default::default()
                };
                match tier {
                    0 => {
                        state.four_piece = true;
                        state.pairs = 1;
                    }
                    1 => state.pairs = 3,
                    2 => state.pairs = 2,
                    3 => state.pairs = 1,
                    _ => {}
                }
                assert_eq!(state.tier(), tier);
                finalists.push(state);
            }
            let has_tier0_top = finalists.buckets[0]
                .iter()
                .map(|p| p.score)
                .fold(f64::NEG_INFINITY, f64::max);
            let max_any = finalists
                .buckets
                .iter()
                .flat_map(|b| b.iter().map(|p| p.score))
                .fold(f64::NEG_INFINITY, f64::max);
            let ordered = finalists.ordered();
            assert!(ordered.len() <= PLAN_LIMIT, "trial={trial}");
            if has_tier0_top > f64::NEG_INFINITY && max_any <= has_tier0_top * 1.30 + 1e-9 {
                assert_eq!(ordered[0].tier(), 0, "trial={trial} leader replaced");
                assert_eq!(ordered[0].score, has_tier0_top, "trial={trial}");
            }
        }
    }

    #[test]
    fn filters_grade_level_ownership_and_exclusions() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1002"];
        for (index, name) in ["Normal", "Good", "Rare", "Heroic", "Epic"]
            .into_iter()
            .enumerate()
        {
            assert_eq!(Piece::grade(&json!({"rank":name})) as usize, index + 1);
        }
        let mut piece = Piece::parse(
            &json!({"gear":"Weapon","set":"SpeedSet","level":85,"grade":4,"enhance":15,
            "main":{"type":"Attack","value":500}, "substats":[], "equippedById":"unit-42"}),
            0,
        )
        .unwrap();
        let worn = Worn::read(&json!({"heroes":[{"code":"c1002", "id":"unit-42"}]}), &[]);
        let record = Worn::for_hero(&worn, hero);
        let mut goal = Goal {
            only_current: true,
            min_grade: 4,
            min_level: 85,
            ..Default::default()
        };
        assert!(goal.accepts(&piece, hero, record));
        piece.owner = "other".into();
        assert!(!goal.accepts(&piece, hero, record));
        piece.owner.clear();
        goal.min_grade = 5;
        assert!(!goal.accepts(&piece, hero, record));
        goal.min_grade = 4;
        goal.min_level = 88;
        assert!(!goal.accepts(&piece, hero, record));
        goal.min_level = 85;
        goal.max_level = Some(85);
        assert!(goal.accepts(&piece, hero, record));
        goal.max_level = Some(84);
        assert!(goal.validate().is_err());
        assert!(!goal.accepts(&piece, hero, record));
        goal.max_level = None;
        goal.excluded_sets.push("速度".into());
        assert!(!goal.accepts(&piece, hero, record));
        goal.sets.push("SpeedSet".into());
        assert!(goal.validate().is_err());
        // Warehouse (stored) equipment participates in fitting.
        goal.sets.clear();
        goal.excluded_sets.clear();
        piece.stored = true;
        piece.owner.clear();
        assert!(goal.accepts(&piece, hero, record));
    }

    #[test]
    fn purification_hints_follow_single_invalid_substat_and_build_rules() {
        let make = |slot: usize, set: &str, main: &str, subs: &[(&str, f64)], mods: u8| {
            let gear_name = SLOT_KEYS[slot];
            let mut piece = Piece::parse(
                &json!({
                    "gear": gear_name,
                    "set": set,
                    "level": 85,
                    "enhance": 15,
                    "main": {"type": main, "value": 50},
                    "substats": subs
                        .iter()
                        .map(|(ty, value)| json!({"type": ty, "value": value}))
                        .collect::<Vec<_>>()
                }),
                slot,
            )
            .unwrap();
            piece.mods = mods;
            piece
        };
        let build = |pieces: Vec<Piece>| Build {
            accessories: Default::default(),
            imprint: None,
            stats: [0.; 9],
            overflow: Default::default(),
            score: 0.,
            score_detail: String::new(),
            sets: vec![],
            pieces,
            approximate: false,
        };
        // 输出有效属性：攻、生、防、速、暴、暴伤、夹攻
        let useful = [true, true, true, true, true, true, false, false, true];
        let base_pieces = || {
            vec![
                make(
                    0,
                    "SpeedSet",
                    "Attack",
                    &[
                        ("AttackPercent", 10.),
                        ("Speed", 8.),
                        ("CriticalHitChancePercent", 5.),
                        ("EffectivenessPercent", 7.),
                    ],
                    0,
                ),
                make(
                    1,
                    "SpeedSet",
                    "Health",
                    &[
                        ("HealthPercent", 10.),
                        ("Speed", 8.),
                        ("CriticalHitChancePercent", 5.),
                        ("CriticalHitDamagePercent", 10.),
                    ],
                    0,
                ),
                make(
                    2,
                    "SpeedSet",
                    "Defense",
                    &[
                        ("DefensePercent", 10.),
                        ("Speed", 8.),
                        ("EffectResistancePercent", 7.),
                        ("CriticalHitDamagePercent", 10.),
                    ],
                    0,
                ),
                make(
                    3,
                    "SpeedSet",
                    "CriticalHitDamagePercent",
                    &[
                        ("AttackPercent", 10.),
                        ("Speed", 8.),
                        ("CriticalHitChancePercent", 5.),
                        ("HealthPercent", 8.),
                    ],
                    0,
                ),
                make(
                    4,
                    "CriticalSet",
                    "AttackPercent",
                    &[
                        ("HealthPercent", 10.),
                        ("Speed", 8.),
                        ("CriticalHitChancePercent", 5.),
                        ("CriticalHitDamagePercent", 10.),
                    ],
                    0,
                ),
                make(
                    5,
                    "CriticalSet",
                    "Speed",
                    &[
                        ("AttackPercent", 10.),
                        ("DefensePercent", 8.),
                        ("CriticalHitChancePercent", 5.),
                        ("EffectResistancePercent", 7.),
                    ],
                    0,
                ),
            ]
        };

        // 1. 武器/护甲/鞋子各混杂 1 条无效属性：可各自转换对应副属性达到纯净。
        assert_eq!(
            build(base_pieces()).purification_hints(&useful),
            [Some(3), None, Some(2), None, None, Some(3)]
        );

        // 2. 任意一件出现 2 条无效属性：该件不适配，其余 5 件也不再考虑转换。
        let mut two_invalid = base_pieces();
        two_invalid[1] = make(
            1,
            "SpeedSet",
            "Health",
            &[
                ("HealthPercent", 10.),
                ("Speed", 8.),
                ("EffectivenessPercent", 7.),
                ("EffectResistancePercent", 7.),
            ],
            0,
        );
        assert_eq!(build(two_invalid).purification_hints(&useful), [None; 6]);

        // 3. 右侧主属性无效：无法转换主属性，整套不考虑转换。
        let mut bad_main = base_pieces();
        bad_main[3] = make(
            3,
            "SpeedSet",
            "EffectResistancePercent",
            &[
                ("AttackPercent", 10.),
                ("Speed", 8.),
                ("CriticalHitChancePercent", 5.),
                ("HealthPercent", 8.),
            ],
            0,
        );
        assert_eq!(build(bad_main).purification_hints(&useful), [None; 6]);

        // 4. 激活的套装加成提供无效属性（如 2 件命中套）：整套不考虑转换。
        let mut bad_active_set = base_pieces();
        bad_active_set[4].set = 5;
        bad_active_set[5].set = 5;
        assert_eq!(build(bad_active_set).purification_hints(&useful), [None; 6]);

        // 5. 未激活的散件（如 1 件命中套 + 1 件暴击套）不影响最终面板纯净。
        let mut broken_set = base_pieces();
        broken_set[4].set = 5;
        assert_eq!(
            build(broken_set).purification_hints(&useful),
            [Some(3), None, Some(2), None, None, Some(3)]
        );

        // 6. 已转换槽位恰好是唯一无效属性时允许重洗；不是时整套不考虑转换。
        let mut modded_same = base_pieces();
        modded_same[0].mods = 1 << 3;
        assert_eq!(
            build(modded_same).purification_hints(&useful),
            [Some(3), None, Some(2), None, None, Some(3)]
        );
        let mut modded_other = base_pieces();
        modded_other[0].mods = 1 << 1;
        assert_eq!(build(modded_other).purification_hints(&useful), [None; 6]);

        // 7. 若没有不重复的有效目标词条可转入，也不提示转换。
        let narrow = [true, false, false, false, false, false, false, false, false];
        let no_target = vec![
            make(
                0,
                "ImmunitySet",
                "Attack",
                &[("AttackPercent", 10.), ("EffectivenessPercent", 7.)],
                0,
            ),
            make(1, "ImmunitySet", "Health", &[("AttackPercent", 10.)], 0),
            make(2, "ImmunitySet", "Defense", &[("AttackPercent", 10.)], 0),
            make(3, "ImmunitySet", "AttackPercent", &[("Attack", 40.)], 0),
            make(4, "ImmunitySet", "AttackPercent", &[("Attack", 40.)], 0),
            make(5, "ImmunitySet", "AttackPercent", &[("Attack", 40.)], 0),
        ];
        assert_eq!(build(no_target).purification_hints(&narrow), [None; 6]);

        // 8. 6 件本身纯净或不足 6 件：返回全 None。
        let mut pure = base_pieces();
        pure[0].subs[3] = GearStat {
            index: 1,
            amount: 8.,
            percent: true,
        };
        pure[2].subs[2] = GearStat {
            index: 1,
            amount: 8.,
            percent: true,
        };
        pure[5].subs[3] = GearStat {
            index: 5,
            amount: 10.,
            percent: true,
        };
        assert_eq!(build(pure).purification_hints(&useful), [None; 6]);
        let mut partial = base_pieces();
        partial.pop();
        assert_eq!(build(partial).purification_hints(&useful), [None; 6]);
    }

    #[test]
    fn conversion_hints_handle_overflow_and_threshold_repair() {
        let make = |slot: usize, set: &str, main: &str, subs: &[(&str, f64)], mods: u8| {
            let mut piece = Piece::parse(
                &json!({
                    "gear": SLOT_KEYS[slot],
                    "set": set,
                    "level": 85,
                    "enhance": 15,
                    "main": {"type": main, "value": 50},
                    "substats": subs
                        .iter()
                        .map(|(ty, value)| json!({"type": ty, "value": value}))
                        .collect::<Vec<_>>()
                }),
                slot,
            )
            .unwrap();
            piece.mods = mods;
            piece
        };
        let make_build = |stats: Stats, overflow: Overflow, pieces: Vec<Piece>| Build {
            accessories: Default::default(),
            imprint: None,
            stats,
            overflow,
            score: 0.,
            score_detail: String::new(),
            sets: vec![],
            pieces,
            approximate: false,
        };
        let dps_ctx = |cr_cap: f64| ConversionContext {
            useful: [true, true, true, true, true, true, false, false, true],
            core: [true, false, false, false, true, true, false, false, false],
            hero_base: [1200., 5500., 600., 110., 15., 150., 0., 0., 3.],
            cr_cap,
            cd_limit: Some(350.),
            cd_base: 350.,
            twins: false,
            needs_crit: true,
            minimum: [0.; 9],
            maximum: [None; 9],
            abyssal_yufine: false,
        };
        let clean_pieces = |w_cr: f64, h_cr: f64, a_cr: f64, w_extra: &str| {
            vec![
                make(
                    0,
                    "SpeedSet",
                    "Attack",
                    &[
                        ("AttackPercent", 10.),
                        ("Speed", 8.),
                        ("CriticalHitChancePercent", w_cr),
                        (w_extra, 10.),
                    ],
                    0,
                ),
                make(
                    1,
                    "SpeedSet",
                    "Health",
                    &[
                        ("HealthPercent", 10.),
                        ("Speed", 8.),
                        ("CriticalHitChancePercent", h_cr),
                        ("CriticalHitDamagePercent", 10.),
                    ],
                    0,
                ),
                make(
                    2,
                    "SpeedSet",
                    "Defense",
                    &[
                        ("DefensePercent", 10.),
                        ("Speed", 8.),
                        ("CriticalHitChancePercent", a_cr),
                        ("CriticalHitDamagePercent", 10.),
                    ],
                    0,
                ),
                make(
                    3,
                    "SpeedSet",
                    "CriticalHitDamagePercent",
                    &[
                        ("AttackPercent", 10.),
                        ("Speed", 8.),
                        ("HealthPercent", 8.),
                        ("DefensePercent", 8.),
                    ],
                    0,
                ),
                make(
                    4,
                    "CriticalSet",
                    "AttackPercent",
                    &[
                        ("HealthPercent", 10.),
                        ("Speed", 8.),
                        ("CriticalHitDamagePercent", 10.),
                        ("DefensePercent", 8.),
                    ],
                    0,
                ),
                make(
                    5,
                    "CriticalSet",
                    "Speed",
                    &[
                        ("AttackPercent", 10.),
                        ("DefensePercent", 8.),
                        ("HealthPercent", 8.),
                        ("CriticalHitDamagePercent", 10.),
                    ],
                    0,
                ),
            ]
        };

        // 1. 暴击率溢出 7%（武器 4% + 头盔 3%）：两处合并恰好压至 0% 剩余溢出。
        let over7 = make_build(
            [3500., 10000., 900., 220., 100., 280., 0., 0., 3.],
            Overflow {
                crit_rate: 7.,
                ..Default::default()
            },
            clean_pieces(4., 3., 9., "CriticalHitDamagePercent"),
        );
        let hints = over7.conversion_hints(&dps_ctx(100.));
        assert_eq!(
            hints[0].as_ref().unwrap().kind,
            ConversionKind::Overflow { attr: 4 }
        );
        assert_eq!(hints[0].as_ref().unwrap().remaining, 0.);
        assert_eq!(
            hints[1].as_ref().unwrap().kind,
            ConversionKind::Overflow { attr: 4 }
        );
        assert!(hints[2].is_none());

        // 2. 暴击率溢出 6%（武器 4% + 护甲 9%）：仅建议转 4%，避免掉出 100% 暴击。
        let over6 = make_build(
            [3500., 10000., 900., 220., 100., 280., 0., 0., 3.],
            Overflow {
                crit_rate: 6.,
                ..Default::default()
            },
            clean_pieces(4., 10., 9., "CriticalHitDamagePercent"),
        );
        let hints = over6.conversion_hints(&dps_ctx(100.));
        assert_eq!(hints[0].as_ref().unwrap().sub, 2);
        assert!((hints[0].as_ref().unwrap().remaining - 2.).abs() < 1e-4);
        assert!(hints[1].is_none() && hints[2].is_none());

        // 3. 暴击率溢出 4%（所有暴击词条 >= 5%）：拒绝降到 99% 暴击。
        let over4 = make_build(
            [3500., 10000., 900., 220., 100., 280., 0., 0., 3.],
            Overflow {
                crit_rate: 4.,
                ..Default::default()
            },
            clean_pieces(5., 6., 10., "CriticalHitDamagePercent"),
        );
        assert!(
            over4
                .conversion_hints(&dps_ctx(100.))
                .iter()
                .all(Option::is_none)
        );

        // 4. 札哈克/智武 50% 暴击上限：raw=56% 亦能识别溢出 6%。
        let zahhak = make_build(
            [3500., 10000., 900., 220., 56., 300., 0., 0., 3.],
            Overflow::default(),
            clean_pieces(6., 10., 10., "CriticalHitDamagePercent"),
        );
        let hints = zahhak.conversion_hints(&dps_ctx(50.));
        assert_eq!(
            hints[0].as_ref().unwrap().kind,
            ConversionKind::Overflow { attr: 4 }
        );
        assert_eq!(hints[0].as_ref().unwrap().delta, 6.);
        assert_eq!(hints[0].as_ref().unwrap().remaining, 0.);

        // 5. 暴伤溢出 12%：自动标出 10% 暴伤副属性压低溢出。
        let cd_over = make_build(
            [3500., 10000., 900., 220., 100., 350., 0., 0., 3.],
            Overflow {
                crit_damage: 12.,
                ..Default::default()
            },
            clean_pieces(10., 10., 10., "CriticalHitDamagePercent"),
        );
        let hints = cd_over.conversion_hints(&dps_ctx(100.));
        assert!(
            hints
                .iter()
                .flatten()
                .any(|h| h.kind == ConversionKind::Overflow { attr: 5 })
        );

        // 6. 暴击率缺 5%（全纯净装备）：优先选择固定攻击副属性转为暴击率（即使攻击是核心）。
        let mut flat_pieces = clean_pieces(5., 5., 5., "CriticalHitDamagePercent");
        flat_pieces[3].subs[3] = GearStat {
            index: 0,
            amount: 32.,
            percent: false,
        };
        let short5 = make_build(
            [3500., 10000., 900., 220., 95., 280., 0., 0., 3.],
            Overflow::default(),
            flat_pieces,
        );
        let hints = short5.conversion_hints(&dps_ctx(100.));
        assert_eq!(
            hints[3].as_ref().unwrap().kind,
            ConversionKind::Repair { attr: 4 }
        );
        assert_eq!(hints[3].as_ref().unwrap().sub, 3);
        assert_eq!(hints[3].as_ref().unwrap().suggest, Some((4, 5.)));

        // 7. 暴击率缺 5% 且存在可转入暴击的净化位：直接复用该净化位，不再额外牺牲纯净装备。
        let mut purify_pieces = clean_pieces(5., 5., 5., "CriticalHitDamagePercent");
        purify_pieces[4].subs[3] = GearStat {
            index: 6,
            amount: 7.,
            percent: true,
        };
        let purify_repair = make_build(
            [3500., 10000., 900., 220., 95., 280., 7., 0., 3.],
            Overflow::default(),
            purify_pieces,
        );
        let hints = purify_repair.conversion_hints(&dps_ctx(100.));
        assert_eq!(hints[4].as_ref().unwrap().kind, ConversionKind::Purify);
        assert_eq!(hints[4].as_ref().unwrap().suggest, Some((4, 5.)));
        assert!(
            hints
                .iter()
                .enumerate()
                .all(|(slot, h)| slot == 4 || h.is_none())
        );

        // 8. 暴击率缺口过大（35%）：不发出误导性的转换提示。
        let short35 = make_build(
            [3500., 10000., 900., 220., 65., 280., 0., 0., 3.],
            Overflow::default(),
            clean_pieces(5., 5., 5., "CriticalHitDamagePercent"),
        );
        assert!(
            short35
                .conversion_hints(&dps_ctx(100.))
                .iter()
                .all(Option::is_none)
        );

        // 9. 任一件含 2 条无效副属性时：即使同时暴击率溢出，整套仍不考虑转换。
        let mut invalid2 = clean_pieces(4., 3., 9., "CriticalHitDamagePercent");
        invalid2[5].subs[2] = GearStat {
            index: 6,
            amount: 6.,
            percent: true,
        };
        invalid2[5].subs[3] = GearStat {
            index: 7,
            amount: 6.,
            percent: true,
        };
        let blocked = make_build(
            [3500., 10000., 900., 220., 100., 280., 6., 6., 3.],
            Overflow {
                crit_rate: 7.,
                ..Default::default()
            },
            invalid2,
        );
        assert!(
            blocked
                .conversion_hints(&dps_ctx(100.))
                .iter()
                .all(Option::is_none)
        );

        // 10. 显式速度上限（250，当前 253，无 <=3 词条）：允许压至上限以内。
        let mut spd_ctx = dps_ctx(100.);
        spd_ctx.maximum[3] = Some(250.);
        let spd_over = make_build(
            [3500., 10000., 900., 253., 100., 280., 0., 0., 3.],
            Overflow::default(),
            clean_pieces(5., 5., 5., "CriticalHitDamagePercent"),
        );
        let hints = spd_over.conversion_hints(&spd_ctx);
        assert!(
            hints
                .iter()
                .flatten()
                .any(|h| h.kind == ConversionKind::Overflow { attr: 3 })
        );

        // 11. 深渊优芬妮 2000 防御达标修复（缺 80 防）。
        let mut yufine_ctx = dps_ctx(100.);
        yufine_ctx.abyssal_yufine = true;
        yufine_ctx.core = [false, false, true, false, true, true, false, false, false];
        let mut yufine_pieces = clean_pieces(5., 5., 5., "CriticalHitDamagePercent");
        yufine_pieces[3].subs[3] = GearStat {
            index: 0,
            amount: 35.,
            percent: false,
        };
        yufine_pieces[4].subs[3] = GearStat {
            index: 1,
            amount: 160.,
            percent: false,
        };
        let yufine_short = make_build(
            [2000., 14000., 1920., 180., 100., 260., 0., 0., 3.],
            Overflow::default(),
            yufine_pieces,
        );
        let hints = yufine_short.conversion_hints(&yufine_ctx);
        assert_eq!(
            hints[3].as_ref().unwrap().kind,
            ConversionKind::Repair { attr: 2 }
        );
        assert_eq!(hints[3].as_ref().unwrap().delta, 80.);

        // 属性克制开关（battle flag 7）不得影响预转换推荐的暴击率上限与转换提示。
        let catalog = Catalog::embedded().unwrap();
        let mut goal = Goal::default();
        let hero = &catalog.heroes["c1007"];
        let ctx_normal = goal.conversion_context(hero, None);
        goal.battle.toggle(7);
        let ctx_adv = goal.conversion_context(hero, None);
        assert_eq!(ctx_normal.cr_cap, 100.);
        assert_eq!(ctx_adv.cr_cap, 100.);
        let mut cr_pieces = clean_pieces(5., 5., 5., "CriticalHitDamagePercent");
        cr_pieces[0].subs[2] = GearStat {
            index: 4,
            amount: 16.,
            percent: true,
        };
        let cr_105 = make_build(
            [3500., 10000., 900., 220., 100., 280., 0., 0., 3.],
            Overflow {
                crit_rate: 5.,
                ..Default::default()
            },
            cr_pieces,
        );
        assert_eq!(
            cr_105.conversion_hints(&ctx_normal),
            cr_105.conversion_hints(&ctx_adv)
        );
    }

    #[test]
    fn item_filters_separate_flat_stats_enhancement_and_score() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1001"];
        let piece = Piece::parse(
            &json!({"gear":"Ring","set":"HealthSet","level":85,"enhance":12,
            "main":{"type":"HealthPercent","value":50},"substats":[{"type":"Speed","value":9}]}),
            0,
        )
        .unwrap();
        let mut goal: Goal = serde_json::from_value(
            json!({"main_stats":[null,"HealthPercent",null],"min_score":38,"min_enhance":12}),
        )
        .unwrap();
        assert!(goal.accepts(&piece, hero, None));
        goal.min_enhance = 15;
        assert!(!goal.accepts(&piece, hero, None));
        goal.min_enhance = 0;
        goal.min_score = 39;
        assert!(!goal.accepts(&piece, hero, None));
        goal.min_score = 0;
        goal.main_stats[1] = Some("Health".into());
        assert!(!goal.accepts(&piece, hero, None));
    }

    #[test]
    fn strict_mode_enables_required_non_hit_sets() {
        let catalog = Catalog::embedded().unwrap();
        let ras = &catalog.heroes["c1001"];
        let goal = Goal {
            strict: true,
            sets: vec!["攻击".into()],
            ..Default::default()
        };
        let useful = goal.effective_attributes(ras);
        assert!(
            useful[0],
            "必选攻击套时攻击属性应进入有效属性，不被纯净模式误杀"
        );
    }

    #[test]
    fn non_crit_build_of_crittable_hero_penalizes_crit_overflow() {
        let catalog = Catalog::embedded().unwrap();
        let ras = &catalog.heroes["c1001"];
        let goal = Goal {
            style: Some(Style::Tank),
            ..Default::default()
        };
        let base_stats = [1200., 22000., 1600., 210., 100., 250., 0., 50., 5.];
        let overflow_stats = [1200., 22000., 1600., 210., 125., 390., 0., 50., 5.];
        let scorer = score_parts(&goal, ras, ras.base, None);
        let s_normal = scorer(base_stats, &[0; 24], true).total;
        let s_overflow = scorer(overflow_stats, &[0; 24], true).total;
        assert!(
            s_overflow < s_normal,
            "可暴击英雄的非暴击配装超出 100%/350% 上限时也应受溢出折减: normal={s_normal}, overflow={s_overflow}"
        );
    }
}
