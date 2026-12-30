use super::*;
use crate::gear::battle::Mechanic;

fn set_chip_by_key(key: &str, suffix: &str, color: iced::Color) -> Option<Item> {
    let i = SETS.iter().position(|s| s.0 == key)?;
    Some(set_chip(i, format!("{}{suffix}", SETS[i].1), color))
}

fn bespoke_rows(hero: &Hero) -> Vec<Item> {
    let words = |s: &str| label(s, epic::TEXT);
    let info = |name: &str, items: Vec<Item>| line(name, items, None);
    if !hero.crit {
        return vec![info(
            "无法暴击",
            vec![
                stat(4, "暴击"),
                stat(5, "暴伤"),
                label("按溢出扣分", PENALTY),
            ],
        )];
    }
    match hero.id.as_str() {
        "c5019" => {
            let hp = hero.stat_threshold().expect("青血演舞萝菲有生命门槛").1;
            vec![
                info("回合开始", vec![words("消耗当前生命值的 40%")]),
                info(
                    "满血触发",
                    vec![
                        words(&format!("生命达 {} 时", grouped(hp as u64))),
                        words("获得全部 5 项强化"),
                    ],
                ),
                pair("其中包含", "暴击 +50%".into(), "暴伤 +70%".into()),
                torrent_warning(),
            ]
        }
        "c2016" => vec![info(
            "心理阴影",
            vec![words("生效前防御力达标"), words("攻击力和速度提升效果翻倍")],
        )],
        "c2129" => vec![
            info("S3、体罚", vec![words("命中必暴")]),
            info("普通 S1", vec![words("按面板暴击率计算")]),
            info(
                "被动效果",
                vec![
                    words("每 10,000 点"),
                    stat(1, "最大生命值"),
                    stat(7, "效果抗性 +65%"),
                ],
            ),
        ],
        "c1019" | "c2131" => vec![
            info(
                "战斗开始",
                vec![stat(1, "最大生命值的 8%"), words("转为"), stat(0, "攻击力")],
            ),
            if hero.id == "c1019" {
                info("命中必暴", vec![stat(5, "暴击伤害有效")])
            } else {
                info(
                    "治疗效果",
                    vec![words("随"), stat(1, "最大生命值"), words("提升")],
                )
            },
        ],
        "c2048" => vec![info(
            "战斗开始",
            vec![
                words("每 1 点"),
                stat(6, "效果命中"),
                words("转为 9 点"),
                stat(0, "攻击力"),
            ],
        )],
        "c1179" => vec![
            info(
                "恢复限制",
                vec![words("无法恢复生命值"), words("吸血套无收益")],
            ),
            info("烧伤激爆", vec![stat(0, "攻击"), stat(6, LABELS[6])]),
            info("暴击收益", vec![words("仅影响直接伤害")]),
        ],
        "c3032" => vec![info(
            "发动夹攻",
            vec![
                words("全队速攻值提升 25%"),
                words("额外奖励"),
                stat(8, "夹攻率"),
            ],
        )],
        "c2128" => vec![
            info(
                "战斗开始",
                vec![
                    stat(0, "攻击力的 40%"),
                    words("额外转为"),
                    stat(2, "防御力"),
                ],
            ),
            info(
                "自身效果",
                vec![words("攻击力不减少"), words("不受强化效果和弱化效果影响")],
            ),
        ],
        "c3123" | "c4123" => vec![
            info(
                "战斗开始",
                vec![words("后排队友获得自身"), stat(7, "效果抗性的 100%")],
            ),
            info("自身效果", vec![words("自身效果抗性不变")]),
        ],
        "c2185" => vec![
            info(
                "里安娜",
                vec![stat(3, "速度的 30%"), words("转为"), stat(6, "效果命中")],
            ),
            info(
                "路西艾拉",
                vec![
                    stat(3, "速度的 30%"),
                    words("转为"),
                    stat(5, "暴伤"),
                    words("最高 350%"),
                ],
            ),
        ],
        "c2181" => vec![
            info("斗神", vec![words("自身所有能力值翻倍")]),
            info(
                "决斗圣域",
                vec![words("所有英雄不应用"), words("强化效果和弱化效果")],
            ),
        ],
        "c2188" => vec![
            info(
                "超越者",
                vec![words("暴击率、暴击伤害提升至最高"), words("默认优先防御")],
            ),
            info("常态 S1", vec![words("主段按实际面板计算")]),
        ],
        "c3121" => vec![
            info("S3", vec![words("命中必暴")]),
            info("S1", vec![words("按面板暴击率计算")]),
        ],
        "c1119" => vec![info("S1、S3", vec![words("自带 50%"), stat(4, "暴击率")])],
        "c1133" => vec![
            info("先手计分", vec![stat(3, "速度"), stat(6, LABELS[6])]),
            info("神威 S1", vec![words("自带 50%"), stat(4, "暴击率")]),
            info("S3", vec![words("无法暴击")]),
        ],
        _ if hero.crit_damage_only => vec![info(
            "命中必暴",
            vec![stat(5, "暴伤有效"), label("暴击率按溢出扣分", PENALTY)],
        )],
        _ => Vec::new(),
    }
}

fn passive_row(hero: &Hero) -> Option<Item> {
    let mut items = Vec::new();
    for (i, &v) in hero.passive.iter().enumerate() {
        if v.abs() < 0.01 {
            continue;
        }
        let sign = if v > 0. { "+" } else { "" };
        items.push(stat(i, format!("{} {sign}{}", LABELS[i], short_percent(v))));
    }
    if items.is_empty() {
        return None;
    }
    items.push(label("已计入面板", epic::MUTED));
    Some(line("常驻被动", items, None))
}

fn stat_diff_row(hero: &Hero) -> Option<Item> {
    let list = gear::battle::mechanics(&hero.id, 3, Default::default());
    for m in list {
        if let Mechanic::StatDiff {
            stat: idx,
            self_higher,
            pen_per,
            max_pen,
            max_inc,
            ..
        } = m
            && idx < LABELS.len()
        {
            let dir = if self_higher {
                "高于目标"
            } else {
                "低于目标"
            };
            let cap = if pen_per > 0. {
                format!("S3 最高穿透 {}", short_percent(max_pen * 100.))
            } else {
                format!("S3 最高增伤 {}", short_percent(max_inc * 100.))
            };
            return Some(line(
                "属性差值",
                [
                    stat(idx, format!("{}{dir}", LABELS[idx])),
                    label(cap, epic::GOLD),
                ],
                None,
            ));
        }
    }
    None
}

fn stack_stats_row(hero: &Hero) -> Option<Item> {
    let list = gear::battle::mechanics(&hero.id, 1, Default::default());
    for m in list {
        if let Mechanic::StackStats {
            atk,
            hp,
            def,
            spd,
            max,
            ..
        } = m
        {
            let mut items = Vec::new();
            for (idx, delta) in [(0usize, atk), (1, hp), (2, def), (3, spd)] {
                if delta.abs() < 1e-6 {
                    continue;
                }
                let pct = short_percent(delta * 100.);
                let sign = if delta > 0. { "+" } else { "" };
                items.push(stat(idx, format!("{} {sign}{pct}", LABELS[idx])));
            }
            if !items.is_empty() {
                items.push(label(format!("每层 · 最多 {max} 层"), epic::MUTED));
                return Some(line("战斗叠层", items, None));
            }
        }
    }
    None
}

fn scaling_row(hero: &Hero) -> Option<Item> {
    // 聚合 S1/S2/S3 的伤害、追加、治疗、护盾成长属性，避免同属性重复多行。
    let mut groups: [(usize, Vec<&'static str>); 4] = [
        (1, Vec::new()),
        (2, Vec::new()),
        (3, Vec::new()),
        (0, Vec::new()),
    ];
    for clause in hero.evidence.split('、') {
        let Some(rest) = clause
            .strip_prefix("S1")
            .or_else(|| clause.strip_prefix("S2"))
            .or_else(|| clause.strip_prefix("S3"))
        else {
            continue;
        };
        let Some((kind_str, stat_str)) = rest.split_once('随') else {
            continue;
        };
        let Some(stat_name) = stat_str.strip_suffix("成长") else {
            continue;
        };
        let kind = match kind_str {
            "伤害加成" => "伤害",
            "额外伤害" => "追加",
            "生命恢复" => "治疗",
            "防护罩" => "护盾",
            _ => continue,
        };
        let slot = match stat_name {
            "最大生命值" => 0,
            "防御力" => 1,
            "速度" => 2,
            "攻击力" => 3,
            _ => continue,
        };
        // c2131 已在专属说明里写了生命治疗成长，避免重复。
        if hero.id == "c2131" && slot == 0 && kind == "治疗" {
            continue;
        }
        if !groups[slot].1.contains(&kind) {
            groups[slot].1.push(kind);
        }
    }
    let active: Vec<_> = groups
        .into_iter()
        .filter(|(_, ks)| !ks.is_empty())
        .collect();
    if active.is_empty() {
        return None;
    }
    let mut items = Vec::new();
    for (pos, (idx, kinds)) in active.into_iter().enumerate() {
        if pos > 0 {
            items.push(vertical_divider());
        }
        items.push(stat(idx, LABELS[idx]));
        items.push(label(format!("提升{}", kinds.join("·")), epic::MUTED));
    }
    Some(line("技能成长", items, None))
}

fn trait_rows(hero: &Hero) -> Vec<Item> {
    let mut rows = Vec::new();
    let clauses: Vec<&str> = hero.evidence.split('、').collect();
    let has = |needle: &str| clauses.iter().any(|&c| c == needle);
    if has("暴击触发额外回合") {
        rows.push(line(
            "暴击触发",
            [stat(4, "暴击"), label("触发额外回合", epic::TEXT)],
            None,
        ));
    }
    if has("异常伤害重视攻击，不计双暴乘区") && hero.id != "c1179" && hero.crit {
        let mut items = vec![label("侧重", epic::TEXT), stat(0, LABELS[0])];
        if !hero.avoid_sets.iter().any(|s| s == "HitSet") {
            items.push(stat(6, LABELS[6]));
        }
        items.push(label("不吃双暴", epic::MUTED));
        rows.push(line("异常输出", items, None));
    }
    if has("固定追加不乘双暴") {
        rows.push(line(
            "固定追加",
            [
                label("追加固定伤害", epic::TEXT),
                label("不吃双暴", epic::MUTED),
            ],
            None,
        ));
    }
    if has("额外伤害随防御力提升，无需双暴") {
        rows.push(line(
            "防御固伤",
            [stat(2, "防御提升额外伤害"), label("无需双暴", epic::MUTED)],
            None,
        ));
    }
    if has("伤害转治疗随输出受益") {
        rows.push(line(
            "伤害转疗",
            [label("治疗量随输出同步受益", epic::TEXT)],
            None,
        ));
    }
    if has("反击重视承伤") {
        rows.push(line(
            "反击承伤",
            [
                label("兼顾", epic::TEXT),
                stat(1, LABELS[1]),
                stat(2, LABELS[2]),
            ],
            None,
        ));
    }
    if has("伤害分配重视生存") {
        rows.push(line(
            "分伤承伤",
            [
                label("分担伤害，优先", epic::TEXT),
                stat(1, LABELS[1]),
                stat(2, LABELS[2]),
            ],
            None,
        ));
    }
    if has("单次限伤，偏向尽快行动") {
        rows.push(line(
            "单次限伤",
            [
                label("优先", epic::TEXT),
                stat(3, "速度"),
                label("加快循环", epic::TEXT),
            ],
            None,
        ));
    }
    if has("追击重视循环，不重复累计同槽倍率") {
        rows.push(line(
            "追击循环",
            [label("高频追加，重视出手循环", epic::TEXT)],
            None,
        ));
    }
    if has("高抗配置重视效果抗性") {
        rows.push(line(
            "高抗配置",
            [label("优先保证", epic::TEXT), stat(7, "效果抗性")],
            None,
        ));
    }
    if has("夹攻触发全体攻击与全队拉条") {
        rows.push(line(
            "发动夹攻",
            [label("触发全体攻击与全队拉条", epic::TEXT)],
            None,
        ));
    }
    rows
}

fn set_synergy_row(hero: &Hero) -> Option<Item> {
    let clauses: Vec<&str> = hero.evidence.split('、').collect();
    let pursuit = clauses.iter().any(|c| c.contains("推荐追击套"));
    let weak_85 = clauses
        .iter()
        .any(|c| c.contains("概率 85%") && c.contains("推荐弱化套"));
    let weak_cc = !weak_85 && clauses.iter().any(|c| c.contains("推荐弱化套"));
    let warfare = clauses.iter().any(|c| c.contains("推荐开战套"));

    let mut entries: Vec<(&'static str, &'static str)> = Vec::new();
    if pursuit {
        entries.push(("PursuitSet", "自带额外伤害，高分优选"));
    }
    if weak_85 {
        entries.push(("WeakeningSet", "85% 概率可补满至 100%"));
    } else if weak_cc {
        entries.push(("WeakeningSet", "提高硬控触发概率"));
    }
    if warfare {
        entries.push(("WarfareSet", "S3 开局冷却，加快启动"));
    }
    if entries.is_empty() {
        return None;
    }
    let mut items = Vec::new();
    if entries.len() == 1 {
        let (key, reason) = entries[0];
        if let Some(chip) = set_chip_by_key(key, "套", epic::GOLD) {
            items.push(chip);
        }
        items.push(label(reason, epic::TEXT));
    } else {
        for (idx, (key, _)) in entries.iter().enumerate() {
            if idx > 0 {
                items.push(vertical_divider());
            }
            if let Some(chip) = set_chip_by_key(key, "套", epic::GOLD) {
                items.push(chip);
            }
        }
        items.push(label("机制契合，高分优选", epic::TEXT));
    }
    Some(line("套装契合", items, None))
}

pub(super) fn penetration_avoid_reason(hero: &Hero) -> (&'static str, &'static str) {
    let passive_pen = gear::skills::get(hero, 2).is_some_and(|skill| {
        skill.description.contains("攻击时") && skill.description.contains("防御力穿透")
    });
    if passive_pen {
        return ("被动自带百穿，无收益", "被动自带百穿");
    }
    let mut pen_slots = [false; 3];
    let mut partial_single = [false; 3];
    for skill in &hero.mechanics {
        let Some(idx) = skill["slot"]
            .as_u64()
            .and_then(|s| s.checked_sub(1))
            .and_then(|s| usize::try_from(s).ok())
            .filter(|&i| i < 3)
        else {
            continue;
        };
        let multi = gear::skills::get(hero, idx as u8 + 1).is_some_and(|s| s.multi_target);
        let mut has_full_pen = false;
        let mut has_non_pen = false;
        for variant in skill["variants"].as_array().into_iter().flatten() {
            let dmg = &variant["damage"];
            let att = dmg["attRate"].as_f64().unwrap_or(0.);
            let has_bonus = dmg["bonusAtt"]
                .as_object()
                .is_some_and(|m| m.values().any(|v| v.as_f64().unwrap_or(0.) != 0.));
            if att == 0. && !has_bonus {
                continue;
            }
            if dmg["isAoe"].as_bool().unwrap_or(false) || multi {
                continue;
            }
            if dmg["defPen"].as_f64().unwrap_or(0.) >= 1. {
                has_full_pen = true;
            } else {
                has_non_pen = true;
            }
        }
        pen_slots[idx] = has_full_pen;
        partial_single[idx] = has_full_pen && has_non_pen;
    }
    match pen_slots {
        [true, false, true] => ("S1/S3 自带百穿，无收益", "S1/S3 自带百穿"),
        [true, true, true] => ("技能自带百穿，无收益", "技能自带百穿"),
        [true, false, false] if partial_single[0] => ("常态 S1 自带百穿", "常态 S1 自带百穿"),
        [true, false, false] => ("S1 自带百穿，无收益", "S1 自带百穿"),
        [false, false, true] => ("S3 自带百穿，无收益", "S3 自带百穿"),
        [false, true, false] => ("S2 自带百穿，无收益", "S2 自带百穿"),
        [true, true, false] => ("S1/S2 自带百穿，无收益", "S1/S2 自带百穿"),
        [false, true, true] => ("S2/S3 自带百穿，无收益", "S2/S3 自带百穿"),
        _ if gear::skills::get(hero, 1).is_some_and(|s| s.description.contains("防御力穿透")) => {
            ("强化 S1 自带百穿，无收益", "强化 S1 自带百穿")
        }
        _ => ("无单体攻击，无法触发", "无单体攻击"),
    }
}

pub(super) fn hit_avoid_reason(hero: &Hero) -> (&'static str, &'static str) {
    let mut ignore_er_strip = false;
    let mut ignore_er_debuff = false;
    let mut has_pushback = false;
    let mut has_strip_dur = false;
    let mut has_cd_inc = false;
    let mut conditional_ignore_er = false;

    for slot in 1..=3u8 {
        let Some(skill) = gear::skills::get(hero, slot) else {
            continue;
        };
        let desc = skill.description.as_str();
        let mut slot_unconditional_ignore = false;
        for sentence in desc.split(['\n', '。']) {
            if !sentence.contains("无视效果抗性") {
                continue;
            }
            if sentence.contains("专注力") || sentence.contains("防护罩") {
                conditional_ignore_er = true;
            } else {
                slot_unconditional_ignore = true;
                if desc.contains("解除全体敌人") || desc.contains("解除目标") {
                    ignore_er_strip = true;
                }
                if desc.contains("造成") {
                    ignore_er_debuff = true;
                }
            }
        }
        let enemy_push = desc.contains("使速攻值降低")
            || desc.contains("使目标速攻值降低")
            || desc.contains("使全体敌人速攻值降低");
        if enemy_push && !desc.contains("不受速攻值降低") && !slot_unconditional_ignore {
            has_pushback = true;
        }
        if desc.contains("强化效果减少") {
            has_strip_dur = true;
        }
        if desc.contains("技能冷却时间增加1回合") {
            has_cd_inc = true;
        }
    }

    if ignore_er_strip || ignore_er_debuff {
        return match (ignore_er_strip, ignore_er_debuff) {
            (true, true) => ("弱化/驱散无视抗性，无需效命", "弱化驱散无视抗性"),
            (true, false) => ("驱散无视抗性，无需效命", "驱散无视抗性"),
            (false, true) => ("弱化无视抗性，无需效命", "弱化无视抗性"),
            _ => unreachable!(),
        };
    }
    if has_pushback && has_strip_dur {
        return if conditional_ignore_er {
            ("仅推条减强，有盾无视抗性", "仅推条减强")
        } else {
            ("仅含推条减强，非主堆效命", "仅推条减强")
        };
    }
    if has_pushback {
        return if conditional_ignore_er {
            ("仅推条，满专注无视抗性", "仅含推条")
        } else {
            ("仅含推条，非主堆效命", "仅含推条")
        };
    }
    if has_cd_inc {
        return ("仅延长冷却，非主堆效命", "仅延长冷却");
    }
    ("无依赖效命的弱化/驱散", "无弱化")
}

fn avoid_sets_row(hero: &Hero) -> Option<Item> {
    if hero.id == "c5019" {
        return None;
    }
    let avoids: Vec<&str> = hero
        .avoid_sets
        .iter()
        .map(String::as_str)
        .filter(|&k| !(hero.id == "c1179" && k == "LifestealSet"))
        .collect();
    if avoids.is_empty() {
        return None;
    }
    if hero.id == "c2128" {
        let mut items = Vec::new();
        for key in ["ImmunitySet", "ResistSet", "ProtectionSet"] {
            if let Some(chip) = set_chip_by_key(key, "", AMBER) {
                items.push(chip);
            }
        }
        items.push(label("不受强化与弱化影响", epic::TEXT));
        return Some(line("套装提醒", items, None));
    }
    if avoids.len() == 1 {
        let key = avoids[0];
        let reason = match key {
            "HitSet" => hit_avoid_reason(hero).0,
            "PenetrationSet" => penetration_avoid_reason(hero).0,
            "CriticalSet" => "命中必暴，暴击率无收益",
            "TorrentSet" => "降低最大生命值，收益为负",
            "LifestealSet" => "无法恢复生命，收益为负",
            _ => "与技能机制不契合",
        };
        let mut items = Vec::new();
        if let Some(chip) = set_chip_by_key(key, "套", AMBER) {
            items.push(chip);
        }
        items.push(label(reason, epic::TEXT));
        return Some(line("套装提醒", items, None));
    }
    let mut items = Vec::new();
    for &key in &avoids {
        if let Some(chip) = set_chip_by_key(key, "", AMBER) {
            items.push(chip);
        }
    }
    let reason = if avoids.contains(&"HitSet") && avoids.contains(&"PenetrationSet") {
        let (_, hit_short) = hit_avoid_reason(hero);
        let (_, pen_short) = penetration_avoid_reason(hero);
        if hit_short == "无弱化" && pen_short == "无单体攻击" {
            "无弱化且无单体攻击"
        } else {
            let text = if hit_short.ends_with("无视抗性") && pen_short == "无单体攻击" {
                format!("{hit_short}，且{pen_short}")
            } else {
                format!("{hit_short}，{pen_short}")
            };
            items.push(label(text, epic::TEXT));
            return Some(line("套装提醒", items, None));
        }
    } else if avoids.contains(&"HitSet") && avoids.contains(&"CriticalSet") {
        let (_, hit_short) = hit_avoid_reason(hero);
        if hit_short == "无弱化" {
            "无弱化且命中必暴"
        } else {
            items.push(label(format!("{hit_short}，命中必暴"), epic::TEXT));
            return Some(line("套装提醒", items, None));
        }
    } else {
        "与技能机制不契合"
    };
    items.push(label(reason, epic::TEXT));
    Some(line("套装提醒", items, None))
}

fn archetype_row(hero: &Hero) -> Item {
    let useful = Goal::default().effective_attributes(hero);
    match hero.recommended() {
        Style::Opener => {
            let mut items = vec![label("极限优先", epic::TEXT), stat(3, LABELS[3])];
            if useful[6] {
                items.push(label("兼顾", epic::MUTED));
                items.push(stat(6, LABELS[6]));
            } else {
                items.push(label("抢占首回合", epic::MUTED));
            }
            line("抢速定位", items, None)
        }
        Style::Control => line(
            "控制定位",
            [
                label("兼顾", epic::TEXT),
                stat(3, LABELS[3]),
                stat(6, LABELS[6]),
                label("稳定先手控场", epic::MUTED),
            ],
            None,
        ),
        Style::Disruptor => line(
            "干扰定位",
            [
                label("兼顾", epic::TEXT),
                stat(1, LABELS[1]),
                stat(2, LABELS[2]),
                stat(6, LABELS[6]),
                label("持续控场", epic::MUTED),
            ],
            None,
        ),
        Style::Support => line(
            "辅助定位",
            [
                label("主堆", epic::TEXT),
                stat(3, LABELS[3]),
                stat(1, LABELS[1]),
                stat(7, LABELS[7]),
                label("保轮转抗性", epic::MUTED),
            ],
            None,
        ),
        Style::Resist => line(
            "高抗定位",
            [
                label("优先", epic::TEXT),
                stat(7, LABELS[7]),
                label("搭配", epic::MUTED),
                stat(1, LABELS[1]),
                stat(2, LABELS[2]),
            ],
            None,
        ),
        Style::Tank => line(
            "承伤定位",
            [
                label("主堆", epic::TEXT),
                stat(1, LABELS[1]),
                stat(2, LABELS[2]),
                label("兼顾", epic::MUTED),
                stat(3, LABELS[3]),
            ],
            None,
        ),
        Style::Fast => line(
            "高速输出",
            [
                label("兼顾", epic::TEXT),
                stat(3, LABELS[3]),
                stat(0, LABELS[0]),
                label("与双暴", epic::MUTED),
            ],
            None,
        ),
        Style::Damage => line(
            "暴击输出",
            [
                label("满暴下优先", epic::TEXT),
                stat(0, LABELS[0]),
                stat(5, LABELS[5]),
            ],
            None,
        ),
        Style::Bruiser => line(
            "生命斗士",
            [
                label("围绕", epic::TEXT),
                stat(1, LABELS[1]),
                label("兼顾双暴与坦度", epic::MUTED),
            ],
            None,
        ),
        Style::Defense => line(
            "防御输出",
            [
                label("围绕", epic::TEXT),
                stat(2, LABELS[2]),
                label("兼顾输出与坦度", epic::MUTED),
            ],
            None,
        ),
        Style::Counter => line(
            "反击斗士",
            [
                label("半肉反击，兼顾", epic::TEXT),
                stat(1, LABELS[1]),
                stat(2, LABELS[2]),
                label("与输出", epic::MUTED),
            ],
            None,
        ),
        Style::Drain => line(
            "吸血续航",
            [
                label("依赖吸血，兼顾", epic::TEXT),
                stat(2, LABELS[2]),
                stat(7, LABELS[7]),
                label("与输出", epic::MUTED),
            ],
            None,
        ),
        Style::Attack => line(
            "纯攻定位",
            [
                label("专注", epic::TEXT),
                stat(0, LABELS[0]),
                label("不堆双暴属性", epic::MUTED),
            ],
            None,
        ),
        Style::BulkyAttack => line(
            "攻血坦打",
            [
                label("兼顾", epic::TEXT),
                stat(0, LABELS[0]),
                stat(1, LABELS[1]),
                label("确保持续输出", epic::MUTED),
            ],
            None,
        ),
    }
}

/// 为任意英雄生成结构化详细说明行（机制、被动、差值/叠层、成长、套装契合与提醒），
/// 按优先级去重并在必要时截断至 `max_rows` 行以保证紧凑不溢出。
pub(super) fn detail_rows(hero: &Hero, max_rows: usize) -> Vec<Item> {
    let mut rows = bespoke_rows(hero);
    if hero.id == "c5019" {
        rows.truncate(max_rows);
        return rows;
    }
    if let Some(row) = passive_row(hero) {
        rows.push(row);
    }
    if let Some(row) = stat_diff_row(hero) {
        rows.push(row);
    }
    if let Some(row) = stack_stats_row(hero) {
        rows.push(row);
    }
    if let Some(row) = scaling_row(hero) {
        rows.push(row);
    }
    // 机制特点最多取 2 条，避免次要说明挤占套装提示与高度预算。
    let traits = trait_rows(hero);
    rows.extend(traits.into_iter().take(2));
    if let Some(row) = set_synergy_row(hero) {
        rows.push(row);
    }
    if let Some(row) = avoid_sets_row(hero) {
        rows.push(row);
    }
    if rows.is_empty() {
        rows.push(archetype_row(hero));
    }
    rows.truncate(max_rows);
    rows
}
