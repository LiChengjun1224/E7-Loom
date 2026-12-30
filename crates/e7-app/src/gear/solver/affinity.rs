//! 只评估这一件装备。每种参考配装独立评分，不能拼出既抢一速又堆极限抗性的虚构面板。
use super::*;

/// 最高契合度低于该阈值（或全图鉴无可用英雄）时，标记为「未来可期」。
pub(crate) const FUTURE_THRESHOLD: f64 = 75.0;

pub(crate) struct Affinity<'a> {
    pub hero: &'a Hero,
    pub percent: f64,
    pub useful: [bool; 9],
    pub core: [bool; 9],
    pub set_fit: &'static str,
    pub build: Option<&'static RankedBuild>,
    pub effective_points: f64,
    score: f64,
}

/// 将固定攻、防、生命转为该英雄的等效百分比，其余属性保留面板单位。
fn contribution(stat: &GearStat, hero: &Hero) -> f64 {
    if stat.index < 3 && !stat.percent {
        100. * stat.amount / hero.base[stat.index].max(1.)
    } else {
        stat.amount
    }
}

/// 一条属性的需求强度。先倒推装备需要提供的量，再对超出参考需求的部分降权。
/// 参考配装存在但未列出某次要属性时，说明该流派不重点投入该项，权重应明显低于有明确目标的属性。
fn demand(hero: &Hero, build: Option<&RankedBuild>, i: usize, supplied: f64, core: bool) -> f64 {
    let growth = hero.growth[i].clamp(0., 0.5);
    let Some(build) = build else {
        return (if core { 0.90 } else { 0.72 } + 0.10 * growth).min(1.);
    };
    let Some(target) = build.target(i) else {
        return (if core { 0.84 } else { 0.42 } + 0.12 * growth).min(1.);
    };
    // 已成套的收益和左三件固定主属性不能再次算作候选词条需求。
    let bonus = Partial::set_gain(i, |set| build.set_counts()[set]);
    let gap = match i {
        0..=3 => {
            let raw = target / (1. + hero.passive[i] / 100.).max(0.01) - hero.base[i];
            if i == 3 {
                raw - (hero.base[i] * bonus / 100.).floor()
            } else {
                let fixed = capture::reforge_main_target(ATTRS[i]).unwrap_or_default();
                (raw - fixed) * 100. / hero.base[i].max(1.) - bonus
            }
        }
        _ => target - hero.reference_base(i) - bonus,
    }
    .max(0.);
    // 高投入档按常见毕业面板标定，暴击型英雄按技能所需的面板上限收口。
    let high = match i {
        4 => (hero.crit_rate_score_cap() - hero.reference_base(i)).max(1.),
        _ => [150., 155., 105., 100., 85., 160., 115., 125.][i],
    };
    let pressure = (gap / high).min(1.);
    let priority = if core {
        0.74 + 0.26 * pressure
    } else {
        0.54 + 0.46 * pressure
    };
    let covered = (gap / supplied.max(0.01)).min(1.);
    (priority + 0.10 * growth).min(1.) * (0.20 + 0.80 * covered)
}

impl Piece {
    pub fn can_recommend(&self) -> bool {
        self.enhance == 15 && self.owner.is_empty()
    }

    pub(crate) fn is_future_potential(ranked: &[Affinity<'_>]) -> bool {
        ranked
            .first()
            .is_none_or(|top| top.percent < FUTURE_THRESHOLD)
    }

    pub(crate) fn recommended_heroes<'a>(&self, catalog: &'a Catalog) -> Vec<Affinity<'a>> {
        if !self.can_recommend() || self.subs.is_empty() {
            return Vec::new();
        }
        let goal = Goal::default();
        let mut ranked: Vec<_> = catalog
            .heroes
            .values()
            .filter_map(|hero| self.affinity(hero, &goal))
            .collect();
        // 保留原始精度排序，完全相同则维持图鉴 ID 顺序，百分比不随候选池变化。
        ranked.sort_by(|a, b| b.score.total_cmp(&a.score));
        ranked.truncate(15);
        ranked
    }

    fn affinity<'a>(&self, hero: &'a Hero, goal: &Goal) -> Option<Affinity<'a>> {
        if hero.beta || (battle::stars(hero) == 3 && specialty::info(&hero.id).is_none()) {
            return None;
        }
        let mut useful = goal.effective_attributes(hero);
        let core = goal.core_attributes(hero);
        let key = SETS[self.set].0;
        let mut supplied = [0.; 8];
        for stat in self
            .subs
            .iter()
            .chain((self.slot >= 3).then_some(&self.main))
        {
            supplied[stat.index] += contribution(stat, hero);
        }
        let mut usable = [1.; 8];
        let cd_cap = goal
            .crit_damage_limit(hero, &useful, false, hero.base[3])
            .unwrap_or(0.);
        for (i, cap) in [(4, goal.score_cap(hero)), (5, cd_cap)] {
            let room = (cap - hero.reference_base(i)).max(0.);
            useful[i] &= room > 0.;
            if supplied[i] > room {
                usable[i] = room / supplied[i];
            }
        }
        if (self.slot >= 3 && !useful[self.main.index])
            || goal.inactive_set(hero, self.set, &useful)
            || Goal::set_attribute(self.set).is_some_and(|i| !useful[i])
            || hero.avoid_sets.iter().any(|s| s == key)
        {
            return None;
        }

        let mut total = 0.;
        let mut points = [0.; 8];
        for stat in &self.subs {
            let i = stat.index;
            let value = substat_score(stat.key(), stat.amount);
            total += value;
            if useful[i] {
                let gain = if i < 3 {
                    contribution(stat, hero).min(value)
                } else {
                    value
                };
                points[i] += gain * usable[i];
            }
        }
        let effective_points = points.iter().sum::<f64>();
        if total <= 0. || effective_points <= 0. {
            return None;
        }

        let builds = hero.ranked_builds();
        let matches = builds
            .iter()
            .filter(|b| b.set_counts()[self.set] > 0)
            .count();
        let preferred = hero.gear_sets.iter().any(|s| s == key);
        let evaluate = |build: Option<&'static RankedBuild>| {
            let (set_fit, set_factor) = if build.is_some_and(|b| b.set_counts()[self.set] > 0) {
                let share = matches as f64 / builds.len() as f64;
                ("常用", 0.985 + 0.015 * share)
            } else if preferred || matches > 0 {
                ("可用", 0.86)
            } else {
                ("散件", 0.62)
            };
            let priority = |i: usize| demand(hero, build, i, supplied[i], core[i]);
            let earned: f64 = points
                .iter()
                .enumerate()
                .filter(|(_, v)| **v > 0.)
                .map(|(i, value)| value * priority(i))
                .sum();
            // 契合度以有效词条纯度为骨架，叠加温和的需求贴合度；
            // 普通 85/90 满强化（~54 副分）不无脑给 100%，只有极品高分（总副分 >= 78）且全对口才触顶 100%。
            let purity = effective_points / total;
            let focus = earned / effective_points;
            let quality = if total <= 54. {
                0.55 + 0.36 * (total / 54.)
            } else {
                0.91 + 0.09 * ((total - 54.) / 24.).min(1.)
            };
            let sub = purity * (0.13 + 0.90 * focus) * quality;
            let score = if self.slot < 3 {
                sub
            } else {
                let i = self.main.index;
                let full = capture::reforge_main_target(ATTRS[if i < 3 { i + 8 } else { i }])
                    .unwrap_or(65.);
                let strength = (contribution(&self.main, hero) / full).min(1.);
                let main = strength * (0.34 + 0.68 * priority(i)) * usable[i];
                0.76 * sub + 0.24 * main
            } * set_factor
                * 100.;
            Affinity {
                hero,
                percent: (score * 10.).round().clamp(0., 1000.) / 10.,
                score,
                useful,
                core,
                effective_points,
                build,
                set_fit,
            }
        };
        builds
            .iter()
            .map(|build| evaluate(Some(build)))
            .max_by(|a, b| a.score.total_cmp(&b.score))
            .or_else(|| Some(evaluate(None)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boots() -> Piece {
        Piece::parse(&json!({
            "gear":"Boots", "set":"SpeedSet", "level":90, "enhance":15,
            "main":{"type":"Speed","value":45}, "substats":[
                {"type":"HealthPercent","value":24}, {"type":"DefensePercent","value":16},
                {"type":"EffectivenessPercent","value":15}, {"type":"EffectResistancePercent","value":8}]
        }), 0).unwrap()
    }

    #[test]
    fn affinity_uses_real_rolls_and_rejects_unusable_gear() {
        let catalog = Catalog::embedded().unwrap();
        let goal = Goal::default();
        let ras = &catalog.heroes["c5001"];
        let mut piece = boots();
        let fit = piece.affinity(ras, &goal).unwrap();
        assert!(fit.useful[6]);
        assert_eq!(fit.set_fit, "常用");
        assert_eq!(fit.effective_points, 63.);
        let ranked = piece.recommended_heroes(&catalog);
        assert_eq!(ranked.len(), 15);
        assert!(ranked.windows(2).all(|pair| pair[0].score >= pair[1].score));
        let scores: Vec<_> = ranked.iter().map(|r| r.percent).collect();
        println!("+15 速度鞋前 15：{scores:?}");
        assert!(scores.windows(2).filter(|w| w[0] != w[1]).count() >= 8);
        piece.subs[2].index = 5;
        let worse = piece.affinity(ras, &goal).unwrap().percent;
        assert!(worse < fit.percent);
        piece.subs[2].amount += 10.;
        assert!(piece.affinity(ras, &goal).unwrap().percent < worse);
        piece.set = 4;
        assert!(piece.affinity(ras, &goal).is_none());
        piece.set = 3;
        piece.main.index = 0;
        assert!(piece.affinity(ras, &goal).is_none());
        piece.main.index = 3;
        piece.stored = true;
        assert!(!piece.recommended_heroes(&catalog).is_empty());
        piece.enhance = 14;
        assert!(piece.recommended_heroes(&catalog).is_empty());
        piece.enhance = 15;
        piece.owner = "未知佩戴者".into();
        assert!(piece.recommended_heroes(&catalog).is_empty());

        // 夹攻套装备只推荐给与夹攻相关的英雄，不推荐给普通英雄或已满 30% 上限的指挥官萝里娜。
        let unity_weapon = Piece::parse(
            &json!({
                "gear": "Weapon", "set": "UnitySet", "level": 90, "enhance": 15,
                "main": {"type": "Attack", "value": 525},
                "substats": [
                    {"type": "AttackPercent", "value": 16},
                    {"type": "Speed", "value": 10},
                    {"type": "CriticalHitChancePercent", "value": 12},
                    {"type": "CriticalHitDamagePercent", "value": 15}
                ]
            }),
            0,
        )
        .unwrap();
        let unity_heroes = unity_weapon.recommended_heroes(&catalog);
        assert!(!unity_heroes.is_empty());
        assert!(unity_heroes.iter().all(|fit| fit.hero.utility_dual()));
        assert!(unity_heroes.iter().any(|fit| fit.hero.id == "c5009"));
        assert!(!unity_heroes.iter().any(|fit| fit.hero.id == "c2007"));
        assert!(!unity_heroes.iter().any(|fit| fit.hero.id == "c4035"));
    }

    #[test]
    fn set_evidence_and_absolute_strength_change_displayed_score() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c5001"];
        let goal = Goal::default();
        let mut piece = boots();
        let score = |piece: &Piece| piece.affinity(hero, &goal).unwrap().percent;
        let original = score(&piece);
        piece.set = 0;
        assert_eq!(piece.affinity(hero, &goal).unwrap().set_fit, "可用");
        let usable = score(&piece);
        piece.set = 8;
        assert!(original > usable && usable > score(&piece));
        piece = boots();
        for stat in &mut piece.subs {
            stat.amount /= 2.;
        }
        assert!(score(&piece) + 10. < original);
        piece = boots();
        piece.main.amount = 30.;
        assert!(score(&piece) < original);
        assert!(
            catalog.heroes["c1001"]
                .ranked_builds()
                .iter()
                .any(|b| b.sets.contains('×') && b.set_counts()[0] >= 4)
        );
    }

    #[test]
    fn distinct_sets_and_stat_profiles_have_different_leaders() {
        let catalog = Catalog::embedded().unwrap();
        let mut leaders = Vec::new();
        for (set, main, stats) in [
            (
                "DestructionSet",
                ("CriticalHitDamagePercent", 70),
                [
                    ("Speed", 13),
                    ("AttackPercent", 20),
                    ("CriticalHitChancePercent", 10),
                    ("HealthPercent", 7),
                ],
            ),
            (
                "ResistSet",
                ("HealthPercent", 65),
                [
                    ("Speed", 8),
                    ("EffectResistancePercent", 28),
                    ("DefensePercent", 16),
                    ("Health", 340),
                ],
            ),
            (
                "HitSet",
                ("DefensePercent", 65),
                [
                    ("Speed", 15),
                    ("EffectivenessPercent", 22),
                    ("HealthPercent", 12),
                    ("EffectResistancePercent", 7),
                ],
            ),
        ] {
            let piece = Piece::parse(
                &json!({"gear":"Necklace", "set":set,"level":90,"enhance":15,
                "main":{"type":main.0,"value":main.1},
                "substats":stats.map(|(key,v)|json!({"type":key,"value":v}))}),
                0,
            )
            .unwrap();
            let ranked = piece.recommended_heroes(&catalog);
            let scores: Vec<_> = ranked.iter().map(|r| r.percent).collect();
            println!("{set} 前 15：{scores:?}");
            assert!(scores.windows(2).filter(|w| w[0] != w[1]).count() >= 8);
            assert!(
                ranked
                    .iter()
                    .all(|r| r.useful[piece.main.index] && (0.0..=100.0).contains(&r.percent))
            );
            assert!(!leaders.contains(&ranked[0].hero.id));
            leaders.push(ranked[0].hero.id.clone());
        }
    }

    #[test]
    fn reference_and_innate_stats_affect_real_scores_without_overflow() {
        let catalog = Catalog::embedded().unwrap();
        let goal = Goal::default();
        let piece = boots();
        let mut hero = catalog.heroes["c1054"].clone();
        let before = piece.affinity(&hero, &goal).unwrap().percent;
        hero.passive[6] += 100.;
        assert!(piece.affinity(&hero, &goal).unwrap().percent < before);
        let mut attacker = catalog.heroes["c1011"].clone();
        let mut neck = piece.clone();
        neck.slot = 3;
        neck.main.index = 4;
        neck.main.amount = 60.;
        let before = neck.affinity(&attacker, &goal).unwrap().percent;
        attacker.base[4] = 90.;
        assert!(neck.affinity(&attacker, &goal).unwrap().percent < before);
        attacker.base[4] = 100.;
        assert!(neck.affinity(&attacker, &goal).is_none());
        hero.id = "unknown".to_owned();
        assert!(piece.affinity(&hero, &goal).unwrap().build.is_none());
    }

    #[test]
    fn high_purity_reforged_pieces_reach_full_affinity_and_preserve_tiers() {
        let catalog = Catalog::embedded().unwrap();
        let speed_hp = Piece::parse(
            &json!({
                "gear": "Necklace",
                "set": "SpeedSet",
                "level": 90,
                "enhance": 15,
                "main": {"type": "HealthPercent", "value": 65},
                "substats": [
                    {"type": "EffectivenessPercent", "value": 18},
                    {"type": "Speed", "value": 24},
                    {"type": "DefensePercent", "value": 9},
                    {"type": "EffectResistancePercent", "value": 9}
                ]
            }),
            3,
        )
        .unwrap();
        let ranked = speed_hp.recommended_heroes(&catalog);
        let summary: Vec<_> = ranked
            .iter()
            .map(|r| format!("{} {}%", r.hero.name, r.percent))
            .collect();
        println!("24速速度生命项链前 15：{summary:?}");
        assert_eq!(
            ranked[0].percent, 100.0,
            "全有效极品首位应达到 100%：{summary:?}"
        );

        let lifesteal_hp = Piece::parse(
            &json!({
                "gear": "Necklace",
                "set": "LifestealSet",
                "level": 90,
                "enhance": 15,
                "main": {"type": "HealthPercent", "value": 65},
                "substats": [
                    {"type": "Speed", "value": 4, "modified": true},
                    {"type": "DefensePercent", "value": 34},
                    {"type": "AttackPercent", "value": 17},
                    {"type": "EffectResistancePercent", "value": 17}
                ]
            }),
            3,
        )
        .unwrap();
        let ls_ranked = lifesteal_hp.recommended_heroes(&catalog);
        let ls_summary: Vec<_> = ls_ranked
            .iter()
            .map(|r| format!("{} {}%", r.hero.name, r.percent))
            .collect();
        println!("102分吸血生命项链前 15：{ls_summary:?}");
        assert!(
            ls_ranked[0].percent >= 88.0,
            "吸血全有效项链首位偏低：{ls_summary:?}"
        );
        assert!(!Piece::is_future_potential(&ls_ranked));

        // 普通 54 副分全有效装备不能无脑 100%。
        let ordinary_speed_hp = Piece::parse(
            &json!({
                "gear": "Necklace",
                "set": "SpeedSet",
                "level": 90,
                "enhance": 15,
                "main": {"type": "HealthPercent", "value": 65},
                "substats": [
                    {"type": "EffectivenessPercent", "value": 12},
                    {"type": "Speed", "value": 12},
                    {"type": "DefensePercent", "value": 9},
                    {"type": "EffectResistancePercent", "value": 9}
                ]
            }),
            3,
        )
        .unwrap();
        let ord_ranked = ordinary_speed_hp.recommended_heroes(&catalog);
        println!(
            "普通54副分速度生命项链首位：{} {}%",
            ord_ranked[0].hero.name, ord_ranked[0].percent
        );
        assert!(
            ord_ranked[0].percent < 96.0,
            "普通装不应轻易逼近或达到 100%：{}%",
            ord_ranked[0].percent
        );

        // 实在没有高契合角色的冷门/偏门词条组合，应打上「未来可期」标签。
        let future_piece = Piece::parse(
            &json!({
                "gear": "Ring",
                "set": "PenetrationSet",
                "level": 90,
                "enhance": 15,
                "main": {"type": "EffectResistancePercent", "value": 65},
                "substats": [
                    {"type": "EffectivenessPercent", "value": 24},
                    {"type": "DefensePercent", "value": 16},
                    {"type": "HealthPercent", "value": 14},
                    {"type": "Attack", "value": 90}
                ]
            }),
            4,
        )
        .unwrap();
        let future_ranked = future_piece.recommended_heroes(&catalog);
        println!(
            "未来可期测试件推荐数={} 首位={:?}",
            future_ranked.len(),
            future_ranked
                .first()
                .map(|r| (r.hero.name.as_str(), r.percent))
        );
        assert!(Piece::is_future_potential(&future_ranked));

        // 契合度推荐排除非转职三星角色，保留转职三星角色。
        let goal = Goal::default();
        assert!(speed_hp.affinity(&catalog.heroes["c3001"], &goal).is_none());
        assert!(speed_hp.affinity(&catalog.heroes["c4004"], &goal).is_some());
        assert!(
            ranked.iter().all(
                |item| battle::stars(item.hero) > 3 || specialty::info(&item.hero.id).is_some()
            )
        );
    }
}
