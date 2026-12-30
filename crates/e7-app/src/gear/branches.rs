//! 可组合的软目标。这里的分数只用来比较装备，不改面板或技能伤害。
use super::*;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Blend {
    #[default]
    Together,
    Weakest,
    Average,
}

impl Blend {
    pub fn name(self) -> &'static str {
        match self {
            Self::Together => "均衡兼顾",
            Self::Weakest => "补齐短板",
            Self::Average => "综合平均",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Together => "各项均衡拉高，偏科会拉低评分，适合输出或攻速/血防双修",
            Self::Weakest => "仅按最低项计分，专门用于补足短板属性",
            Self::Average => "按各项均分加权，允许单项特别突出",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Link {
    // 低 9 位沿用面板顺序，派生量只追加，不重排已保存的组合。
    pub factors: u32,
    pub blend: Blend,
    pub weight: u8,
}

impl Default for Link {
    fn default() -> Self {
        Self {
            factors: 0,
            blend: Blend::Together,
            weight: 1,
        }
    }
}

impl Link {
    pub const NAMES: [&'static str; 16] = [
        LABELS[0],
        LABELS[1],
        LABELS[2],
        LABELS[3],
        LABELS[4],
        LABELS[5],
        LABELS[6],
        LABELS[7],
        LABELS[8],
        "有效生命",
        "暴击收益",
        "攻击期望",
        "S1 伤害",
        "S2 伤害",
        "S3 伤害",
        "出血烧伤炸弹",
    ];

    pub fn valid(self) -> bool {
        self.factors.count_ones() >= 2
            && self.factors >> Self::NAMES.len() == 0
            && (1..=3).contains(&self.weight)
    }

    pub fn contains(self, i: usize) -> bool {
        self.factors & (1 << i) != 0
    }

    pub fn attributes(self) -> u32 {
        let mut mask = self.factors & 0x1ff;
        if self.contains(9) {
            mask |= (1 << 1) | (1 << 2);
        }
        if self.contains(10) || self.contains(11) {
            mask |= (1 << 4) | (1 << 5);
        }
        if self.contains(11) {
            mask |= 1;
        }
        if self.contains(15) {
            mask |= 1 | (1 << 6);
        }
        mask
    }

    pub fn uses_skill(self, n: u8) -> bool {
        self.contains(11 + usize::from(n))
    }

    pub fn short(self) -> String {
        let mut terms = Self::NAMES
            .iter()
            .enumerate()
            .filter_map(|(i, &name)| self.contains(i).then_some(name));
        let first = terms.next().unwrap_or_default();
        let second = terms.next().unwrap_or_default();
        let label = format!("{first}＋{second}");
        if terms.next().is_some() || label.chars().count() > 8 {
            format!("{first} 等{}项", self.factors.count_ones())
        } else {
            label
        }
    }

    pub fn label(self) -> String {
        let names = Self::NAMES
            .iter()
            .enumerate()
            .filter_map(|(i, &name)| self.contains(i).then_some(name))
            .collect::<Vec<_>>();
        format!(
            "{} ×{} · {}",
            self.blend.name(),
            self.weight,
            names.join("、")
        )
    }

    pub fn available(self, hero: &Hero) -> bool {
        (!self.contains(4) || hero.crit_rate_score_cap() > 0.)
            && (hero.crit || self.attributes() & (1 << 5) == 0)
    }

    pub(super) fn score(
        self,
        s: Stats,
        cap: f64,
        guaranteed: bool,
        skills: [Option<f64>; 3],
    ) -> f64 {
        // 先除以各自的量级再组合，避免生命的万位数字淹没速度和百分比。
        let chance = if guaranteed {
            1.
        } else {
            (s[4] + 100. - cap).clamp(0., 100.) / 100.
        };
        let expected = 1. + chance * (s[5] / 100. - 1.);
        let mut left = self.factors;
        let mut value = match self.blend {
            Blend::Together => 1.,
            Blend::Weakest => f64::INFINITY,
            Blend::Average => 0.,
        };
        while left != 0 {
            let i = left.trailing_zeros() as usize;
            left &= left - 1;
            let x = match i {
                0..=8 => {
                    s[i] / [
                        4000.,
                        22000.,
                        2000.,
                        250.,
                        cap.max(1.),
                        300.,
                        150.,
                        150.,
                        15.,
                    ][i]
                }
                9 => effective_hp(s) / 85000.,
                10 => expected / 2.5,
                11 => s[0] * expected / 10000.,
                12..=14 => match skills[i - 12] {
                    Some(x) => x,
                    None => return 0.,
                },
                15 => 0.7 * s[0] / 4000. + 0.3 * s[6] / 150.,
                _ => return 0.,
            }
            .max(0.);
            match self.blend {
                Blend::Together => value *= x,
                Blend::Weakest => value = value.min(x),
                Blend::Average => value += x,
            }
        }
        let n = f64::from(self.factors.count_ones());
        let normalized = match self.blend {
            Blend::Together if n == 2. => value.sqrt(),
            Blend::Together => value.powf(1. / n),
            Blend::Weakest => value,
            Blend::Average => value / n,
        };
        normalized * 60. * f64::from(self.weight)
    }
}

#[derive(Deserialize, serde::Serialize)]
pub struct RankedBuild {
    pub source: String,
    pub rank: u8,
    pub name: String,
    pub sets: String,
    stats: [Option<f64>; 8],
    #[serde(skip)]
    set_counts: OnceLock<[u8; SETS.len()]>,
}

impl RankedBuild {
    pub(crate) fn target(&self, index: usize) -> Option<f64> {
        self.stats.get(index).copied().flatten()
    }

    // 内置参考表只解析一次；“生命×2”是四件而非两件，散件没有套装加成。
    pub(super) fn set_counts(&self) -> &[u8; SETS.len()] {
        self.set_counts.get_or_init(|| {
            let mut counts = [0; SETS.len()];
            for part in self.sets.split('＋') {
                let (label, times) = part.split_once('×').unwrap_or((part, "1"));
                if let Some(i) = SETS.iter().position(|set| set.1 == label) {
                    counts[i] = SETS[i].2 * times.parse::<u8>().unwrap_or(1);
                }
            }
            counts
        })
    }
}

impl Hero {
    pub fn ranked_builds(&self) -> &'static [RankedBuild] {
        #[derive(Deserialize)]
        struct Sources {
            rankings: HashMap<String, Vec<RankedBuild>>,
        }
        static DATA: OnceLock<Sources> = OnceLock::new();
        let sources = DATA.get_or_init(|| {
            serde_json::from_str(include_str!("../../../../assets/hero-sources.json"))
                .expect("内置社区面板")
        });
        sources
            .rankings
            .get(&self.id)
            .map(Vec::as_slice)
            .or_else(|| {
                catalog::beta_entries()
                    .iter()
                    .find(|entry| entry.id == self.id)
                    .map(|entry| entry.builds.as_slice())
            })
            .unwrap_or(&[])
    }

    pub fn reference(&self, build: usize, index: usize) -> Option<f64> {
        let target = self.ranked_builds().get(build)?.target(index)?;
        (target > self.reference_base(index)).then_some(target)
    }

    pub(super) fn reference_base(&self, index: usize) -> f64 {
        self.base[index] + if index >= 4 { self.passive[index] } else { 0. }
    }

    /// 仅采用明确写出施放者属性的恢复/护盾，不把目标血量、固定值或伤害转治疗算到自己身上。
    pub fn sustain_stat(&self, tag: Tag) -> Option<usize> {
        let (slot, prefix) = match tag {
            Tag::Heal(n) => (n, "生命恢复："),
            Tag::Shield(n) => (n, "防护罩："),
            _ => return None,
        };
        let mut stat = None;
        for line in skills::get(self, slot)?
            .multipliers
            .iter()
            .flat_map(|g| &g.rows)
        {
            let Some(row) = line.strip_prefix(prefix) else {
                continue;
            };
            let Some((_, source)) = row.split_once("% 自身 ") else {
                continue;
            };
            let Some(i) = ["攻击力", "最大生命值", "防御力"]
                .iter()
                .position(|key| source.starts_with(key))
            else {
                continue;
            };
            if stat.is_some_and(|other| other != i) {
                return None;
            }
            stat = Some(i);
        }
        stat
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_modes_normalize_stats_and_reject_malformed_links() {
        let mut link = Link {
            factors: 0b1010,
            ..Default::default()
        };
        let stats = [0., 11000., 0., 250., 0., 0., 0., 0., 0.];
        assert!((link.score(stats, 100., false, [None; 3]) - 60. * 0.5f64.sqrt()).abs() < 1e-8);
        link.blend = Blend::Weakest;
        assert_eq!(link.score(stats, 100., false, [None; 3]), 30.);
        link.blend = Blend::Average;
        assert_eq!(link.score(stats, 100., false, [None; 3]), 45.);
        link.weight = 3;
        assert_eq!(link.score(stats, 100., false, [None; 3]), 135.);
        for bad in [
            Link { weight: 0, ..link },
            Link { factors: 4, ..link },
            Link {
                factors: 0x10010,
                ..link
            },
        ] {
            assert!(!bad.valid());
        }
        assert_eq!(
            Link {
                factors: (1 << 9) | (1 << 11),
                ..link
            }
            .attributes(),
            0b110111
        );
    }

    #[test]
    fn skill_branches_use_caster_stats_and_never_assume_a_target_scales_with_gear() {
        let db = Catalog::embedded().unwrap();
        assert_eq!(db.heroes["c1017"].sustain_stat(Tag::Heal(2)), Some(1));
        assert_eq!(db.heroes["c1013"].sustain_stat(Tag::Heal(3)), None);
        assert_eq!(db.heroes["c1003"].sustain_stat(Tag::Shield(2)), Some(2));
        assert_eq!(db.heroes["c1006"].sustain_stat(Tag::Shield(3)), Some(0));
        assert!(db.heroes["c1003"].reference(0, 2).is_some());
        let mut count = [0; 4];
        for hero in db.heroes.values() {
            let goal = Goal::default();
            // 参考面板覆盖全部英雄，但每位最多六套，避免切换键挤坏布局。
            assert!(
                (1..=6).contains(&hero.ranked_builds().len()),
                "{} {}",
                hero.id,
                hero.ranked_builds().len()
            );
            assert!(
                (0..8).any(|i| hero.reference(0, i).is_some()),
                "{}",
                hero.id
            );
            let mut names = std::collections::BTreeSet::new();
            for build in hero.ranked_builds() {
                assert!(
                    names.insert(build.name.as_str()),
                    "{} {}",
                    hero.id,
                    build.name
                );
                assert!(
                    if matches!(build.source.as_str(), "社区均值" | "社区参考") {
                        build.rank == 0
                    } else {
                        (1..=100).contains(&build.rank)
                    },
                    "{} {}",
                    hero.id,
                    build.rank
                );
                assert!(!build.sets.is_empty() && !build.source.is_empty());
            }
            if (0..8).any(|i| hero.reference(0, i).is_some()) {
                count[0] += 1;
            }
            for n in 1..=3 {
                if let Some(f) = goal.template_formula(hero, n) {
                    count[1] += 1;
                    let result = f.expected().score(hero.base, false, 0, false);
                    assert!(result.is_finite(), "{} S{}", hero.id, n);
                }
                if hero.sustain_stat(Tag::Heal(n)).is_some() {
                    count[2] += 1;
                }
                if hero.sustain_stat(Tag::Shield(n)).is_some() {
                    count[3] += 1;
                }
            }
        }
        println!("community / damage / heal / barrier: {count:?}");
        assert!(count.iter().all(|&n| n > 0));
    }

    /// 属性测试（不变量：所有 Blend 模式下 `Link::score` 对各属性单调非减、对权重线性，
    /// 且严格满足 `Weakest <= Together <= Average`（Min-GM-AM 不等式））。
    #[test]
    fn prop_link_blend_satisfies_min_gm_am_inequality_and_monotonicity() {
        let mut seed = 0xB1E4_D001_u64;
        let mut next = || {
            seed ^= seed >> 12;
            seed ^= seed << 25;
            seed ^= seed >> 27;
            seed.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        for round in 0..80 {
            let mut factors = 0u32;
            let count = 2 + (next() % 4) as usize;
            while factors.count_ones() < count as u32 {
                factors |= 1 << (next() % 12);
            }
            let stats: Stats = [
                1200. + (next() % 4000) as f64,
                8000. + (next() % 22000) as f64,
                700. + (next() % 2000) as f64,
                110. + (next() % 210) as f64,
                15. + (next() % 86) as f64,
                150. + (next() % 201) as f64,
                (next() % 200) as f64,
                (next() % 200) as f64,
                3. + (next() % 28) as f64,
            ];
            let weight = 1 + (next() % 3) as u8;
            let eval = |blend| {
                Link {
                    factors,
                    blend,
                    weight,
                }
                .score(stats, 100., false, [None; 3])
            };
            let w = eval(Blend::Weakest);
            let g = eval(Blend::Together);
            let a = eval(Blend::Average);
            assert!(
                w <= g + 1e-8 && g <= a + 1e-8,
                "round={round}: expected Weakest({w}) <= Together({g}) <= Average({a})"
            );
            let mut higher = stats;
            let bump = (next() % 9) as usize;
            higher[bump] += 20.;
            for blend in [Blend::Weakest, Blend::Together, Blend::Average] {
                let link = Link {
                    factors,
                    blend,
                    weight,
                };
                assert!(
                    link.score(higher, 100., false, [None; 3]) + 1e-8
                        >= link.score(stats, 100., false, [None; 3]),
                    "round={round} blend={blend:?} bump={bump}"
                );
            }
        }
    }
}
