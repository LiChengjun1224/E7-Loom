//! 主库未展开的形态与条件段。倍率以百里图鉴为准，补充库和 E7Calc heroes.ts 交叉核对。
use super::*;

pub fn form(hero: &Hero, n: u8) -> Option<(&'static str, &'static str)> {
    Some(match (hero.id.as_str(), n) {
        ("c2181", 1) => ("斗神", "神圣爆发"),
        ("c2181", 2) => ("斗神", "神之审判"),
        ("c1067", 1) => ("歌姬", "大家一起唱～"),
        ("c1067", 2) => ("歌姬", "高潮迭起"),
        ("c2188", 1) => ("超越者", "终焉之光"),
        ("c2188", 2) => ("超越者", "光明激流"),
        ("c2185", 1) => ("路西艾拉", "残月砍击"),
        ("c2185", 2) => ("路西艾拉", "追击刀刃"),
        _ => return None,
    })
}

pub(super) fn can_burn(hero: &Hero, n: u8, alt: bool) -> bool {
    if alt && hero.id == "c1067" {
        return false;
    }
    if matches!(hero.id.as_str(), "c2181" | "c2188") && n == 2 && !alt {
        return false;
    }
    skills::get(hero, n).is_some_and(|s| !s.burn.is_empty())
}

// 随机替换按各分支概率求均值；追加攻击保留主段并按发动概率加算。
pub(super) fn branches(id: &str, n: u8, variants: &[Value], field: &str) -> Vec<(f64, Hit)> {
    let read = |v: &Value| Hit::read_pair(id, v, field);
    match (id, n) {
        ("c1066" | "c1113", 1) | ("c3093", 1 | 2) => {
            let results: Vec<_> = variants
                .iter()
                .filter_map(|v| {
                    let selector = v["conditions"]
                        .as_array()?
                        .iter()
                        .find(|c| c["params"]["kind"] == "random")?;
                    Some((selector["params"]["probability"].as_f64()?, read(v)?))
                })
                .collect();
            if (results.iter().map(|x| x.0).sum::<f64>() - 1.).abs() < 1e-6 {
                return results;
            }
        }
        ("c2111" | "c2148", 1) => {
            let (tag, chance) = if id == "c2111" {
                ("conditional", if field == "damage" { 1. } else { 0.7 })
            } else {
                ("extra_attack", 0.4)
            };
            let find = |kind: &str| {
                variants
                    .iter()
                    .find(|v| v["tags"][0] == kind)
                    .and_then(read)
            };
            if let (Some(main), Some(extra)) = (find("normal"), find(tag)) {
                return vec![(1., main), (chance, extra)];
            }
        }
        _ => (),
    }
    Vec::new()
}

pub(super) fn resolve(
    hero: &Hero,
    n: u8,
    b: Battle,
    entry: &Entry,
    normal: Option<Hit>,
) -> Option<Hit> {
    let alt = b.alternate && form(hero, n).is_some();
    let power = |base: f64, gain: f64| if b.base { base } else { base * (1. + gain) };
    let direct = |rate, power, single| Hit {
        rate,
        power,
        single,
        pen: 0.,
        cd: 0.,
        extra: None,
        target_bonus: Scale([0.; 5]),
        target_spd_inc: 0.,
        crit: true,
        crush: true,
        bonus: Scale([0.; 5]),
        increase: Scale([0.; 5]),
    };
    let hp = |v| Scale([0., v, 0., 0., 0.]);
    let def = |v| Scale([0., 0., v, 0., 0.]);
    Some(match (hero.id.as_str(), n, alt) {
        ("c2181" | "c2188", 2, false) => return None,
        ("c2181", 1, true) => Hit {
            bonus: hp(0.06),
            extra: Some((hp(0.15), 0.7)),
            ..normal?
        },
        ("c2181", 2, true) => Hit {
            bonus: hp(if b.soulburn { 0.30 } else { 0.20 }),
            pen: 0.5,
            ..direct(if b.soulburn { 0.9 } else { 0.6 }, power(0.9, 0.4), true)
        },
        ("c1067", 1, _) => Hit {
            single: !alt,
            ..normal?
        },
        ("c2188", 1, false) => Hit {
            extra: Some((def(1.5), 0.7)),
            ..normal?
        },
        ("c2188", 1, true) => Hit {
            bonus: def(1.3),
            ..direct(1.2, power(0.9, 0.4), false)
        },
        ("c2188", 2, true) => Hit {
            bonus: def(1.85),
            pen: 0.7,
            ..direct(1.5, 1., false)
        },
        ("c2185", 1, true) => direct(1., power(0.95, 0.35), true),
        ("c2185", 2, true) => direct(if b.soulburn { 3. } else { 1.5 }, power(1., 0.3), true),
        ("c2016", 1, _) if b.self_state => Hit {
            pen: 1.,
            ..direct(0.43, power(1., 0.3), true)
        },
        ("c1191", 2, _) => {
            let stacks = b.stacks.unwrap_or(0).min(2);
            let rate = match stacks {
                1 => 1.7,
                2 => 2.4,
                _ => 1.0,
            };
            direct(rate, power(0.95, 0.35), true)
        }
        ("c1146", 2, _) => Hit {
            pen: if b.self_state { 0.6 } else { 0.3 },
            ..direct(1.2, 1., false)
        },
        ("c1004", 2, _) => Hit {
            pen: 0.2,
            increase: Scale([0., 0., 0., 0.00075, 0.]),
            ..direct(1.2, power(0.9, 0.4), true)
        },
        ("c1106", 2, _) => Hit {
            extra: Some((Scale([0.45, 0., 0., 0., 0.]), 0.7)),
            crit: false,
            crush: false,
            ..direct(0., 0., true)
        },
        ("c1162", 2, _) => direct(1., 1., false),
        ("c1103", 2, _) => direct(1.6, power(1., 0.3), true),
        ("c5149", 2, _) => Hit {
            bonus: hp(0.23),
            pen: 1.,
            crit: false,
            crush: false,
            ..direct(0.3, 1.3, true)
        },
        ("c1038", 2, _) => Hit {
            increase: Scale([
                0.,
                0.,
                0.,
                0.,
                0.003 * f64::from(b.lost_hp.unwrap_or(70).min(100)),
            ]),
            ..direct(0.6, 1.3, false)
        },
        ("c1089", 3, _) if b.ally_attack > 0 => Hit {
            bonus: Scale([0., 0., 0., 0., 1.1 * f64::from(b.ally_attack)]),
            increase: Scale([0., 0., 0., 0., if b.taunted { 0.8 } else { 0. }]),
            ..direct(0., power(1., 0.3), false)
        },
        _ => normal.or_else(|| entry.branches[b.base as usize].first().map(|x| x.1))?,
    })
}
