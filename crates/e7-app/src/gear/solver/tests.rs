use super::*;

#[test]
fn hero_notes_distinguish_skill_hits_forms_and_battle_effects() {
    let db = Catalog::embedded().unwrap();
    let aria = &db.heroes["c2129"];
    let note = aria.scoring_note().unwrap();
    assert!(note.contains("S3 与体罚命中必暴") && note.contains("普通 S1 按面板暴击率"));
    assert_eq!(aria.skill_crit_chance(1, 42.), 42.);
    assert_eq!(aria.skill_crit_chance(3, 42.), 100.);
    let notos = db.heroes["c2181"].scoring_note().unwrap();
    assert!(
        notos.contains("斗神使自身所有能力值翻倍") && notos.contains("决斗圣域中所有英雄不应用")
    );
    assert!(
        db.heroes["c1179"]
            .scoring_note()
            .unwrap()
            .contains("烧伤与激爆")
    );
    assert!(
        !db.heroes["c1099"]
            .scoring_note()
            .unwrap_or_default()
            .contains("烧伤")
    );
}

#[test]
fn utility_roles_keep_hit_secondary_and_respect_manual_masks() {
    let catalog = Catalog::embedded().unwrap();
    let goal = Goal::default();
    for id in ["c5001", "c5082", "c5175", "c1032", "c1054", "c1156"] {
        let hero = &catalog.heroes[id];
        assert!(goal.effective_attributes(hero)[6], "{id}");
        assert!(!goal.core_attributes(hero)[6], "{id}");
        assert!(hero.position_name().contains("干扰"));
    }
    let mut ras = catalog.heroes["c5001"].clone();
    ras.gear_sets.clear();
    assert!(goal.effective_attributes(&ras)[6]);
    assert!(goal.core_attributes(&ras)[3]);
    assert!(!goal.effective_attributes(&catalog.heroes["c1128"])[6]);
    assert!(
        !Goal {
            useful: Some([false; 9]),
            ..Goal::default()
        }
        .effective_attributes(&ras)[6]
    );
}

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
        "c1037", "c1050", "c1111", "c1015", "c1118", "c1147", "c2006", "c5001", "c5069", "c5082",
        "c5111",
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
            items: SLOT_KEYS
                .iter()
                .enumerate()
                .map(|(slot, key)| {
                    // 破灭与暴击套同时生效，第一件承担待测的尾差。
                    let chance = if slot == 0 {
                        rate - hero.base[4] - 12. - 5. * 14.
                    } else {
                        14.
                    };
                    let crit_damage = if slot == 0 {
                        damage - hero.base[5] - 60. - 5. * 25.
                    } else {
                        25.
                    };
                    let set = if slot < 4 {
                        "DestructionSet"
                    } else {
                        "CriticalSet"
                    };
                    Piece::parse(&json!({
                "id":slot+1, "gear":key, "set":set, "level":90, "enhance":15,
                "main":{"type":"Attack","value":100},
                "substats":[{"type":ATTRS[4],"value":chance}, {"type":ATTRS[5],"value":crit_damage}]
            }),slot).unwrap()
                })
                .collect(),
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
    let table = catalog::inflate(include_bytes!("../../../../../assets/heroes.json.gz")).unwrap();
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
            (low - crit_deviation_factor(1., 0., 0.) * scorer(panel, &[0; 24], false)).abs() < 1e-8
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
        non_crit_scorer(base_panel, &[0; 24], true) > non_crit_scorer(with_rate, &[0; 24], true)
    );
    assert!(non_crit_scorer(base_panel, &[0; 24], true) > non_crit_scorer(with_cd, &[0; 24], true));
    let guaranteed_scorer = effective_scorer(&Goal::default(), guaranteed, guaranteed.base, None);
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
    let mut low_def = hero.base;
    low_def[2] = 1999.;
    let mut ok_def = hero.base;
    ok_def[2] = 2000.;
    assert_eq!(hero.score_multiplier(low_def), 0.95);
    assert_eq!(hero.score_multiplier(ok_def), 1.);

    // 青血演舞萝菲（c5019）：高速核爆定位、25000 生命门槛、50% 暴击率满标、280% 暴伤满标、避开激流套。
    let ravi = &db.heroes["c5019"];
    assert_eq!(ravi.recommended(), Style::Fast);
    assert_eq!(ravi.crit_rate_score_cap(), 50.);
    let default_goal = Goal::default();
    let ravi_useful = default_goal.effective_attributes(ravi);
    let ravi_core = default_goal.core_attributes(ravi);
    assert!(ravi_core[0] && ravi_core[1] && ravi_core[3] && ravi_core[4] && ravi_core[5]);
    assert!(default_goal.inactive_set(ravi, 17, &ravi_useful)); // TorrentSet 避开
    assert!(!default_goal.inactive_set(ravi, 3, &ravi_useful)); // SpeedSet
    assert!(!default_goal.inactive_set(ravi, 13, &ravi_useful)); // PenetrationSet
    assert!(!default_goal.inactive_set(ravi, 7, &ravi_useful)); // LifestealSet
    let mut low_hp = ravi.base;
    low_hp[1] = 24999.;
    let mut ok_hp = ravi.base;
    ok_hp[1] = 25000.;
    assert_eq!(ravi.score_multiplier(low_hp), 0.95);
    assert_eq!(ravi.score_multiplier(ok_hp), 1.);
    for with_cd_buff in [false, true] {
        let mut goal = Goal::default();
        if with_cd_buff {
            goal.battle.toggle(6);
        }
        assert_eq!(ravi.crit_damage_score_cap(goal.battle), 280.);
        let parts = score_parts(&goal, ravi, ravi.base, None);
        let eval = |hp, cr, cd| {
            let mut panel = ravi.base;
            panel[0] = 2800.;
            panel[1] = hp;
            panel[4] = cr;
            panel[5] = cd;
            parts(panel, &[0; 24], true)
        };
        let exact = eval(25000., 50., 280.);
        assert_eq!(exact.threshold, 3.);
        assert!(exact.detail(ravi).contains("生命达到 25000"));
        assert!(!exact.detail(ravi).contains("触发额外回合"));
        assert!(exact.total > eval(24999., 50., 280.).total);
        assert!(
            eval(24999., 50., 280.)
                .detail(ravi)
                .contains("生命不足 25000")
        );
        assert!(exact.total > eval(25000., 48., 280.).total);
        assert!(exact.total > eval(25000., 55., 280.).total);
        assert!(exact.total > eval(25000., 50., 285.).total);
        assert!(eval(25000., 50., 280.).total > eval(25000., 50., 270.).total);
    }
}
#[test]
fn damage_audit_skill_goal_uses_panel_not_preferred_crit_caps() {
    let catalog = Catalog::embedded().unwrap();
    for (id, slot, rate, cd, resist) in [
        ("c2181", 1, 50., 175., false),
        ("c1119", 3, 50., 250., true),
    ] {
        let hero = &catalog.heroes[id];
        let mut goal = Goal::default();
        goal.tags.insert(Tag::Skill(slot));
        goal.battle.crit_resist_up = resist;
        let score = score_parts(&goal, hero, hero.base, None);
        let formula = goal.template_formula(hero, slot).unwrap();
        let mut stats = hero.base;
        stats[4] = rate;
        stats[5] = cd;
        let mut improved = stats;
        improved[4] += 25.;
        improved[5] = if resist { cd } else { 250. };
        assert!(formula.score(improved, false, 0, false) > formula.score(stats, false, 0, false));
        assert!(
            score(improved, &[0; 24], true).target > score(stats, &[0; 24], true).target,
            "{id}"
        );
    }
}

#[test]
fn blue_blood_skill_tag_uses_actual_crit_before_buffs() {
    let catalog = Catalog::embedded().unwrap();
    let hero = &catalog.heroes["c5019"];
    let mut goal = Goal::default();
    goal.tags.insert(Tag::Skill(3));
    goal.battle.self_lost_hp = Some(90);
    let evaluate = score_parts(&goal, hero, hero.base, None);
    let target = |cr, cd| {
        let mut panel = hero.base;
        panel[1] = 25000.;
        panel[4] = cr;
        panel[5] = cd;
        evaluate(panel, &[0; 24], true).target
    };
    assert!(target(80., 280.) > target(50., 280.));
    assert!(target(80., 320.) > target(80., 280.));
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
    let score = |g: &Goal, stats| effective_scorer(g, hero, hero.base, None)(stats, &counts, true);
    let start = score(&goal, raw);
    assert!(start > 0.);
    goal.strict = !goal.strict;
    assert_eq!(score(&goal, raw), start);
    raw[4] += 20.;
    raw[5] += 50.;
    let expected = start * crit_deviation_factor(0., 70., 50.) / crit_deviation_factor(0., 50., 0.);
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
    // 非严格模式允许携带无效套装的高属性单件，以属性分决定顺序。
    let smart = solve(&inventory, hero, &Goal::default()).unwrap();
    assert!(smart.windows(2).all(|w| w[0].score >= w[1].score));
    assert!(
        smart
            .iter()
            .any(|plan| plan.pieces.iter().any(|p| p.set == crit_set))
    );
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
    assert!(!goal.useful.unwrap()[8]);
    let inventory =
        Inventory {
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
fn strict_only_enables_dual_attack_when_hero_or_goal_relates_to_dual() {
    let catalog = Catalog::embedded().unwrap();
    let default_goal = Goal::default();
    let unity_piece = Piece::parse(
        &json!({
            "id": "u0", "gear": "Weapon", "set": "UnitySet", "level": 90, "enhance": 15,
            "main": {"type": "Attack", "value": 525},
            "substats": [
                {"type": "AttackPercent", "value": 16},
                {"type": "Speed", "value": 8},
                {"type": "CriticalHitChancePercent", "value": 12},
                {"type": "CriticalHitDamagePercent", "value": 14}
            ]
        }),
        0,
    )
    .unwrap();

    // 普通英雄默认不纳入夹攻率，纯净模式下过滤夹攻套。
    for id in ["c2007", "c1001", "c1002", "c5001"] {
        let hero = &catalog.heroes[id];
        let useful = default_goal.effective_attributes(hero);
        assert!(!useful[8], "{id} should exclude dual attack by default");
        assert!(default_goal.inactive_set(hero, UNITY_SET, &useful), "{id}");
        let strict_goal = Goal {
            strict: true,
            ..Default::default()
        };
        assert!(!strict_goal.accepts(&unity_piece, hero, None), "{id}");
    }

    // 技能机制、转职符文（未触顶）、自阵夹攻刻印或推荐夹攻套的英雄自动纳入夹攻率。
    for id in [
        "c3032", // 塔拉诺尔禁卫队员（技能 + 推荐夹攻套）
        "c5009", // 暑假夏绿蒂（技能 + 推荐夹攻套）
        "c1097", // 暴击型卡农（S2 强袭架势夹攻率提升）
        "c1178", // 赫卡特（S1 夹攻额外使用终结审判）
        "c4062", // 缪斯黎玛（转职 +2% 夹攻率）
        "c4103", // 自卫队队长格伦（转职 +2% 夹攻率）
        "c1028", // 克莱莉莎（自阵夹攻率）
        "c3024", // 坤特（自阵夹攻率）
    ] {
        let hero = &catalog.heroes[id];
        let useful = default_goal.effective_attributes(hero);
        assert!(useful[8], "{id} should enable dual attack by default");
        assert!(!default_goal.inactive_set(hero, UNITY_SET, &useful), "{id}");
    }

    // c4035 指挥官萝里娜转职自带 +27% 已触顶 30% 上限，穿夹攻套纯溢出，默认不纳入。
    let lorina = &catalog.heroes["c4035"];
    assert_eq!(lorina.base[8], DUAL_CAP);
    assert!(!default_goal.effective_attributes(lorina)[8]);

    // 普通英雄指定/偏好夹攻套或设夹攻目标时，纯净模式自动纳入夹攻率并放行夹攻套。
    let vildred = &catalog.heroes["c2007"];
    for goal in [
        Goal {
            strict: true,
            sets: vec!["UnitySet".into()],
            ..Default::default()
        },
        Goal {
            strict: true,
            tags: [Tag::Prefer(UNITY_SET)].into(),
            ..Default::default()
        },
        Goal {
            strict: true,
            tags: [Tag::Dual].into(),
            ..Default::default()
        },
        Goal {
            strict: true,
            minimum: [0., 0., 0., 0., 0., 0., 0., 0., 11.],
            ..Default::default()
        },
    ] {
        let useful = goal.effective_attributes(vildred);
        assert!(useful[8]);
        assert!(!goal.inactive_set(vildred, UNITY_SET, &useful));
        assert!(goal.accepts(&unity_piece, vildred, None));
    }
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
fn any_attribute_gain_beats_set_tier_and_ties_prefer_complete_sets() {
    let order = |scores: [f64; 5]| {
        let mut finalists = Finalists::default();
        for (score, (four_piece, pairs)) in
            scores
                .into_iter()
                .zip([(true, 1), (false, 3), (true, 0), (false, 1), (false, 0)])
        {
            finalists.push(Partial {
                weighted: score,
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
    assert_eq!(order([100., 100., 100., 100., 100.01]), [4, 0, 1, 2, 3]);
    assert_eq!(order([100., 125., 150., 0., 0.]), [2, 1, 0, 3, 4]);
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
        assert_eq!(
            search::can_finish_sets(&state.counts, &[0; SETS.len()], 0),
            expected <= 1
        );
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
fn free_sets_do_not_displace_faster_builds_with_quota_picks() {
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
        let piece = |set: usize, speed: usize, variant: usize| {
            Piece::parse(
                &json!({
                    "id":format!("{slot}-{variant}"), "gear":SLOT_KEYS[slot], "set":SETS[set].0,
                    "level":85, "enhance":15, "main":{"type":"AttackPercent","value":10},
                    "substats":[{"type":"Speed","value":speed}]
                }),
                slot,
            )
            .unwrap()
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
    assert!(plans.iter().all(|plan| plan.sets.len() != 3));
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
                    &json!({
                        "gear":slot, "set":if index < 4 {"SpeedSet"} else {"HealthSet"},
                        "level":85, "enhance":15, "main":{"type":"AttackPercent","value":10},
                        "substats":[{"type":"Speed","value":2}]
                    }),
                    index,
                )
                .unwrap()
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
    let tank = solve(&inventory, hero, &goal).unwrap().remove(0);
    assert_eq!(tank.stats, original.stats);
    goal.style = None;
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
                let idx_b =
                    (idx_a + 1 + (next_u64(&mut seed) as usize) % (pool.len() - 1)) % pool.len();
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
        let pick: [usize; 6] = std::array::from_fn(|s| s * 3 + (next_u64(&mut seed) as usize % 3));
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
        let base = Partial::initial(hero, Some(&inv), None, &Accessories::default()).stats(hero);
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
                                    best_oracle = best_oracle.max(scorer(raw, &state.counts, true));
                                }
                            }
                        }
                    }
                }
            }
        }
        // 展示分只保留一位小数，榜首应等于穷举最优分的同精度结果。
        let best_found = plans[0].score;
        assert!(
            (best_found - (best_oracle * 10.).round() / 10.).abs() < 1e-6,
            "trial={trial} best_found={best_found} best_oracle={best_oracle}"
        );
    }
}

#[test]
fn bounded_finalists_match_full_sort_even_with_ties() {
    let mut seed = 0xF1FA_0002_u64;
    for trial in 0..120 {
        let mut finalists = Finalists::default();
        let mut all = Vec::new();
        for index in 0..trial * 2 {
            let state = Partial {
                indices: [index; 6],
                speed_priority: (next_u64(&mut seed) % 3) as f64,
                score: (next_u64(&mut seed) % 10) as f64,
                pairs: (next_u64(&mut seed) % 4) as u8,
                preference: (next_u64(&mut seed) % 4) as i16,
                ..Default::default()
            };
            all.push(state);
            finalists.push(state);
        }
        all.sort_unstable_by(search::rank);
        all.truncate(PLAN_LIMIT);
        assert!(
            finalists
                .ordered()
                .iter()
                .map(|p| p.indices)
                .eq(all.iter().map(|p| p.indices))
        );
    }
}

#[test]
fn weighted_gain_uses_roll_units_and_does_not_override_tempo() {
    let catalog = Catalog::embedded().unwrap();
    let hero = &catalog.heroes["c1001"];
    let mut goal = Goal {
        useful: Some([true; 9]),
        ..Default::default()
    };
    goal.tags.insert(Tag::Opener);
    goal.weights[1] = 10;
    goal.weights[3] = 3;
    let base = hero.base;
    let mut quick = base;
    quick[3] += 1.;
    let mut bulky = base;
    bulky[1] += base[1] * 0.08;
    let score = score::score_parts(&goal, hero, base, None);
    let fast = score(quick, &[0; SETS.len()], true);
    let tank = score(bulky, &[0; SETS.len()], true);
    assert!((fast.weighted - 0.75).abs() < 1e-6);
    assert!((tank.weighted - 10.).abs() < 1e-6);
    assert!(fast.target > tank.target);
    goal.tags.clear();
    goal.tags.insert(Tag::Slow);
    let slow = score::score_parts(&goal, hero, base, None);
    assert_eq!(slow(quick, &[0; SETS.len()], true).weighted, 0.);
}

#[test]
fn target_then_fractional_weight_then_sets_then_general_score() {
    let target = PlanRank {
        target: 1.,
        tier: 4,
        ..Default::default()
    };
    let weighted = PlanRank {
        weighted: 0.001,
        tier: 4,
        ..Default::default()
    };
    let full = PlanRank::default();
    let partial = PlanRank {
        score: 100.,
        tier: 2,
        ..Default::default()
    };
    assert!(target.compare(weighted).is_lt());
    assert!(weighted.compare(full).is_lt());
    assert!(full.compare(partial).is_lt());
}

#[test]
fn a_selected_build_goal_beats_automatic_speed_and_excluded_weights() {
    let mut goal = Goal::default();
    let mut mask = [true; 9];
    goal.weights[3] = 10;
    for tag in [Tag::Tank, Tag::Cycling, Tag::Control, Tag::Slow] {
        goal.tags = [tag].into_iter().collect();
        assert!(!goal.speed_first(&mask));
    }
    goal.tags.clear();
    goal.weights[4] = 10;
    mask[4] = false;
    assert!(goal.speed_first(&mask));
    mask[3] = false;
    assert!(!goal.has_active_weights(&mask));
}

#[test]
fn full_sets_can_complete_three_pairs_but_not_six_pieces_of_a_four_set() {
    let mut counts = [0; SETS.len()];
    let mut remaining = [0; SETS.len()];
    counts[0] = 3;
    counts[1] = 1;
    remaining[0] = 1;
    remaining[1] = 1;
    assert!(search::can_finish_sets(&counts, &remaining, 2));
    remaining[1] = 0;
    assert!(!search::can_finish_sets(&counts, &remaining, 2));
    counts.fill(0);
    counts[3] = 6;
    assert!(!search::can_finish_sets(&counts, &remaining, 0));
}

#[test]
fn speed_priority_is_explicit_and_respects_skill_and_stat_choices() {
    let mut goal = Goal::default();
    let mut useful = [true; 9];
    assert!(!goal.speed_first(&useful));
    goal.weights[3] = 10;
    assert!(goal.speed_first(&useful));
    goal.weights[0] = 10;
    assert!(!goal.speed_first(&useful));
    goal.style = Some(Style::Opener);
    assert!(goal.speed_first(&useful));
    goal.damage_skill = Some(3);
    assert!(!goal.speed_first(&useful));
    goal.damage_skill = None;
    useful[3] = false;
    assert!(!goal.speed_first(&useful));
    useful[3] = true;
    goal.tags.insert(Tag::Slow);
    assert!(!goal.speed_first(&useful));
}

#[test]
fn beam_keeps_fast_low_score_pieces_and_accounts_for_pending_speed_sets() {
    let catalog = Catalog::embedded().unwrap();
    let hero = &catalog.heroes["c1001"];
    let mut inv = Inventory {
        audit: Default::default(),
        local: Default::default(),
        path: Default::default(),
        skipped: 0,
        worn: vec![],
        items: vec![],
    };
    for (slot, key) in SLOT_KEYS.iter().enumerate() {
        for variant in 0..26 {
            let (set, speed, health) = match variant {
                0 => (0, 19, 1),
                1 if slot < 4 => (3, 18, 1),
                _ => (0, 17, 40),
            };
            let index = inv.items.len();
            inv.items.push(Piece::parse(&json!({
                "id":format!("beam-{index}"), "gear":key, "set":SETS[set].0,
                "level":90, "enhance":15, "main":{"type":"Attack", "value":500},
                "substats":[{"type":"Speed","value":speed},{"type":"HealthPercent","value":health}]
            }), index).unwrap());
        }
    }
    let mut goal = Goal {
        style: Some(Style::Opener),
        ..Default::default()
    };
    goal.weights[1] = 10;
    let best = solve(&inv, hero, &goal).unwrap().remove(0);
    assert!(best.approximate);
    assert!(best.pieces[..4].iter().all(|p| p.set == 3));
    assert!(best.pieces[4..].iter().all(|p| p.values[3] == 19.));
}

#[test]
fn opener_takes_one_more_speed_over_a_preferred_full_set_unless_required() {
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
    for (index, set) in [3, 3, 3, 3, 0, 0, 1].into_iter().enumerate() {
        let slot = index.min(5);
        inventory.items.push(
            Piece::parse(
                &json!({
                    "id":format!("speed-{index}"), "gear":SLOT_KEYS[slot], "set":SETS[set].0,
                    "level":90, "enhance":15, "main":{"type":"Health", "value":525},
                    "substats":[{"type":"Speed", "value":if index==6 { 17 } else { 16 }}]
                }),
                index,
            )
            .unwrap(),
        );
    }
    let mut goal = Goal::default();
    goal.tags.insert(Tag::Prefer(0));
    goal.tags.insert(Tag::Opener);
    let plans = solve(&inventory, hero, &goal).unwrap();
    assert_eq!(plans[0].stats[3], plans[1].stats[3] + 1.);
    assert_eq!(plans[0].combination(), "成套 4 件");
    assert_eq!(plans[1].combination(), "4+2");
    let batch = crate::gear::roster::solve_single_in_batch(
        &inventory,
        hero,
        &goal,
        &[],
        &Default::default(),
        true,
    )
    .unwrap();
    assert_eq!(batch.stats, plans[0].stats);
    goal.full_sets = true;
    let complete = solve(&inventory, hero, &goal).unwrap();
    assert_eq!(complete.len(), 1);
    assert_eq!(complete[0].combination(), "4+2");
    goal.minimum[3] = plans[0].stats[3];
    assert!(solve(&inventory, hero, &goal).is_err());
    goal.minimum[3] = 0.;
    goal.full_sets = false;
    goal.tags.remove(&Tag::Opener);
    goal.weights[3] = 10;
    assert_eq!(
        solve(&inventory, hero, &goal).unwrap()[0].stats,
        plans[0].stats
    );
    goal.maximum[3] = Some(plans[1].stats[3]);
    assert_eq!(
        solve(&inventory, hero, &goal).unwrap()[0].stats,
        plans[1].stats
    );
    goal.maximum[3] = None;
    goal.sets.push("生命".into());
    assert_eq!(
        solve(&inventory, hero, &goal).unwrap()[0].combination(),
        "4+2"
    );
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
        score_detail: Default::default(),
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
        score_detail: Default::default(),
        sets: vec![],
        pieces,
        approximate: false,
    };
    let dps_ctx = |cr_cap: f64| ConversionContext {
        useful: [true, true, true, true, true, true, false, false, true],
        core: [true, false, false, false, true, true, false, false, false],
        style: Style::Damage,
        scaling: 0,
        slow: false,
        hero_base: [1200., 5500., 600., 110., 15., 150., 0., 0., 3.],
        cr_cap,
        cd_limit: Some(350.),
        cd_base: 350.,
        twins: false,
        needs_crit: true,
        minimum: [0.; 9],
        maximum: [None; 9],
        stat_threshold: None,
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
    yufine_ctx.stat_threshold = Some((2, 2000.));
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
fn conversion_hints_enforce_enhance_and_value_caps_slot_rules_and_targets() {
    let make =
        |slot: usize, level: u16, set: &str, main: &str, subs: &[(&str, f64, Option<u8>)]| {
            let mut piece = Piece::parse(
                &json!({
                    "gear": SLOT_KEYS[slot],
                    "set": set,
                    "level": level,
                    "enhance": 15,
                    "main": {"type": main, "value": 50},
                    "substats": subs
                        .iter()
                        .map(|(ty, value, enh)| {
                            let mut obj = json!({"type": ty, "value": value});
                            if let Some(e) = enh {
                                obj["enhances"] = json!(e);
                            }
                            obj
                        })
                        .collect::<Vec<_>>()
                }),
                slot,
            )
            .unwrap();
            piece.mods = 0;
            piece
        };
    let make_build = |stats: Stats, pieces: Vec<Piece>| Build {
        accessories: Default::default(),
        imprint: None,
        stats,
        overflow: Default::default(),
        score: 0.,
        score_detail: Default::default(),
        sets: vec![],
        pieces,
        approximate: false,
    };
    let resist_ctx = ConversionContext {
        useful: [false, true, true, true, false, false, false, true, true],
        core: [false, true, true, false, false, false, false, true, false],
        style: Style::Resist,
        scaling: 1,
        slow: false,
        hero_base: [900., 6000., 700., 105., 15., 150., 0., 12., 3.],
        cr_cap: 0.,
        cd_limit: None,
        cd_base: 350.,
        twins: false,
        needs_crit: false,
        minimum: [0.; 9],
        maximum: [None; 9],
        stat_threshold: None,
    };
    let base_tank_pieces = || {
        vec![
            make(
                0,
                88,
                "SpeedSet",
                "Attack",
                &[
                    ("HealthPercent", 22., Some(2)),
                    ("Speed", 5., Some(0)),
                    ("EffectResistancePercent", 17., Some(1)),
                    ("EffectivenessPercent", 15., Some(2)),
                ],
            ),
            make(
                1,
                90,
                "SpeedSet",
                "Health",
                &[
                    ("HealthPercent", 26., Some(2)),
                    ("DefensePercent", 18., Some(1)),
                    ("Speed", 10., Some(2)),
                    ("EffectivenessPercent", 8., Some(0)),
                ],
            ),
            make(
                2,
                90,
                "SpeedSet",
                "Defense",
                &[
                    ("EffectivenessPercent", 15., None),
                    ("EffectResistancePercent", 17., Some(1)),
                    ("DefensePercent", 13., Some(1)),
                    ("HealthPercent", 18., Some(1)),
                ],
            ),
            make(
                3,
                88,
                "SpeedSet",
                "HealthPercent",
                &[
                    ("DefensePercent", 9., Some(0)),
                    ("Speed", 5., Some(0)),
                    ("EffectResistancePercent", 26., Some(2)),
                    ("EffectivenessPercent", 14., Some(1)),
                ],
            ),
            make(
                4,
                85,
                "HealthSet",
                "HealthPercent",
                &[
                    ("DefensePercent", 17., Some(1)),
                    ("EffectResistancePercent", 21., Some(2)),
                    ("Speed", 15., Some(3)),
                    ("EffectivenessPercent", 7., Some(0)),
                ],
            ),
            make(
                5,
                88,
                "HealthSet",
                "Speed",
                &[
                    ("HealthPercent", 28., Some(3)),
                    ("DefensePercent", 21., Some(2)),
                    ("EffectResistancePercent", 6., Some(0)),
                    ("EffectivenessPercent", 6., Some(0)),
                ],
            ),
        ]
    };

    // 1. 6 件均满足「强化次数 <= 1 或数值 <= 阈值」：全套提示转换，且遵守部位/重复/核心优先规则。
    let ok = make_build(
        [1500., 22000., 1600., 200., 15., 150., 65., 150., 3.],
        base_tank_pieces(),
    );
    let hints = ok.conversion_hints(&resist_ctx);
    assert!(hints.iter().all(Option::is_some));
    // 武器（slot 0）绝不推荐防御% (10) 或固定防御 (2)；且已有生命%/速度/抗性，合法有效属性只有固定生命(1)。
    let w_targets = &hints[0].as_ref().unwrap().targets;
    assert!(w_targets.iter().all(|t| t.key != 2 && t.key != 10));
    assert_eq!(w_targets[0].key, 1);
    assert!(w_targets[0].core);
    // 戒指（slot 4）主属性生命%、副属性防御%/抗性/速度，百分比已占满，推荐核心固定生命(1)与固定防御(2)（百分比与数值共存）。
    let r_targets = &hints[4].as_ref().unwrap().targets;
    assert_eq!(r_targets[0].key, 1);
    assert_eq!(r_targets[1].key, 2);
    assert_eq!(r_targets[0].range, (158, 203)); // Lv85 unreforged 0次强化上级变换石区间

    // 2. 任一件无效副属性强化次数 > 1 且数值超标（武器命中 21%）：全套 6 件均不提示！
    let mut over_eff = base_tank_pieces();
    over_eff[0].subs[3].amount = 21.;
    over_eff[0].sub_enhances[3] = Some(2);
    let blocked = make_build(
        [1500., 22000., 1600., 200., 15., 150., 71., 150., 3.],
        over_eff,
    );
    assert!(
        blocked
            .conversion_hints(&resist_ctx)
            .iter()
            .all(Option::is_none)
    );

    // 3. 高跳 1 次强化（如 Lv90 命中 19%，enhances == 1）：因强化次数 <= 1 仍生效，且标出亏损等级。
    let mut high_single = base_tank_pieces();
    high_single[1].subs[3].amount = 19.;
    high_single[1].sub_enhances[3] = Some(1);
    let allowed_one_roll = make_build(
        [1500., 22000., 1600., 200., 15., 150., 76., 150., 3.],
        high_single,
    );
    let h_one = allowed_one_roll.conversion_hints(&resist_ctx);
    assert!(h_one[1].is_some());
    assert_eq!(h_one[1].as_ref().unwrap().enhances, Some(1));
    assert_eq!(h_one[1].as_ref().unwrap().loss, ConversionLoss::High);

    // 4. 暴击 12% / 爆伤 14% / 速度 9 在 >=2 次强化时阻断整套；11% / 13% / 8 边界值放行。
    for (stat, pass_val, fail_val) in [
        ("CriticalHitChancePercent", 11., 12.),
        ("CriticalHitDamagePercent", 13., 14.),
        ("Speed", 8., 9.),
    ] {
        let mut p_ok: Vec<Piece> = (0..6)
            .map(|slot| {
                let main = match slot {
                    0 => "Attack",
                    1 => "Health",
                    2 => "Defense",
                    _ => "HealthPercent",
                };
                let subs = if slot < 3 {
                    vec![
                        ("HealthPercent", 15., Some(1)),
                        ("EffectResistancePercent", 15., Some(1)),
                    ]
                } else {
                    vec![
                        ("DefensePercent", 15., Some(1)),
                        ("EffectResistancePercent", 15., Some(1)),
                        ("Health", 200., Some(0)),
                    ]
                };
                make(slot, 88, "HealthSet", main, &subs)
            })
            .collect();
        let mut ctx = resist_ctx.clone();
        ctx.useful = [
            false,
            true,
            true,
            stat != "Speed",
            false,
            false,
            false,
            true,
            true,
        ];
        p_ok[5] = make(
            5,
            88,
            "HealthSet",
            "HealthPercent",
            &[
                ("DefensePercent", 15., Some(1)),
                ("EffectResistancePercent", 15., Some(1)),
                ("Health", 200., Some(0)),
                (stat, pass_val, Some(2)),
            ],
        );
        assert!(
            make_build(
                [1500., 22000., 1600., 150., 15., 150., 0., 150., 3.],
                p_ok.clone()
            )
            .conversion_hints(&ctx)[5]
                .is_some(),
            "boundary {stat}={pass_val} should pass"
        );
        p_ok[5].subs[3].amount = fail_val;
        assert!(
            make_build([1500., 22000., 1600., 150., 15., 150., 0., 150., 3.], p_ok)
                .conversion_hints(&ctx)
                .iter()
                .all(Option::is_none),
            "exceeding {stat}={fail_val} must block entire 6-piece set"
        );
    }

    // 5. 护甲（slot 2）绝不推荐攻击% (8) 或固定攻击 (0)。
    let dps_ctx = ConversionContext {
        useful: [true, false, false, false, false, false, false, false, false],
        core: [true, false, false, false, false, false, false, false, false],
        style: Style::Attack,
        scaling: 0,
        slow: false,
        hero_base: [1200., 5500., 600., 110., 15., 150., 0., 0., 3.],
        cr_cap: 0.,
        cd_limit: None,
        cd_base: 350.,
        twins: false,
        needs_crit: false,
        minimum: [0.; 9],
        maximum: [None; 9],
        stat_threshold: None,
    };
    let mut armor_only_atk = base_tank_pieces();
    armor_only_atk[2] = make(
        2,
        90,
        "ImmunitySet",
        "Defense",
        &[("EffectivenessPercent", 7., Some(0))],
    );
    assert!(
        make_build(
            [3000., 10000., 900., 200., 15., 150., 7., 0., 3.],
            armor_only_atk
        )
        .conversion_hints(&dps_ctx)
        .iter()
        .all(Option::is_none)
    );
}

#[test]
fn assume_reforge_solves_with_reforged_stats_and_keeps_library_plan_unreforged() {
    let catalog = Catalog::embedded().unwrap();
    let hero = &catalog.heroes["c1001"];
    let mut items = Vec::new();
    // 武器 A（Lv85 可重铸，未重铸暴击 10%，重铸后 +3% -> 13%，速度 10 -> 12）
    items.push(json!({
        "gear": "Weapon",
        "ingameId": "w-reforge",
        "set": "SpeedSet",
        "level": 85,
        "grade": 5,
        "enhance": 15,
        "reforgeable": 1,
        "main": {"type": "Attack", "value": 500},
        "substats": [
            {"type": "CriticalHitChancePercent", "value": 10, "rolls": 3},
            {"type": "Speed", "value": 10, "rolls": 3},
            {"type": "AttackPercent", "value": 12, "rolls": 2},
            {"type": "CriticalHitDamagePercent", "value": 6, "rolls": 1}
        ]
    }));
    // 其余 5 件 Lv90 装备
    for (slot, gear, main, subs) in [
        (
            1,
            "Helmet",
            ("Health", 2835.),
            vec![
                ("CriticalHitChancePercent", 15.),
                ("Speed", 10.),
                ("AttackPercent", 15.),
                ("CriticalHitDamagePercent", 15.),
            ],
        ),
        (
            2,
            "Armor",
            ("Defense", 310.),
            vec![
                ("CriticalHitChancePercent", 15.),
                ("Speed", 10.),
                ("HealthPercent", 15.),
                ("CriticalHitDamagePercent", 15.),
            ],
        ),
        (
            3,
            "Necklace",
            ("CriticalHitDamagePercent", 70.),
            vec![
                ("CriticalHitChancePercent", 15.),
                ("Speed", 10.),
                ("AttackPercent", 15.),
                ("HealthPercent", 10.),
            ],
        ),
        (
            4,
            "Ring",
            ("AttackPercent", 65.),
            vec![
                ("CriticalHitChancePercent", 15.),
                ("Speed", 10.),
                ("CriticalHitDamagePercent", 15.),
                ("HealthPercent", 10.),
            ],
        ),
        (
            5,
            "Boots",
            ("Speed", 45.),
            vec![
                ("CriticalHitChancePercent", 12.),
                ("AttackPercent", 15.),
                ("CriticalHitDamagePercent", 15.),
                ("HealthPercent", 10.),
            ],
        ),
    ] {
        items.push(json!({
            "gear": gear,
            "ingameId": format!("p-{slot}"),
            "set": if slot < 4 { "SpeedSet" } else { "CriticalSet" },
            "level": 90,
            "grade": 5,
            "enhance": 15,
            "main": {"type": main.0, "value": main.1},
            "substats": subs.into_iter().map(|(t, v)| json!({"type": t, "value": v})).collect::<Vec<_>>()
        }));
    }
    let doc = json!({"heroes": [{"code": hero.id, "id": "h-1"}], "items": items});
    let bytes = serde_json::to_vec(&doc).unwrap();
    let inventory = Inventory::from_export(Path::new("reforge-test.json"), &bytes, &doc)
        .unwrap()
        .unwrap();
    assert!(inventory.items[0].reforge.is_some());
    assert_eq!(inventory.items[0].sub_enhances[0], Some(2));
    let reforged = inventory.items[0].reforged_preview().unwrap();
    assert_eq!(reforged.level, 90);
    assert_eq!(reforged.main.amount, 525.);
    assert_eq!(reforged.subs[0].amount, 13.);
    assert_eq!(reforged.subs[1].amount, 12.);

    // 关闭重铸模式：暴击未达 100%（重铸前缺 3% -> 97%，触发下限不满足或低分）。
    let goal_raw = Goal {
        assume_reforge: false,
        ..Default::default()
    };
    let raw_build = &solve(&inventory, hero, &goal_raw).unwrap()[0];

    // 开启重铸模式：自动按重铸后 Lv90 数值求解，暴击 +3%、速度 +2、攻击 +25，且保留原 Lv85 Piece。
    let goal_reforge = Goal {
        assume_reforge: true,
        ..Default::default()
    };
    let reforge_build = &solve(&inventory, hero, &goal_reforge).unwrap()[0];
    let request = super::super::roster::Request {
        scope: super::super::roster::Scope::Listed,
        priority: vec![hero.id.clone()],
        goals: [(hero.id.clone(), goal_reforge.clone())].into(),
        respect_goal_flags: true,
        pool_selected: true,
        ..Default::default()
    };
    let report = request.run(&catalog, &inventory).unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert_eq!(report.assigned[0].plan.stats, reforge_build.stats);
    assert_eq!(report.assigned[0].plan.pieces[0].level, 85);
    let mut useful = [true; 9];
    let preview = ReforgePreview::new(&inventory);
    let projected = preview.items(&inventory);
    let pieces = std::array::from_fn(|i| projected[i]);
    let waste = reforge_build.wasted_points(&useful, pieces);
    useful[3] = false;
    assert_eq!(
        reforge_build.wasted_points(&useful, pieces) - waste,
        2. * (12. + 4. * 10.)
    );
    assert_eq!(reforge_build.pieces[0].level, 85);
    assert!(reforge_build.pieces[0].reforge.is_some());
    assert!((reforge_build.stats[3] - raw_build.stats[3] - 2.).abs() < 1e-4);
    assert!(
        reforge_build.stats[4] + reforge_build.overflow.crit_rate
            > raw_build.stats[4] + raw_build.overflow.crit_rate + 2.5
    );

    // 入库保存为配装库方案时：仍按未重铸原件计算面板，且不持久化 assume_reforge。
    let saved = inventory
        .library_plan(hero, reforge_build, goal_reforge)
        .unwrap();
    assert!(!saved.goal.as_ref().unwrap().assume_reforge);
    assert_eq!(saved.stats.unwrap(), raw_build.stats);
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

#[test]
fn single_effect_sets_cannot_be_recommended_twice_even_with_scattered_pieces() {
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
    for (slot, key) in SLOT_KEYS.iter().enumerate() {
        inventory.items.push(
            Piece::parse(
                &json!({"id":format!("set-{slot}"), "gear":key,
            "set":"HealthSet", "level":90, "enhance":15, "main":{"type":"Health","value":525},
            "substats":[{"type":"Speed","value":10}]}),
                slot,
            )
            .unwrap(),
        );
    }
    for (set, &(key, name, size)) in SETS.iter().enumerate().filter(|(_, s)| s.2 == 2) {
        let unique = matches!(
            key,
            "ImmunitySet" | "PenetrationSet" | "PursuitSet" | "FervorSet"
        );
        assert_eq!(single_effect_set(set), unique);
        let mut goal = Goal {
            sets: vec![key.into(), name.into()],
            ..Default::default()
        };
        assert_eq!(goal.validate().is_err(), unique);
        goal.sets.clear();
        for piece in &mut inventory.items {
            piece.set = set;
        }
        for full in [false, true] {
            goal.full_sets = full;
            assert_eq!(
                solve(&inventory, hero, &goal).is_err(),
                unique,
                "{key} {full}"
            );
        }
        if !unique {
            continue;
        }
        assert_eq!(size, 2);
        goal.full_sets = false;
        for piece in &mut inventory.items[3..] {
            piece.set = 0;
        }
        let scattered = solve(&inventory, hero, &goal).unwrap();
        assert_eq!(
            scattered[0]
                .sets
                .iter()
                .filter(|s| s.as_str() == name)
                .count(),
            1
        );
        inventory.items[3].set = set;
        assert!(solve(&inventory, hero, &goal).is_err());
        inventory.items[2].set = 0;
        inventory.items[3].set = 0;
        goal.full_sets = true;
        assert!(solve(&inventory, hero, &goal).is_ok());
    }
}

#[test]
fn borrow_locked_blocks_single_hero_borrow_only() {
    let catalog = Catalog::embedded().unwrap();
    let hero_a = &catalog.heroes["c1001"];
    let hero_b = &catalog.heroes["c1002"];
    let gears = [
        ("Weapon", "Attack", 500),
        ("Helmet", "Health", 2700),
        ("Armor", "Defense", 300),
        ("Necklace", "CriticalHitDamagePercent", 65),
        ("Ring", "AttackPercent", 60),
        ("Boots", "Speed", 40),
    ];
    let mut items = Vec::new();
    // 英雄 A 的 6 件高分装备（闭锁后单人借装不能借给 B）
    for (slot, (gear, main, val)) in gears.iter().enumerate() {
        let sub = if slot == 5 {
            json!([{"type": "AttackPercent", "value": 25}, {"type": "HealthPercent", "value": 15}])
        } else if slot == 4 {
            json!([{"type": "Speed", "value": 20}, {"type": "HealthPercent", "value": 15}])
        } else {
            json!([{"type": "Speed", "value": 20}, {"type": "AttackPercent", "value": 15}])
        };
        items.push(json!({
            "gear": gear,
            "id": format!("a-{slot}"),
            "set": if slot < 4 { "SpeedSet" } else { "HealthSet" },
            "level": 90,
            "enhance": 15,
            "equippedBy": hero_a.english,
            "main": {"type": main, "value": val},
            "substats": sub
        }));
    }
    // 备选的 6 件未佩戴装备（速度较低，用于验证 B 回退到闲置装备）
    for (slot, (gear, main, val)) in gears.iter().enumerate() {
        let sub = if slot == 5 {
            json!([{"type": "AttackPercent", "value": 5}])
        } else {
            json!([{"type": "Speed", "value": 5}])
        };
        items.push(json!({
            "gear": gear,
            "id": format!("f-{slot}"),
            "set": "HealthSet",
            "level": 85,
            "enhance": 15,
            "main": {"type": main, "value": val},
            "substats": sub
        }));
    }
    let doc = json!({
        "heroes": [
            {"code": hero_a.id, "id": "h-a"},
            {"code": hero_b.id, "id": "h-b"}
        ],
        "items": items
    });
    let bytes = serde_json::to_vec(&doc).unwrap();
    let inv = Inventory::from_export(Path::new("borrow-lock.json"), &bytes, &doc)
        .unwrap()
        .unwrap();
    let locked_plan = vault::Plan {
        hero: hero_a.id.clone(),
        instance: None,
        pieces: std::array::from_fn(|s| format!("a-{s}")),
        stats: None,
        overflow: Overflow::default(),
        goal: None,
        role: vault::PlanRole::Primary,
        borrow_locked: true,
    };
    let mut goal = Goal {
        include_equipped: true,
        only_current: false,
        ..Default::default()
    };
    goal.assume_reforge = false;
    goal.weights[3] = 10;

    // 1. 单人求解：B 启用借装但受 A 闭锁限制，无法借到 a-* 任一件，只能穿 f-*
    let reserved_b = vault::borrow_reserved(std::slice::from_ref(&locked_plan), &inv, hero_b);
    let plans_b = solve_available(&inv, hero_b, &goal, &reserved_b).unwrap();
    assert!(plans_b[0].pieces.iter().all(|p| p.id.starts_with("f-")));

    // 2. 单人分析（前沿）：同样受闭锁掩码排除
    let analyzed_b = analyze_available(
        &inv,
        hero_b,
        &goal,
        &reserved_b,
        Analysis {
            axis: 3,
            target: Objective::Score,
        },
    )
    .unwrap();
    assert!(
        analyzed_b
            .iter()
            .all(|b| b.pieces.iter().all(|p| p.id.starts_with("f-")))
    );

    // 3. 单人求解：A 本人不受自己闭锁主配装影响（reserved_a 全为 false；若 A 当前穿 f-*，求解仍会选回 a-*）
    let reserved_a = vault::borrow_reserved(std::slice::from_ref(&locked_plan), &inv, hero_a);
    assert!(reserved_a.iter().all(|&r| !r));
    let mut inv_a_swapped = inv.clone();
    inv_a_swapped.worn.clear();
    for p in &mut inv_a_swapped.items {
        if p.id.starts_with("a-") {
            p.owner.clear();
        } else {
            p.owner = hero_a.english.clone();
        }
    }
    let plans_a = solve_available(&inv_a_swapped, hero_a, &goal, &reserved_a).unwrap();
    assert!(plans_a[0].pieces.iter().all(|p| p.id.starts_with("a-")));

    // 4. 解除闭锁后，B 启用借装可立即借到 a-*
    let mut unlocked_plan = locked_plan;
    unlocked_plan.borrow_locked = false;
    let reserved_b_open = vault::borrow_reserved(&[unlocked_plan], &inv, hero_b);
    let plans_b_open = solve_available(&inv, hero_b, &goal, &reserved_b_open).unwrap();
    assert!(
        plans_b_open[0]
            .pieces
            .iter()
            .all(|p| p.id.starts_with("a-"))
    );

    // 5. 批量配装批内互借不受 vault::Plan::borrow_locked 影响：B 排在首位时仍可借用 A 的装备
    let report = crate::gear::roster::Request {
        scope: crate::gear::roster::Scope::Listed,
        priority: vec![hero_b.id.clone(), hero_a.id.clone()],
        include_equipped: true,
        pool_selected: true,
        strict: false,
        ..Default::default()
    }
    .run(&catalog, &inv)
    .unwrap();
    let b_entry = report
        .assigned
        .iter()
        .find(|e| e.hero == hero_b.id)
        .unwrap_or_else(|| {
            panic!(
                "c1002 not assigned: assigned={:?}, skipped={:?}",
                report.assigned.iter().map(|e| &e.hero).collect::<Vec<_>>(),
                report.skipped
            )
        });
    assert!(
        b_entry.plan.pieces.iter().any(|p| p.id.starts_with("a-")),
        "批量配装批内互借应不受单人闭锁影响"
    );
}
