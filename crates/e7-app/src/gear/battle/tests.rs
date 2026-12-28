use super::*;

#[test]
fn exclusive_effects_are_scoped_to_the_equipped_unit() {
    let db = Catalog::embedded().unwrap();
    let mut goal = Goal::default();
    goal.battle.template = true;
    for hero in db.heroes.values() {
        for slot in 1..=3 {
            for index in 1..=3 {
                let rate = exclusive_damage(&hero.id, slot, index);
                if rate > 0. {
                    let source = if hero.id == "c5149" { 1 } else { slot };
                    let effect = &skills::get(hero, source).unwrap().exclusive[&index];
                    assert!(
                        effect.contains(&format!("伤害量提升{}%", rate * 100.)),
                        "{} {effect}",
                        hero.id
                    );
                    assert!(
                        goal.template_formula(hero, slot).is_some(),
                        "{} S{slot}",
                        hero.id
                    );
                }
            }
        }
    }
    let equipment = |code: &str, index: u8| {
        let doc = serde_json::json!({"items":[],"heroes":[{"code":code,"exclusiveEquipment":{
            "code": format!("ex{code}01"),"op":[["acc",0.12],[format!("ek_{code}01"),index]]}}]});
        Inventory::parse_export(Path::new("fixture"), &[], &doc)
            .unwrap()
            .unwrap()
    };
    let hero = &db.heroes["c1009"];
    let plain = goal.template_formula(hero, 1).unwrap();
    let boosted = equipment("c1009", 1);
    let other = equipment("c1009", 2);
    assert_eq!(
        goal.formula(&boosted, hero, 1).unwrap().hit.unwrap().power,
        plain.hit.unwrap().power * 1.1
    );
    assert_eq!(
        goal.formula(&other, hero, 1).unwrap().hit.unwrap().power,
        plain.hit.unwrap().power
    );
    let hero = &db.heroes["c2073"];
    let plain = goal.template_formula(hero, 2).unwrap();
    let data = equipment("c2073", 1);
    let active = goal.formula(&data, hero, 2).unwrap();
    assert!(plain.crit() && plain.supports(3));
    assert!(!active.crit() && !active.supports(3));
    assert_eq!(active.hit.unwrap().pen, 1.);
    assert_eq!(plain.hit.unwrap().rate, 1.5);
    assert_eq!(active.hit.unwrap().rate, 0.75);
    let hero = &db.heroes["c2128"];
    assert_eq!(goal.template_formula(hero, 3).unwrap().hit.unwrap().pen, 0.);
    assert_eq!(
        goal.formula(&equipment("c2128", 1), hero, 3)
            .unwrap()
            .hit
            .unwrap()
            .pen,
        0.4
    );
    let hero = &db.heroes["c1007"];
    assert!(
        !goal
            .formula(&equipment("c1007", 2), hero, 3)
            .unwrap()
            .b
            .has(6)
    );
    assert!(
        goal.formula(&equipment("c1007", 3), hero, 3)
            .unwrap()
            .b
            .has(6)
    );
    let hero = &db.heroes["c1109"];
    let data = equipment("c1109", 2);
    assert_eq!(goal.formula(&data, hero, 3).unwrap().hit.unwrap().pen, 0.);
    goal.battle.full_spirit = true;
    assert_eq!(goal.formula(&data, hero, 3).unwrap().hit.unwrap().pen, 0.6);
    assert_eq!(
        goal.template_formula(hero, 3).unwrap().hit.unwrap().pen,
        0.5
    );
    let hero = &db.heroes["c1179"];
    goal.battle.soulburn = true;
    assert!(goal.template_formula(hero, 1).unwrap().hit.unwrap().single);
    assert!(
        !goal
            .formula(&equipment("c1179", 2), hero, 1)
            .unwrap()
            .hit
            .unwrap()
            .single
    );
    let hero = &db.heroes["c2038"];
    goal.battle.sleeping = true;
    assert!((goal.template_formula(hero, 3).unwrap().hit.unwrap().pen - 0.3).abs() < 1e-8);
    assert_eq!(
        goal.formula(&equipment("c2038", 1), hero, 3)
            .unwrap()
            .hit
            .unwrap()
            .pen,
        1.
    );
    let hero = &db.heroes["c1162"];
    goal.battle.ally_health = 10000;
    let data = equipment("c1162", 2);
    let formula = goal.formula(&data, hero, 2).unwrap();
    assert_eq!(formula.hit.unwrap().extra.unwrap().0.0[4], 2000.);
    assert_eq!(
        goal.template_formula(hero, 2)
            .unwrap()
            .hit
            .unwrap()
            .extra
            .unwrap()
            .0
            .0[4],
        1500.
    );
}

#[test]
fn hero_specific_mechanics_match_exact_formulas() {
    let db = Catalog::embedded().unwrap();
    let stats = [3500., 30000., 1200., 220., 100., 300., 0., 0., 3.];

    // 1. 凯隆 (c1023) S1 / S3 损血增伤 + 带强化 S1 转群体
    let kayron = &db.heroes["c1023"];
    let mut goal = Goal::default();
    goal.battle.template = true;
    let full = goal
        .template_formula(kayron, 3)
        .unwrap()
        .score(stats, false, 0, false);
    goal.battle.self_lost_hp = Some(50);
    let half = goal
        .template_formula(kayron, 3)
        .unwrap()
        .score(stats, false, 0, false);
    goal.battle.self_lost_hp = Some(100);
    let low = goal
        .template_formula(kayron, 3)
        .unwrap()
        .score(stats, false, 0, false);
    assert!(
        (half / full - 1.2).abs() < 0.01,
        "S3 half={half} full={full}"
    );
    assert!((low / full - 1.4).abs() < 0.01, "S3 low={low} full={full}");
    let mut s1_goal = Goal::default();
    s1_goal.battle.template = true;
    let s1_full = s1_goal
        .template_formula(kayron, 1)
        .unwrap()
        .score(stats, true, 0, false);
    s1_goal.battle.self_lost_hp = Some(100);
    let s1_low = s1_goal
        .template_formula(kayron, 1)
        .unwrap()
        .score(stats, true, 0, false);
    assert!(
        (s1_low / s1_full - 1.2).abs() < 0.01,
        "S1 low={s1_low} full={s1_full}"
    );
    // 带攻击提升时 S1 变全体，不吃穿透套。
    s1_goal.battle.flags |= 1 << 0;
    let aoe_no_pen = s1_goal
        .template_formula(kayron, 1)
        .unwrap()
        .score(stats, false, 0, false);
    let aoe_with_pen = s1_goal
        .template_formula(kayron, 1)
        .unwrap()
        .score(stats, true, 0, false);
    assert_eq!(aoe_no_pen, aoe_with_pen);

    // 2. 克劳乌 (c1070) S3 & 律荷 (c1131) S3 自身已损生命值固定追加伤害
    let krau = &db.heroes["c1070"];
    let mut kg = Goal::default();
    kg.battle.template = true;
    kg.battle.self_lost_hp = Some(100);
    let k_stats = [1000., 30000., 1600., 200., 15., 150., 0., 0., 3.];
    let k_dmg = kg
        .template_formula(krau, 3)
        .unwrap()
        .score(k_stats, false, 0, false);
    let k_expected = ((1000. * 0.3 + 30000. * 0.53571) * 1.871_f64).round();
    assert!(
        (k_dmg - k_expected).abs() <= 2.,
        "krau={k_dmg} exp={k_expected}"
    );
    kg.battle.soulburn = true;
    let k_burn = kg
        .template_formula(krau, 3)
        .unwrap()
        .score(k_stats, false, 0, false);
    let k_burn_exp = ((1000. * 0.3 + 30000. * 0.26785) * 1.871_f64).round();
    assert!(
        (k_burn - k_burn_exp).abs() <= 2.,
        "krau_burn={k_burn} exp={k_burn_exp}"
    );

    let yulha = &db.heroes["c1131"];
    let mut yg = Goal::default();
    yg.battle.template = true;
    yg.battle.self_lost_hp = Some(90);
    let y_dmg = yg
        .template_formula(yulha, 3)
        .unwrap()
        .score(k_stats, false, 0, false);
    let y_exp = ((1000. * 0.5 + 27000. * 0.31) * 1.871 * 1.3_f64).round();
    assert!((y_dmg - y_exp).abs() <= 2., "yulha={y_dmg} exp={y_exp}");
    yg.battle.soulburn = true;
    let y_burn = yg
        .template_formula(yulha, 3)
        .unwrap()
        .score(k_stats, false, 0, false);
    let y_burn_exp = ((1000. * 0.5 + 27000. * 0.42) * 1.871 * 1.3_f64).round();
    assert!(
        (y_burn - y_burn_exp).abs() <= 2.,
        "yulha_burn={y_burn} exp={y_burn_exp}"
    );

    // 3. 绮世 (c1006) S3 自身当前生命%（不重复叠加内置 0.35）
    let kise = &db.heroes["c1006"];
    let mut kig = Goal::default();
    kig.battle.template = true;
    let full_hp = kig
        .template_formula(kise, 3)
        .unwrap()
        .score(stats, false, 0, false);
    kig.battle.self_lost_hp = Some(100);
    let zero_hp = kig
        .template_formula(kise, 3)
        .unwrap()
        .score(stats, false, 0, false);
    assert!(
        (full_hp / zero_hp - 1.35).abs() < 0.01,
        "kise full={full_hp} zero={zero_hp}"
    );

    // 4. 赛兹 (c1038) S1 / S3 目标已损生命%
    let sez = &db.heroes["c1038"];
    let mut sg = Goal::default();
    sg.battle.template = true;
    let s3_full = sg
        .template_formula(sez, 3)
        .unwrap()
        .score(stats, false, 0, false);
    sg.battle.lost_hp = Some(100);
    let s3_low = sg
        .template_formula(sez, 3)
        .unwrap()
        .score(stats, false, 0, false);
    assert!((s3_low / s3_full - 1.3).abs() < 0.01);

    // 5. 查尔斯 (c1027) S3 敌方人数 1..=4
    let charles = &db.heroes["c1027"];
    let mut cg = Goal::default();
    cg.battle.template = true;
    let c1 = cg
        .template_formula(charles, 3)
        .unwrap()
        .score(stats, false, 0, false);
    cg.battle.target_count = Some(4);
    let c4 = cg
        .template_formula(charles, 3)
        .unwrap()
        .score(stats, false, 0, false);
    assert!((c1 / c4 - 1.801).abs() < 0.01, "c1={c1} c4={c4}");

    // 6. 幻影的泰妮布里雅 (c2050) S3 目标弱化数
    let stene = &db.heroes["c2050"];
    let mut tg = Goal::default();
    tg.battle.template = true;
    let t0 = tg
        .template_formula(stene, 3)
        .unwrap()
        .score(stats, false, 0, false);
    tg.battle.target_debuffs = Some(5);
    let t5 = tg
        .template_formula(stene, 3)
        .unwrap()
        .score(stats, false, 0, false);
    assert!((t5 / t0 - 2.0).abs() < 0.01, "t5={t5} t0={t0}");

    // 7. 菲奥雷托 (c1074) S3 专注点数
    let violet = &db.heroes["c1074"];
    let mut vg = Goal::default();
    vg.battle.template = true;
    let v0 = vg
        .template_formula(violet, 3)
        .unwrap()
        .score(stats, false, 0, false);
    vg.battle.focus = Some(5);
    let v5 = vg
        .template_formula(violet, 3)
        .unwrap()
        .score(stats, false, 0, false);
    assert!((v5 / v0 - 1.75).abs() < 0.01);

    // 8. 斐妮 (c1170) S3 伤口比例
    let fenne = &db.heroes["c1170"];
    let mut fg = Goal::default();
    fg.battle.template = true;
    let f0 = fg
        .template_formula(fenne, 3)
        .unwrap()
        .score(stats, false, 0, false);
    fg.battle.injury = Some(50);
    let f50 = fg
        .template_formula(fenne, 3)
        .unwrap()
        .score(stats, false, 0, false);
    assert!((f50 / f0 - 1.75).abs() < 0.01);

    // 9. 亚露嘉 (c1124) S3 目标护盾 + 战斗型玛雅 (c2032) S3 目标<30%
    let arunka = &db.heroes["c1124"];
    let mut ag = Goal::default();
    ag.battle.template = true;
    let a0 = ag
        .template_formula(arunka, 3)
        .unwrap()
        .score(stats, false, 0, false);
    ag.battle.target_shield = true;
    let a1 = ag
        .template_formula(arunka, 3)
        .unwrap()
        .score(stats, false, 0, false);
    assert!((a1 / a0 - 3.4).abs() < 0.01);

    let fmaya = &db.heroes["c2032"];
    let mut mg = Goal::default();
    mg.battle.template = true;
    let m0 = mg
        .template_formula(fmaya, 3)
        .unwrap()
        .score(stats, false, 0, false);
    mg.battle.target_low_hp = true;
    let m1 = mg
        .template_formula(fmaya, 3)
        .unwrap()
        .score(stats, false, 0, false);
    assert!((m1 / m0 - 4.0).abs() < 0.01);

    // 10. 最强模特璐璐卡 (c2082) S3 速度差穿透
    let tml = &db.heroes["c2082"];
    let mut llg = Goal::default();
    llg.battle.template = true;
    llg.battle.target_stat = Some(220); // diff=0 -> 50% pen
    let p50 = llg
        .template_formula(tml, 3)
        .unwrap()
        .score(stats, false, 0, false);
    llg.battle.target_stat = Some(20); // diff=200 -> 100% pen
    let p100 = llg
        .template_formula(tml, 3)
        .unwrap()
        .score(stats, false, 0, false);
    assert!(p100 > p50);
}

#[test]
fn preview_uses_only_active_sets_and_possible_hits() {
    let catalog = Catalog::embedded().unwrap();
    let goal = Goal::default();
    let pair = [0, 1].map(|slot| {
        Piece::parse(
            &json!({
                "gear":SLOT_KEYS[slot], "set":"PenetrationSet", "level":90, "enhance":15,
                "main":{"type":"Attack","value":525}, "substats":[]
            }),
            slot,
        )
        .unwrap()
    });
    for (id, single) in [
        ("c1001", true),
        ("c1007", false),
        ("c1005", false),
        ("c1008", true),
    ] {
        let hero = &catalog.heroes[id];
        let formula = goal.template_formula(hero, 1).unwrap();
        let baseline = formula.preview(hero.base, std::iter::empty());
        let one = formula.preview(hero.base, pair[..1].iter());
        let two = formula.preview(hero.base, pair.iter());
        assert_eq!(baseline, one, "{id}");
        assert!(one.iter().all(Option::is_some), "{id}");
        assert_eq!(two[0] > one[0], single, "{id}");
        assert_eq!(
            two[0],
            Some(formula.score(hero.base, true, 0, false)),
            "{id}"
        );
    }
    for (id, slot) in [("c1128", 1), ("c1168", 3), ("c1133", 3)] {
        let hero = &catalog.heroes[id];
        let formula = goal.template_formula(hero, slot).unwrap();
        let values = formula.preview(hero.base, pair.iter());
        assert_eq!([values[1], values[3]], [None, None], "{id}");
        assert_eq!(values[0], values[2], "{id}");
        for kind in [1, 3] {
            let mut unsupported = formula;
            unsupported.b.hit = kind;
            assert!(unsupported.unsupported_hit().is_some(), "{id}");
        }
    }
    assert!(goal.template_formula(&catalog.heroes["c2188"], 2).is_none());
}
#[test]
fn crushing_only_weights_noncritical_hits() {
    let db = Catalog::embedded().unwrap();
    let goal = Goal::default();
    let mut f = goal.template_formula(&db.heroes["c1007"], 2).unwrap();
    let stats = [3000., 14000., 1100., 200., 25., 250., 0., 0., 3.];
    for (advantage, critical, crushing) in [(false, 0.25, 0.3), (true, 0.4, 0.8)] {
        if advantage {
            f.b.flags |= 1 << 7;
        }
        let [expected, crit, normal, strong, _] = f.preview(stats, std::iter::empty());
        let noncrit = normal.unwrap() * (1. - crushing) + strong.unwrap() * crushing;
        assert_eq!(
            expected,
            Some((noncrit * (1. - critical) + crit.unwrap() * critical).round())
        );
    }
    for (id, slot) in [("c2129", 3), ("c2009", 1), ("c2009", 3), ("c3121", 3)] {
        let guaranteed = goal.template_formula(&db.heroes[id], slot).unwrap();
        assert!(!guaranteed.supports(3), "{id} S{slot}");
        let values = guaranteed.preview(stats, std::iter::empty());
        assert_eq!(values[0], values[1], "{id} S{slot}");
    }
    let no_crit = goal.template_formula(&db.heroes["c1159"], 3).unwrap();
    assert!(!no_crit.supports(1) && no_crit.supports(3));
}
#[test]
fn triggered_damage_uses_the_embedded_attack_once() {
    let db = Catalog::embedded().unwrap();
    let mut goal = Goal::default();
    let vildred = &db.heroes["c1007"];
    let stats = [3000., 14000., 1100., 200., 100., 250., 0., 0., 3.];
    for base in [false, true] {
        goal.battle.base = base;
        let f = goal.template_formula(vildred, 2).unwrap();
        assert!(f.triggered());
        let values = f.preview(stats, std::iter::empty());
        let raw =
            4500_f64 * 0.5 * 1.871 * (if base { 1. } else { 1.3 }) * (1. + 200. * 0.001125) / 6.;
        assert_eq!(values[2], Some(raw.round()));
        assert_eq!(values[0], Some((raw * 2.5).round()));
        assert_eq!(values[0], values[1]);
    }
    assert!(!goal.template_formula(vildred, 1).unwrap().triggered());
    for (id, slot) in [("c4141", 2), ("c2036", 2)] {
        assert!(
            goal.template_formula(&db.heroes[id], slot)
                .unwrap()
                .triggered()
        );
    }
    assert!(goal.template_formula(&db.heroes["c3093"], 2).is_some());
    assert!(goal.template_formula(&db.heroes["c1066"], 2).is_none());
}

#[test]
fn before_hit_effects_are_local_and_never_double_counted() {
    let db = Catalog::embedded().unwrap();
    let hero = &db.heroes["c5128"];
    let mut goal = Goal::default();
    let stats = [3000., 14000., 1100., 200., 100., 250., 0., 0., 3.];
    let normal = |g: &Goal| {
        g.template_formula(hero, 2)
            .unwrap()
            .preview(stats, std::iter::empty())[2]
            .unwrap()
    };
    let raw = 3000_f64 * 1.25 * 1.871 * 1.3 / (1. + 750. / 300.);
    assert_eq!(normal(&goal), (raw * 1.5).round());
    assert_eq!(goal.battle.flags, 0);
    assert_eq!(goal.template_formula(hero, 1).unwrap().b.flags, 0);
    for (burn, rate) in [(false, 1.1), (true, 1.35)] {
        goal.battle.soulburn = burn;
        let s3 = goal.template_formula(hero, 3).unwrap();
        assert_eq!(s3.b.flags, 1 << 3);
        let expected = (3000_f64 * 1.3 * rate * 1.871 * 1.3 / 6.).round();
        assert_eq!(s3.preview(stats, std::iter::empty())[2], Some(expected));
        goal.battle.toggle(3);
        assert_eq!(
            goal.template_formula(hero, 3)
                .unwrap()
                .preview(stats, std::iter::empty())[2],
            Some(expected)
        );
        goal.battle.toggle(3);
    }
    goal.battle.soulburn = false;
    goal.battle.toggle(0);
    assert_eq!(normal(&goal), (raw * 1.5).round());
    goal.battle.toggle(1);
    assert_eq!(normal(&goal), (raw * 1.75).round());
    goal.battle.toggle(0);
    assert_eq!(
        goal.template_formula(&db.heroes["c1158"], 3)
            .unwrap()
            .b
            .flags,
        2
    );
    assert_eq!(goal.battle.flags, 1);
    goal.battle = Battle::default();
    goal.battle.soulburn = true;
    for (id, slot, flag) in [
        ("c1173", 1, 0),
        ("c2007", 3, 0),
        ("c2071", 3, 3),
        ("c1028", 2, 12),
    ] {
        assert!(
            goal.template_formula(&db.heroes[id], slot)
                .unwrap()
                .b
                .has(flag),
            "{id}"
        );
    }
}

#[test]
fn all_pre_attack_effects_have_a_formula_and_an_icon() {
    let db = Catalog::embedded().unwrap();
    let mut goal = Goal::default();
    let mut checked = 0;
    for hero in db.heroes.values() {
        for slot in 1..=3 {
            let Some(skill) = skills::get(hero, slot) else {
                continue;
            };
            for burn in [false, true] {
                if burn && skill.burn.is_empty() {
                    continue;
                }
                goal.battle.soulburn = burn;
                let effects = BeforeHit::for_skill(&hero.id, slot, burn, false);
                if effects.is_empty() {
                    continue;
                }
                checked += 1;
                let f = goal
                    .template_formula(hero, slot)
                    .unwrap_or_else(|| panic!("{} S{}", hero.id, slot));
                for effect in effects {
                    let icon = match effect {
                        BeforeHit::Attack => "stic_att_up",
                        BeforeHit::GreaterAttack => "stic_att_up2",
                        BeforeHit::Vigor => "stic_haki",
                        BeforeHit::CritDamage => "stic_cridmg_up",
                        BeforeHit::Madness => "stic_madness",
                        BeforeHit::UnleashedAura => "stic_unleashed_aura",
                        BeforeHit::OverloadAura => "stic_overload_aura",
                    };
                    assert!(f.b.has(*effect as usize));
                    assert!(
                        skill.effects.iter().any(|e| e.icon == icon)
                            || (burn && skill.burn.contains("攻击力大幅提升")),
                        "{} S{} {icon}",
                        hero.id,
                        slot
                    );
                }
            }
        }
    }
    assert!(checked >= 33);
    goal.battle.soulburn = true;
    assert_eq!(
        goal.template_formula(&db.heroes["c1178"], 3)
            .unwrap()
            .b
            .flags,
        2
    );
    goal.battle = Battle::default();
    let hero = &db.heroes["c2103"];
    assert_eq!(goal.template_formula(hero, 1).unwrap().b.flags, 0);
    goal.battle.toggle(5);
    let quick = goal.template_formula(hero, 1).unwrap();
    assert_eq!(quick.hit.unwrap().pen, 0.5);
    assert!(quick.b.has(0));
    // 雪花 S2 前置计入魔剑解放（攻击 +200%），战术型可丽 S3 前置计入超载（攻击、速度 +50%）。
    goal.battle = Battle::default();
    let setsuka = goal.template_formula(&db.heroes["c1176"], 2).unwrap();
    assert!(setsuka.b.has(BeforeHit::UnleashedAura as usize));
    assert_eq!(goal.battle.flags, 0);
    let coli = goal.template_formula(&db.heroes["c5033"], 3).unwrap();
    assert!(coli.b.has(BeforeHit::OverloadAura as usize));
    assert_eq!(goal.battle.flags, 0);
    let s = [2000., 14000., 1100., 200., 100., 250., 0., 0., 3.];
    assert_eq!(
        effective_stats(&db.heroes["c1176"], 2, s, setsuka.b)[0],
        6000.
    );
    let coli_stats = effective_stats(&db.heroes["c5033"], 3, s, coli.b);
    assert_eq!(coli_stats[0], 3000.);
    assert_eq!(coli_stats[3], 300.);
}

#[test]
fn every_direct_attack_has_a_preview() {
    let db = Catalog::embedded().unwrap();
    let mut goal = Goal::default();
    goal.battle.ally_attack = 4000;
    for hero in db.heroes.values() {
        for n in 1..=3 {
            let Some(skill) = skills::get(hero, n) else {
                continue;
            };
            let positive_rate = skill.multipliers.iter().flat_map(|g| &g.rows).any(|r| {
                r.strip_prefix("基础倍率(Attack Rate)：")
                    .and_then(|v| v.parse::<f64>().ok())
                    .is_some_and(|rate| rate > 0.)
            });
            // 暴击率/攻防被动与团队吸血的图鉴内也有倍率占位。
            if !positive_rate || (n == 2 && matches!(hero.id.as_str(), "c1066" | "c3075")) {
                continue;
            }
            goal.battle.alternate = matches!(hero.id.as_str(), "c2181" | "c2188") && n == 2;
            let f = goal
                .template_formula(hero, n)
                .unwrap_or_else(|| panic!("{} S{}", hero.id, n));
            assert!(
                f.preview(hero.base, std::iter::empty())[0].unwrap() > 0.,
                "{} S{}",
                hero.id,
                n
            );
        }
    }
}

#[test]
fn alternate_attacks_and_condition_inputs() {
    let db = Catalog::embedded().unwrap();
    let mut goal = Goal::default();
    let stats = [3000., 14000., 1100., 200., 50., 250., 0., 0., 3.];
    let damage = |g: &Goal, id: &str, n| {
        g.template_formula(&db.heroes[id], n)
            .unwrap()
            .preview(stats, std::iter::empty())
    };
    for id in ["c2181", "c2188"] {
        assert!(goal.template_formula(&db.heroes[id], 2).is_none());
    }
    goal.battle.alternate = true;
    let psyche = damage(&goal, "c2188", 2);
    assert_eq!(psyche[0], psyche[1]);
    assert_eq!(
        psyche[1],
        Some(((3000_f64 * 1.5 + 1100. * 1.85) * 1.871 * 3.5 / 2.5).round())
    );
    let notos = damage(&goal, "c2181", 2);
    assert_eq!(
        notos[2],
        Some(((6000_f64 * 0.6 + 28000. * 0.2) * 1.871 * 1.26 / 3.5).round())
    );
    goal.battle.soulburn = true;
    assert!(damage(&goal, "c2181", 2)[2] > notos[2]);
    assert!(
        goal.template_formula(&db.heroes["c2185"], 2)
            .unwrap()
            .b
            .has(0)
    );
    assert!(
        !goal
            .template_formula(&db.heroes["c1067"], 1)
            .unwrap()
            .hit
            .unwrap()
            .single
    );
    goal.battle = Battle::default();
    for id in ["c1066", "c1113", "c3093", "c2111", "c2148"] {
        assert!(
            entry(&db.heroes[id], 1)
                .unwrap()
                .branches
                .iter()
                .all(|v| v.len() >= 2),
            "{id}"
        );
    }
    let standard = damage(&goal, "c2148", 1);
    goal.battle.soulburn = true;
    assert!(damage(&goal, "c2148", 1)[0] > standard[0]);
    goal.battle.ally_attack = 5000;
    let ally = damage(&goal, "c1089", 3);
    goal.battle.taunted = true;
    assert!(damage(&goal, "c1089", 3)[2] > ally[2]);
    let threshold = damage(&goal, "c1038", 2);
    goal.battle.lost_hp = Some(95);
    assert!(damage(&goal, "c1038", 2)[2] > threshold[2]);
}
#[test]
fn metadata_handles_own_turn_and_qualified_variants() {
    let db = Catalog::embedded().unwrap();
    let psyche = &db.heroes["c2188"];
    assert_eq!(stars(psyche), 5);
    assert_eq!(stars(&db.heroes["c5001"]), 3);
    let hit = entry(psyche, 1).unwrap().normal[0].unwrap();
    assert_eq!((hit.rate, hit.bonus.0[2], hit.power), (0.6, 0.8, 1.26));
    assert_eq!(form(psyche, 2).unwrap().1, "光明激流");
    assert!(entry(&db.heroes["c1008"], 1).unwrap().normal[0].is_some());
    assert!(
        entry(&db.heroes["c1055"], 3).unwrap().normal[0]
            .unwrap()
            .extra
            .is_some()
    );
    let debuff = entry(&db.heroes["c1016"], 3).unwrap().vs_debuff[0][0].unwrap();
    assert_eq!(debuff.increase.0[4], 0.5);
}
#[test]
fn offline_damage_uses_buff_sets_and_target() {
    let db = Catalog::embedded().unwrap();
    let hero = &db.heroes["c1001"];
    let skill = entry(&db.heroes["c1119"], 1).unwrap();
    assert!(skill.burned[0].unwrap().rate > skill.normal[0].unwrap().rate);
    assert!(
        Goal::default()
            .template_formula(&db.heroes["c1089"], 3)
            .is_none()
    );
    let mut f = Formula {
        hero,
        n: 2,
        hit: entry(hero, 2).unwrap().normal[0],
        effects: &[],
        reference: None,
        b: Battle::default(),
        defense: 1500,
    };
    let s = [3000., 14000., 1100., 200., 50., 250., 0., 0., 3.];
    f.b.hit = 2;
    let dmg = |f: Formula<'_>| f.score(s, false, 0, false);
    assert_eq!(dmg(f), (3000_f64 * 1.5 * 1.871 * 1.3 / 6.).round());
    let mut check = f;
    check.hit.as_mut().unwrap().single = true;
    assert!(check.set_damage(s, [0, 1, 0]) > dmg(check));
    check.hit.as_mut().unwrap().single = false;
    assert_eq!(check.set_damage(s, [0, 1, 0]), dmg(check));
    assert_eq!(check.set_damage(s, [0, 0, 1]), dmg(check));
    check.b.flags |= 1 << 8;
    assert!(check.set_damage(s, [0, 0, 1]) > dmg(check));
    assert!((check.set_damage(s, [1, 0, 1]) - dmg(check) * 1.4).abs() <= 1.2);
    let plain = 3000_f64 * 1.5 * 1.871 * 1.3 / 6.;
    for pairs in 1..=3 {
        assert_eq!(
            f.score(s, false, pairs, false),
            (plain * (1. + 0.1 * f64::from(pairs))).round()
        );
    }
    f.b.hit = 3;
    assert_eq!(dmg(f), (plain * 1.3).round());
    f.b.hit = 4;
    assert_eq!(dmg(f), (plain * 0.75).round());
    f.b.pen_resist = 30;
    assert_eq!(f.b.armor_factor(0., false, true), 1.);
    assert!((f.b.armor_factor(0.5, true, true) - 0.65 * 0.895).abs() < 1e-9);
    f.b.pen_resist = 100;
    assert_eq!(f.b.armor_factor(1., true, true), 1.);
    f.b.pen_resist = 0;
    f.b.hit = 1;
    let crit = dmg(f);
    f.b.hit = 0;
    assert!(dmg(f) < crit);
    f.b.toggle(0);
    f.b.toggle(1);
    assert!(!f.b.has(0));
    f.b.toggle(8);
    assert!(dmg(f) > crit);
    assert!(f.score(s, true, 2, true) > dmg(f));
    f.b.reduction = 100;
    assert_eq!(dmg(f), 0.);
}

#[test]
fn full_audit_fixes_match_exact_formulas() {
    let db = Catalog::embedded().unwrap();
    let mut goal = Goal::default();
    goal.battle.template = true;

    // 1. 雪花 (c1176) S2：魔剑解放 (+200% ATK) + 强化乘区 (0.95*1.35) + 默认消耗全部生命 (99% => +39.6%)。
    let setsuka = &db.heroes["c1176"];
    let s = [1829., 29542., 900., 180., 100., 239., 0., 0., 3.];
    let s2_def = goal
        .template_formula(setsuka, 2)
        .unwrap()
        .score(s, false, 0, false);
    let raw_s2 = (1829_f64 * 3.0 * 0.9) * 1.871 * (0.95 * 1.35) * (1. + 0.40 * 0.99) / 6.;
    assert_eq!(s2_def, (raw_s2 * 2.39).round());
    goal.battle.self_lost_hp = Some(0);
    let s2_full = goal
        .template_formula(setsuka, 2)
        .unwrap()
        .score(s, false, 0, false);
    let raw_full = (1829_f64 * 3.0 * 0.9) * 1.871 * (0.95 * 1.35) / 6.;
    assert_eq!(s2_full, (raw_full * 2.39).round());
    goal.battle.self_lost_hp = Some(100);
    let s2_empty = goal
        .template_formula(setsuka, 2)
        .unwrap()
        .score(s, false, 0, false);
    assert_eq!(s2_empty, (raw_full * 1.40 * 2.39).round());
    assert!(s2_def > s2_full && s2_empty > s2_def);

    // 2. 武斗家肯恩 (c2047) S2：默认不虚增损血，填写损血不覆盖 +30% 技能强化。
    goal.battle = Battle::default();
    goal.battle.template = true;
    let mken = &db.heroes["c2047"];
    let base_mken = goal.template_formula(mken, 2).unwrap().score(
        [3000., 15000., 1000., 150., 100., 250., 0., 0., 3.],
        false,
        0,
        false,
    );
    goal.battle.self_lost_hp = Some(50);
    let half_mken = goal.template_formula(mken, 2).unwrap().score(
        [3000., 15000., 1000., 150., 100., 250., 0., 0., 3.],
        false,
        0,
        false,
    );
    assert!((half_mken / base_mken - 1.20).abs() < 0.005);

    // 3. 一轮孤月维尔萝娜 (c2071) S2：修复 pow 1.3 与 damageIncrease 0.3 双倍计入（应为 1.3 而非 1.69）。
    goal.battle = Battle::default();
    goal.battle.template = true;
    let lermia_s2 = goal.template_formula(&db.heroes["c2071"], 2).unwrap();
    let hit = lermia_s2.hit.unwrap();
    assert!((hit.power - 1.3).abs() < 1e-6);
    assert!((hit.increase.0[4]).abs() < 1e-6);

    // 4. 固定额外伤害不再计入伤害面板（改为在悬停「技能倍率」中说明）。
    for (id, slot) in [
        ("c1060", 3),
        ("c1168", 3),
        ("c2023", 3),
        ("c5112", 1),
        ("c5112", 3),
    ] {
        let f = goal.template_formula(&db.heroes[id], slot).unwrap();
        let [_, _, normal, _, miss] = f.preview(hero_stats_fixture(), std::iter::empty());
        assert!(
            normal.unwrap() < 4000.
                && (miss.unwrap() - (normal.unwrap() * 0.75).round()).abs() <= 1.,
            "{id} S{slot}: normal={normal:?} miss={miss:?}"
        );
    }
    let winter = goal.template_formula(&db.heroes["c1139"], 3).unwrap();
    let [_, w_crit, w_norm, _, w_miss] = winter.preview(
        [3000., 10000., 900., 260., 100., 250., 0., 0., 3.],
        std::iter::empty(),
    );
    assert!(
        (w_crit.unwrap() - (w_norm.unwrap() * 2.5)).abs() <= 2.
            && (w_miss.unwrap() - (w_norm.unwrap() * 0.75).round()).abs() <= 1.,
        "winter crit={w_crit:?} norm={w_norm:?} miss={w_miss:?}"
    );
    // 纯额外伤害技能（赛娜 S2）面板显示为非伤害。
    let senya_s2 = goal.template_formula(&db.heroes["c1106"], 2).unwrap();
    assert_eq!(
        senya_s2.preview(hero_stats_fixture(), std::iter::empty()),
        [None; 5]
    );

    // 5. targetBonusAtt（艾碧拉 c1148 S3 / 智武 c1133 S3 / 镇魂罗安纳 c2102 S3）。
    goal.battle = Battle::default();
    goal.battle.template = true;
    let abigail = &db.heroes["c1148"];
    let no_hp =
        goal.template_formula(abigail, 3)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
    goal.battle.target_hp = Some(20000);
    let with_hp =
        goal.template_formula(abigail, 3)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
    assert!(with_hp - no_hp > 7000., "no_hp={no_hp} with_hp={with_hp}");
    assert!(
        goal.template_formula(&db.heroes["c1133"], 3)
            .unwrap()
            .target_max_hp_ratio()
            > 0.18
    );
    assert!(
        goal.template_formula(&db.heroes["c2102"], 3)
            .unwrap()
            .target_max_hp_ratio()
            > 0.08
    );

    // 6. targetDamageIncrease.speed（岚 c1118 S3 / 杀手席德 c2014 S3）。
    goal.battle = Battle::default();
    goal.battle.template = true;
    let ran_base = goal
        .template_formula(&db.heroes["c1118"], 3)
        .unwrap()
        .score(hero_stats_fixture(), false, 0, false);
    goal.battle.target_stat = Some(300);
    let ran_fast = goal
        .template_formula(&db.heroes["c1118"], 3)
        .unwrap()
        .score(hero_stats_fixture(), false, 0, false);
    assert!(ran_fast > ran_base);

    // 7. 条件防御穿透：莱伊卡 (c2099) 标靶、雅蜜琪 (c3158) 低血量、暗鲁特比 (c2069) 烧魂叠层。
    goal.battle = Battle::default();
    goal.battle.template = true;
    let laika_plain = goal
        .template_formula(&db.heroes["c2099"], 3)
        .unwrap()
        .score(hero_stats_fixture(), false, 0, false);
    goal.battle.toggle(10);
    let laika_target = goal
        .template_formula(&db.heroes["c2099"], 3)
        .unwrap()
        .score(hero_stats_fixture(), false, 0, false);
    assert!(laika_target / laika_plain > 2.0);

    goal.battle = Battle::default();
    goal.battle.template = true;
    let amiki_full = goal
        .template_formula(&db.heroes["c3158"], 3)
        .unwrap()
        .score(hero_stats_fixture(), false, 0, false);
    goal.battle.self_lost_hp = Some(75);
    let amiki_low = goal
        .template_formula(&db.heroes["c3158"], 3)
        .unwrap()
        .score(hero_stats_fixture(), false, 0, false);
    assert!(amiki_low > amiki_full * 1.5);

    goal.battle = Battle::default();
    goal.battle.template = true;
    let dlud_0 = goal
        .template_formula(&db.heroes["c2069"], 3)
        .unwrap()
        .score(hero_stats_fixture(), false, 0, false);
    goal.battle.stacks = Some(2);
    let dlud_2 = goal
        .template_formula(&db.heroes["c2069"], 3)
        .unwrap()
        .score(hero_stats_fixture(), false, 0, false);
    assert!(dlud_2 > dlud_0 * 2.0);

    // 8. attackIncrease（流浪勇士雷欧 c2029 S1 弱化条件 +0.1）。
    goal.battle = Battle::default();
    goal.battle.template = true;
    let leo_plain = goal
        .template_formula(&db.heroes["c2029"], 1)
        .unwrap()
        .hit
        .unwrap()
        .rate;
    goal.battle.toggle(10);
    let leo_debuff = goal
        .template_formula(&db.heroes["c2029"], 1)
        .unwrap()
        .hit
        .unwrap()
        .rate;
    assert!((leo_debuff - (leo_plain + 0.1)).abs() < 1e-6);
}

#[test]
fn specialty_change_damage_and_dual_attack_runes_apply() {
    let db = Catalog::embedded().unwrap();
    let mut goal = Goal::default();
    goal.battle.template = true;

    // c4035 指挥官萝里娜：夹攻 +27%（合计 30%）；抵抗 >= 200% 时 S3 穿透防御 50%；S1 +10%、S3 +20%。
    let lorina = &db.heroes["c4035"];
    assert!((lorina.base[8] - 30.).abs() < 1e-6);
    let low_res = [3500., 10000., 900., 180., 100., 280., 0., 150., 30.];
    let high_res = [3500., 10000., 900., 180., 100., 280., 0., 200., 30.];
    let s3_low = goal
        .template_formula(lorina, 3)
        .unwrap()
        .score(low_res, false, 0, false);
    let s3_high = goal
        .template_formula(lorina, 3)
        .unwrap()
        .score(high_res, false, 0, false);
    assert!(s3_high > s3_low * 1.4, "low={s3_low} high={s3_high}");

    // c4012 夏日学生雅莉莎：S3 目标最大生命 5% 附加伤害。
    let alexa = &db.heroes["c4012"];
    let f_alexa = goal.template_formula(alexa, 3).unwrap();
    assert!((f_alexa.target_max_hp_ratio() - 0.05).abs() < 1e-6);
    let a0 = f_alexa.score(hero_stats_fixture(), false, 0, false);
    goal.battle.target_hp = Some(20000);
    let a20 = goal
        .template_formula(alexa, 3)
        .unwrap()
        .score(hero_stats_fixture(), false, 0, false);
    assert!(
        (a20 / a0 - (1. + 1000. / 4500.)).abs() < 0.002,
        "a0={a0} a20={a20}"
    );

    // c4025 混沌教巨斧大将军：伤口增伤 +40%。
    goal.battle = Battle::default();
    goal.battle.template = true;
    let axe = &db.heroes["c4025"];
    let axe_0 = goal
        .template_formula(axe, 2)
        .unwrap()
        .score(hero_stats_fixture(), false, 0, false);
    goal.battle.injury = Some(50);
    let axe_50 =
        goal.template_formula(axe, 2)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
    assert!(axe_50 > axe_0 * 1.15, "axe_0={axe_0} axe_50={axe_50}");

    // c4103 自卫队队长格伦：夹攻 +2%（合计 5%）；生命 >= 50% 时增伤 +20%。
    goal.battle = Battle::default();
    goal.battle.template = true;
    let glenn = &db.heroes["c4103"];
    assert!((glenn.base[8] - 5.).abs() < 1e-6);
    let g_full =
        goal.template_formula(glenn, 2)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
    goal.battle.self_lost_hp = Some(60);
    let g_low =
        goal.template_formula(glenn, 2)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
    assert!(
        (g_full / g_low - 1.30 / 1.10).abs() < 0.01,
        "full={g_full} low={g_low}"
    );

    // c4144 救援者艾庭：S3 对暗属性 +20%。
    goal.battle = Battle::default();
    goal.battle.template = true;
    let adin = &db.heroes["c4144"];
    let adin_plain =
        goal.template_formula(adin, 3)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
    goal.battle.target_element = true;
    let adin_dark =
        goal.template_formula(adin, 3)
            .unwrap()
            .score(hero_stats_fixture(), false, 0, false);
    assert!(
        (adin_dark / adin_plain - 1.2).abs() < 0.01,
        "plain={adin_plain} dark={adin_dark}"
    );

    // c4013 / c4071 已写入上游 heroSkills 的增伤不重复叠加。
    goal.battle = Battle::default();
    goal.battle.template = true;
    assert!(
        (goal
            .template_formula(&db.heroes["c4013"], 1)
            .unwrap()
            .hit
            .unwrap()
            .increase
            .0[4]
            - 0.05)
            .abs()
            < 1e-6
    );
    assert!(
        (goal
            .template_formula(&db.heroes["c4071"], 1)
            .unwrap()
            .hit
            .unwrap()
            .increase
            .0[4]
            - 0.10)
            .abs()
            < 1e-6
    );
}

fn hero_stats_fixture() -> Stats {
    [3000., 12000., 1000., 220., 100., 250., 0., 0., 3.]
}

#[test]
fn extended_stacking_and_state_mechanics_match_formulas() {
    let db = Catalog::embedded().unwrap();
    let s = hero_stats_fixture();
    let mut goal = Goal::default();
    goal.battle.template = true;

    // 1. 宝剑君主伊赛丽亚 (c6024)：龟裂 0–10 层，每层攻击 +20%、防御 -5%。
    let iseria = &db.heroes["c6024"];
    let i0 = goal
        .template_formula(iseria, 3)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.stacks = Some(5);
    let i5 = goal
        .template_formula(iseria, 3)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.stacks = Some(10);
    let i10 = goal
        .template_formula(iseria, 3)
        .unwrap()
        .score(s, false, 0, false);
    assert!((i5 / i0 - 2.0).abs() < 0.01, "i0={i0} i5={i5}");
    assert!((i10 / i0 - 3.0).abs() < 0.01, "i0={i0} i10={i10}");
    let es10 = effective_stats(iseria, 3, s, goal.battle);
    assert!((es10[0] - s[0] * 3.0).abs() < 1e-6);
    assert!((es10[2] - s[2] * 0.5).abs() < 1e-6);

    // 2. 深渊优芬妮 (c2016)：心理阴影（DEF<2000 时 +100% 攻速，DEF>=2000 时 +200% 攻速；降防 70%）。
    goal.battle = Battle::default();
    goal.battle.template = true;
    let ayuf = &db.heroes["c2016"];
    let low_def = [2000., 18000., 1500., 150., 100., 250., 0., 0., 3.];
    let high_def = [2000., 18000., 2000., 150., 100., 250., 0., 0., 3.];
    let es_low = effective_stats(ayuf, 3, low_def, goal.battle);
    let es_high = effective_stats(ayuf, 3, high_def, goal.battle);
    assert!((es_low[0] - 4000.).abs() < 1e-6 && (es_low[2] - 450.).abs() < 1e-6);
    assert!((es_high[0] - 6000.).abs() < 1e-6 && (es_high[2] - 600.).abs() < 1e-6);
    let s1_norm = goal
        .template_formula(ayuf, 1)
        .unwrap()
        .score(high_def, false, 0, false);
    goal.battle.self_state = true;
    let s1_trauma = goal
        .template_formula(ayuf, 1)
        .unwrap()
        .score(high_def, false, 0, false);
    assert!(
        s1_trauma > s1_norm * 1.4,
        "norm={s1_norm} trauma={s1_trauma}"
    );

    // 3. statComparisons 固定穿透（夏绿蒂 c1009 S3、史瑞杰思 c1034 S3、魔勒 c1104 S3）。
    goal.battle = Battle::default();
    goal.battle.template = true;
    assert!(
        (goal
            .template_formula(&db.heroes["c1009"], 3)
            .unwrap()
            .hit
            .unwrap()
            .pen
            - 1.0)
            .abs()
            < 1e-6
    );
    assert!(
        (goal
            .template_formula(&db.heroes["c1034"], 3)
            .unwrap()
            .hit
            .unwrap()
            .pen
            - 1.0)
            .abs()
            < 1e-6
    );
    assert!(
        (goal
            .template_formula(&db.heroes["c1104"], 3)
            .unwrap()
            .hit
            .unwrap()
            .pen
            - 0.7)
            .abs()
            < 1e-6
    );

    // 4. 夏绿蒂 (c1009) 自身有强化 +50% 增伤；索尔 (c1092) S1 目标有强化移除 +20%；汪达 (c3065/c4065) S1 标靶 +35%。
    let ch0 = goal
        .template_formula(&db.heroes["c1009"], 3)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.toggle(0);
    let ch1 = goal
        .template_formula(&db.heroes["c1009"], 3)
        .unwrap()
        .score(s, false, 0, false);
    assert!((ch1 / ch0 - 1.5 * 1.5).abs() < 0.02, "ch0={ch0} ch1={ch1}");

    goal.battle = Battle::default();
    goal.battle.template = true;
    let sol_no = goal
        .template_formula(&db.heroes["c1092"], 1)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.toggle(9); // 目标防御提升 = 有强化
    let sol_buf = goal
        .template_formula(&db.heroes["c1092"], 1)
        .unwrap()
        .score(s, false, 0, false);
    assert!(sol_buf < sol_no, "sol_no={sol_no} sol_buf={sol_buf}");

    for id in ["c3065", "c4065"] {
        goal.battle = Battle::default();
        goal.battle.template = true;
        let w0 = goal
            .template_formula(&db.heroes[id], 1)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.toggle(10); // 标靶（自身自带 15% 增伤 × 技能 +35%）
        let w1 = goal
            .template_formula(&db.heroes[id], 1)
            .unwrap()
            .score(s, false, 0, false);
        assert!((w1 / w0 - 1.15 * 1.35).abs() < 0.02, "{id} w0={w0} w1={w1}");
    }

    // 5. 叠层增伤（爱德华 c1134、休塔尔克 c1174、暗法骑 c2070）、叠层穿透（风纪艾莉雅 c2129）。
    for (id, per, max) in [("c1134", 0.20, 3u8), ("c1174", 0.30, 3), ("c2070", 0.20, 3)] {
        goal.battle = Battle::default();
        goal.battle.template = true;
        let b0 = goal
            .template_formula(&db.heroes[id], 3)
            .unwrap()
            .score(s, false, 0, false);
        goal.battle.stacks = Some(max);
        let bm = goal
            .template_formula(&db.heroes[id], 3)
            .unwrap()
            .score(s, false, 0, false);
        let base_inc = if id == "c2070" { 0.001125 * s[3] } else { 0. };
        let expected = (1. + base_inc + per * f64::from(max)) / (1. + base_inc);
        assert!(
            (bm / b0 - expected).abs() < 0.01,
            "{id} b0={b0} bm={bm} exp={expected}"
        );
    }
    goal.battle = Battle::default();
    goal.battle.template = true;
    let a0 = goal
        .template_formula(&db.heroes["c2129"], 3)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.stacks = Some(2);
    let a2 = goal
        .template_formula(&db.heroes["c2129"], 3)
        .unwrap()
        .score(s, false, 0, false);
    assert!(a2 > a0 * 2.0, "a0={a0} a2={a2}");

    // 6. 梅铃 (c1191) S2 热情叠层；蕾诺娅 (c1193) S2 镇魂子弹；红丸 (c1146) S1/S2 多重结界。
    goal.battle = Battle::default();
    goal.battle.template = true;
    let m0 = goal
        .template_formula(&db.heroes["c1191"], 2)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.stacks = Some(2);
    let m2 = goal
        .template_formula(&db.heroes["c1191"], 2)
        .unwrap()
        .score(s, false, 0, false);
    assert!((m2 / m0 - 2.4).abs() < 0.01, "m0={m0} m2={m2}");

    goal.battle = Battle::default();
    goal.battle.template = true;
    let r0 = goal
        .template_formula(&db.heroes["c1193"], 2)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.stacks = Some(5);
    let r5 = goal
        .template_formula(&db.heroes["c1193"], 2)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.stacks = Some(10);
    let r10 = goal
        .template_formula(&db.heroes["c1193"], 2)
        .unwrap()
        .score(s, false, 0, false);
    assert!((r5 / r0 - 6.0).abs() < 0.01, "r0={r0} r5={r5}");
    assert!((r10 / r0 - 12.0).abs() < 0.01, "r0={r0} r10={r10}");

    goal.battle = Battle::default();
    goal.battle.template = true;
    let be0 = goal
        .template_formula(&db.heroes["c1146"], 1)
        .unwrap()
        .score(s, false, 0, false);
    let be2_0 = goal
        .template_formula(&db.heroes["c1146"], 2)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.self_state = true;
    let be1 = goal
        .template_formula(&db.heroes["c1146"], 1)
        .unwrap()
        .score(s, false, 0, false);
    let be2_1 = goal
        .template_formula(&db.heroes["c1146"], 2)
        .unwrap()
        .score(s, false, 0, false);
    assert!((be1 / be0 - 1.3).abs() < 0.01);
    assert!(be2_1 > be2_0 * 1.4);

    // 7. 专属状态：赤月海斯特 (c2039) 血气、末日萝菲 (c2019) 战神、克萝爱 (c1049) 魔法钉、
    //    赫尔赛蒂 (c1153) / 执行官维德瑞 (c2007) 满专注、ae-GISELLE (c1138) 目标当前生命。
    goal.battle = Battle::default();
    goal.battle.template = true;
    let h0 = goal
        .template_formula(&db.heroes["c2039"], 3)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.self_state = true;
    let h1 = goal
        .template_formula(&db.heroes["c2039"], 3)
        .unwrap()
        .score(s, false, 0, false);
    assert!((h1 / h0 - 2.0).abs() < 0.01);

    goal.battle = Battle::default();
    goal.battle.template = true;
    let ar0 = goal
        .template_formula(&db.heroes["c2019"], 3)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.self_state = true;
    let ar1 = goal
        .template_formula(&db.heroes["c2019"], 3)
        .unwrap()
        .score(s, false, 0, false);
    assert!(ar1 > ar0 * 1.8);

    goal.battle = Battle::default();
    goal.battle.template = true;
    let c0 = goal
        .template_formula(&db.heroes["c1049"], 1)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.target_state = true;
    let c1 = goal
        .template_formula(&db.heroes["c1049"], 1)
        .unwrap()
        .score(s, false, 0, false);
    assert!((c1 / c0 - 1.3).abs() < 0.01);

    goal.battle = Battle::default();
    goal.battle.template = true;
    let hs0 = goal
        .template_formula(&db.heroes["c1153"], 3)
        .unwrap()
        .score(s, false, 0, false);
    let av0 = goal
        .template_formula(&db.heroes["c2007"], 3)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.full_spirit = true;
    let hs1 = goal
        .template_formula(&db.heroes["c1153"], 3)
        .unwrap()
        .score(s, false, 0, false);
    let av1 = goal
        .template_formula(&db.heroes["c2007"], 3)
        .unwrap()
        .score(s, false, 0, false);
    assert!((hs1 / hs0 - 2.0).abs() < 0.01);
    assert!((av1 / av0 - 1.40 / 1.15).abs() < 0.01);

    goal.battle = Battle::default();
    goal.battle.template = true;
    let gi_full = goal
        .template_formula(&db.heroes["c1138"], 1)
        .unwrap()
        .score(s, false, 0, false);
    goal.battle.lost_hp = Some(100);
    let gi_low = goal
        .template_formula(&db.heroes["c1138"], 1)
        .unwrap()
        .score(s, false, 0, false);
    assert!((gi_full / gi_low - 1.2).abs() < 0.01);

    // 8. 其余属性叠层英雄（兰蒂/璐璐卡/悟空/利纳柯/黎洁特/暗法/卡瓦娜/薇薇安/海蒂/孤狼沛伊拉/费莉丝/穆卡察/萝里娜/奇奇拉特/潘尼罗佩/斯坦）。
    for id in [
        "c1082", "c1109", "c1161", "c1168", "c2050", "c2086", "c2088", "c2109", "c2125", "c2186",
        "c3005", "c4005", "c3033", "c3035", "c4035", "c3084", "c3125", "c3155",
    ] {
        goal.battle = Battle::default();
        goal.battle.template = true;
        assert!(
            mechanics(id, 1, goal.battle)
                .iter()
                .any(|m| matches!(m, Mechanic::StackStats { .. })),
            "{id} missing StackStats"
        );
    }
    // 确保全局叠层不遮蔽具体技能机制。
    assert!(
        mechanics("c1082", 1, goal.battle)
            .iter()
            .any(|m| matches!(m, Mechanic::TargetLostHpRate { .. }))
    );
    assert!(
        mechanics("c2050", 3, goal.battle)
            .iter()
            .any(|m| matches!(m, Mechanic::TargetDebuffs { .. }))
    );
    assert!(
        mechanics("c1161", 3, goal.battle)
            .iter()
            .any(|m| matches!(m, Mechanic::StatDiff { .. }))
    );
    assert!(
        mechanics("c2007", 3, goal.battle)
            .iter()
            .any(|m| matches!(m, Mechanic::TargetElement { .. }))
    );
    assert!(
        mechanics("c2007", 3, goal.battle)
            .iter()
            .any(|m| matches!(m, Mechanic::FullResource { .. }))
    );
}

#[test]
fn stat_difference_direction_base_and_cap_match_damage() {
    let db = Catalog::embedded().unwrap();
    let stats = [5100., 12000., 900., 250., 100., 250., 0., 0., 0.];
    for (id, stat, own_higher, base, rate, cap) in [
        ("c1128", 0, true, 0., 0.000213, 1.),
        ("c2080", 0, true, 0., 0.000117, 0.70),
        ("c1161", 0, true, 0., 0.000175, 0.70),
        ("c1108", 1, false, 0., 0.0001, 0.70),
        ("c1158", 1, false, 0., 0.00005, 0.70),
        ("c5089", 1, false, 0., 0.0000625, 1.),
        ("c2082", 3, true, 0.50, 0.0025, 1.),
        ("c3133", 3, true, 0.30, 0.003, 0.70),
        ("c5046", 3, true, 0.50, 0.00296, 1.),
    ] {
        let mut goal = Goal::default();
        goal.battle.template = true;
        let hero = &db.heroes[id];
        let m = mechanics(id, 3, goal.battle)
            .into_iter()
            .find(|m| matches!(m, Mechanic::StatDiff { .. }))
            .unwrap();
        let mut s = stats;
        s[stat] = 20000.;
        let original = goal.template_formula(hero, 3).unwrap().hit.unwrap();
        for delta in [None, Some(-100), Some(0), Some(100), Some(20000)] {
            let target = delta.map(|d| (20000_i32 - if own_higher { d } else { -d }) as u32);
            let effect = m.stat_effect(s, target).unwrap();
            let expected = (base + rate * f64::from(delta.unwrap_or(0).max(0))).min(cap);
            assert!((effect.value - expected).abs() < 1e-9, "{id} {delta:?}");
            assert_eq!(effect.remaining == 0., expected == cap);
            let mut hit = original;
            goal.battle.target_stat = target;
            apply_mechanics(id, 3, goal.battle, s, &mut hit);
            let actual = if matches!(id, "c1161" | "c1108" | "c1158") {
                hit.increase.0[4] - original.increase.0[4]
            } else {
                hit.pen
            };
            assert!((actual - expected).abs() < 1e-9, "{id} {delta:?}");
        }
    }
}

#[test]
fn conditional_hits_use_the_selected_target_and_focus() {
    let db = Catalog::embedded().unwrap();
    let mut goal = Goal::default();
    goal.battle.template = true;
    let hit = |id: &str, slot, b| {
        let mut h = goal
            .template_formula(&db.heroes[id], slot)
            .unwrap()
            .hit
            .unwrap();
        apply_mechanics(id, slot, b, [0.; 9], &mut h);
        h
    };
    for id in ["c1009", "c1034", "c1104"] {
        assert!(hit(id, 3, goal.battle).pen > 0.);
        assert_eq!(
            hit(
                id,
                3,
                Battle {
                    secondary_target: true,
                    ..goal.battle
                }
            )
            .pen,
            0.
        );
    }
    for id in ["c3143", "c4143"] {
        let boss = hit(
            id,
            3,
            Battle {
                target_state: true,
                ..goal.battle
            },
        );
        assert!((boss.increase.0[4] - hit(id, 3, goal.battle).increase.0[4] - 0.1).abs() < 1e-9);
    }
    for (id, slot) in [("c1006", 2), ("c1069", 3)] {
        assert_eq!(hit(id, slot, goal.battle).pen, 0.3);
        assert_eq!(
            hit(
                id,
                slot,
                Battle {
                    self_state: true,
                    ..goal.battle
                }
            )
            .pen,
            0.6
        );
    }
    for (count, expected) in [(None, 0.5), (Some(0), 0.3), (Some(4), 0.7), (Some(10), 1.)] {
        let h = hit(
            "c1072",
            3,
            Battle {
                flags: (1 << 8) | (1 << 10),
                target_debuffs: count,
                ..goal.battle
            },
        );
        assert!((h.pen - expected).abs() < 1e-9);
    }
    let full = Battle {
        full_spirit: true,
        ..goal.battle
    };
    assert_eq!(hit("c1101", 2, full).bonus.0[1], 0.15);
    assert_eq!(hit("c1020", 3, full).rate, 1.25);
    for (lost, rate, hp) in [(25, 0.6, 0.05), (26, 1., 0.08)] {
        let h = hit(
            "c1013",
            3,
            Battle {
                self_lost_hp: Some(lost),
                ..goal.battle
            },
        );
        assert_eq!((h.rate, h.bonus.0[1]), (rate, hp));
    }
    let other = Battle {
        alternate_attack: true,
        ..goal.battle
    };
    for id in ["c1008", "c1161", "c5016", "c5110", "c6008"] {
        assert_eq!(hit(id, 1, other).single, id != "c1008", "{id}");
        assert_eq!(hit(id, 1, goal.battle).single, id == "c1008", "{id}");
    }
    assert_eq!(hit("c1135", 1, other).pen, 0.);
    assert_eq!(hit("c1141", 1, other).rate, 1.);
    assert_eq!(hit("c1183", 1, other).bonus.0[1], 0.16);
    for focus in 0..=5 {
        let h = hit(
            "c1004",
            1,
            Battle {
                focus: Some(focus),
                ..goal.battle
            },
        );
        assert_eq!(
            (h.rate, h.pen),
            if focus >= 2 { (1.2, 0.2) } else { (0.9, 0.) }
        );
    }
}

#[test]
fn shared_effects_modify_expected_damage_without_changing_forced_hits() {
    let db = Catalog::embedded().unwrap();
    let goal = Goal::default();
    let mut f = goal.template_formula(&db.heroes["c1001"], 1).unwrap();
    let stats = [3000., 14000., 1100., 200., 50., 250., 0., 0., 3.];
    let dmg = |b: Battle| Formula { b, ..f }.score(stats, false, 0, false);
    let base = Battle {
        template: true,
        ..Battle::default()
    };
    let crit = Battle { hit: 1, ..base };
    let missed = Battle { hit: 4, ..base };
    assert_eq!(
        dmg(Battle {
            crit_up: true,
            ..base
        }),
        dmg(crit)
    );
    assert!(
        dmg(Battle {
            crit_resist_up: true,
            ..base
        }) < dmg(base)
    );
    assert_eq!(
        dmg(Battle {
            crit_resist_up: true,
            sleeping: true,
            evasion_up: true,
            ..base
        }),
        dmg(crit)
    );
    // 睡眠降低目标 100% 暴击抗性；叠加 50% 暴抗增益后净降 50% 暴抗，15% 暴击率变为 65%。
    let low_crit = [3000., 14000., 1100., 200., 15., 250., 0., 0., 3.];
    let low_dmg = |b: Battle| Formula { b, ..f }.score(low_crit, false, 0, false);
    assert!(
        low_dmg(Battle {
            sleeping: true,
            ..base
        }) == low_dmg(crit)
    );
    assert!(
        low_dmg(Battle {
            crit_resist_up: true,
            sleeping: true,
            ..base
        }) > low_dmg(base)
            && low_dmg(Battle {
                crit_resist_up: true,
                sleeping: true,
                ..base
            }) < low_dmg(crit)
    );
    // 显式指定目标弱化数 > 0 时触发愤怒套，指定为 0 时不触发。
    let rage_dmg = |b: Battle| Formula { b, ..f }.score(stats, false, 0, true);
    assert!(
        rage_dmg(Battle {
            target_debuffs: Some(1),
            ..base
        }) > rage_dmg(base)
    );
    assert_eq!(
        rage_dmg(Battle {
            stunned: true,
            target_debuffs: Some(0),
            ..base
        }),
        rage_dmg(base)
    );
    assert_eq!(
        dmg(Battle {
            blind: true,
            evasion_up: true,
            ..base
        }),
        dmg(missed)
    );
    assert_eq!(
        dmg(Battle {
            blind: true,
            hit_up: true,
            ..base
        }),
        dmg(base)
    );
    assert!(
        dmg(Battle {
            evasion_up: true,
            ..base
        }) < dmg(base)
    );
    assert_eq!(
        dmg(Battle {
            crit_resist_up: true,
            evasion_up: true,
            ..crit
        }),
        dmg(crit)
    );
    let pen = Battle {
        penetration_up: true,
        ..base
    };
    assert_eq!(pen.armor_factor(0., false, true), 0.50);
    assert_eq!(pen.armor_factor(0., false, false), 0.75);
    assert_eq!(
        Battle {
            penetration_resist_up: true,
            ..pen
        }
        .armor_factor(0., false, true),
        0.75
    );
    assert_eq!(
        Battle {
            penetration_resist_up: true,
            pen_resist: 50,
            ..pen
        }
        .armor_factor(0.7, true, true),
        1.
    );
    assert_eq!(
        dmg(Battle {
            stealth: true,
            ..base
        }),
        dmg(base)
    );
    f.hit.as_mut().unwrap().single = false;
    let area = |b: Battle| Formula { b, ..f }.score(stats, false, 0, false);
    assert_eq!(
        area(Battle {
            stealth: true,
            reduction: 20,
            ..base
        }),
        area(Battle {
            reduction: 50,
            ..base
        })
    );
    let mut states = base;
    for n in [19, 23, 24, 25] {
        states.toggle(n);
    }
    assert!(states.target_shield && states.taunted && states.stunned && states.sleeping);
    assert_eq!(default_debuff_count(states), 3);
    assert!(states.has_target_buff());
    let saved: Battle = serde_json::from_str(&serde_json::to_string(&states).unwrap()).unwrap();
    assert_eq!(saved, states);
    states.clear_effects(&TARGET_EFFECTS);
    assert_eq!(states, base);
}
