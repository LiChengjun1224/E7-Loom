use super::{Piece, SETS};

pub const SPEEDS: [u32; 5] = [25, 22, 20, 18, 15];

#[derive(Debug, Default, Clone, Copy)]
pub struct Cell {
    pub count: u32,
    pub sum: u32,
    pub best: u32,
}

#[derive(Debug, Default)]
pub struct Summary {
    pub power: [u32; 6],
    pub future: u32,
    pub high: [u32; 5],
    pub speed: [[u32; 2]; 5],
    pub heat: [[Cell; 6]; SETS.len()],
    pub count: usize,
}

// 账号报告的装等按满档折算双暴；桌面端热力图和战力使用另一组双暴权重。
fn weight(key: usize, value: f64, report: bool) -> f64 {
    match key {
        0 => value * 3.46 / 39.,
        1 => value * 3.09 / 174.,
        2 => value * 4.99 / 31.,
        3 => value * 2.,
        4 if report => value * 8. / 5.,
        5 if report => value * 8. / 7.,
        4 => value * 1.5,
        5 => value * 1.125,
        _ => value,
    }
}

fn hundredths(value: f64) -> f64 {
    (value * 100.).round_ties_even() / 100.
}

impl Summary {
    pub fn from_items(items: &[Piece]) -> Self {
        let mut result = Self {
            count: items.len(),
            ..Self::default()
        };
        for p in items {
            let cell = &mut result.heat[p.set][p.slot];
            let quality = p
                .subs
                .iter()
                .map(|s| weight(s.key(), s.amount, false))
                .sum::<f64>();
            cell.count += 1;
            cell.sum += quality as u32;
            cell.best = cell.best.max(quality as u32);
            if p.enhance == 15 {
                let report = |projected: Option<&[f64]>| {
                    hundredths(
                        p.subs
                            .iter()
                            .enumerate()
                            .map(|(i, s)| {
                                weight(s.key(), projected.map_or(s.amount, |v| v[i + 1]), true)
                            })
                            .sum(),
                    )
                };
                if matches!(p.level, 88 | 90) {
                    result.high[0] += 1;
                    let q = report(None);
                    result.high[1] += u32::from(q >= 75.);
                    result.high[2] += u32::from(q >= 70.);
                }
                if let Some(values) = &p.reforge {
                    let q = report(Some(values));
                    result.high[3] += u32::from(q >= 75.);
                    result.high[4] += u32::from(q >= 70.);
                }
            }
            if p.enhance == 0 || p.subs.len() < 4 || p.level == 0 {
                continue;
            }
            let speed = p
                .subs
                .iter()
                .find(|s| s.index == 3)
                .map_or(0, |s| s.amount as u32);
            for (counts, limit) in result.speed.iter_mut().zip(SPEEDS) {
                if speed >= limit {
                    counts[0] += u32::from(p.set == 3);
                    counts[1] += 1;
                }
            }
            result.score(p, speed, hundredths(quality));
        }
        result
    }

    // 百里 v5.0：一速独立累计；其余流派只取最高分（同分先到优先），
    // 仅命中正分流派、且不是「未来可期」时，才能再加速度分。
    fn score(&mut self, p: &Piece, speed: u32, total: f64) {
        if p.slot != 5 {
            self.power[0] += match speed {
                27.. => 20 * speed - 490,
                25.. => 10 * speed - 225,
                22.. => 5 * speed - 105,
                _ => 0,
            };
        }
        let (slot, main, set) = (p.slot, p.main.key(), SETS[p.set].0);
        let value = |keys: &[usize]| {
            hundredths(
                p.subs
                    .iter()
                    .filter(|s| keys.contains(&s.key()))
                    .map(|s| weight(s.key(), s.amount, false))
                    .sum(),
            )
        };
        let atk = value(&[0, 8, 4, 5]);
        let pure = value(&[0, 8]);
        let crit = value(&[4, 5]);
        let def = value(&[1, 9, 2, 10]);
        let speed_points = value(&[3]);
        let spd = speed_points * if slot == 5 { 0.7 } else { 1. };
        let eff = value(&[6]);
        let res = value(&[7]);
        let left = slot < 3;
        let valid = left || main >= 3;
        let offense = atk > 0.
            || matches!(
                set,
                "AttackSet"
                    | "CriticalSet"
                    | "DestructionSet"
                    | "RageSet"
                    | "PenetrationSet"
                    | "TorrentSet"
            )
            || !left && matches!(main, 0 | 8 | 4 | 5);
        let defense = def > 0.
            || matches!(
                set,
                "HealthSet" | "DefenseSet" | "ProtectionSet" | "ReversalSet"
            )
            || !left && matches!(main, 1 | 9 | 2 | 10);
        let hit = eff > 0. || set == "HitSet" || main == 6;
        let resist = res > 0. || set == "ResistSet" || main == 7;
        let common = matches!(set, "SpeedSet" | "ImmunitySet");
        let tank = common || matches!(set, "HealthSet" | "DefenseSet");
        let damage = common
            || matches!(
                set,
                "DestructionSet" | "PenetrationSet" | "TorrentSet" | "RiposteSet" | "FervorSet"
            );
        let bruiser = tank
            || matches!(
                set,
                "CounterSet" | "DestructionSet" | "InjurySet" | "PenetrationSet"
            );
        let mut best = (0, 0);
        let mut pick = |axis, points| {
            if points > best.1 {
                best = (axis, points);
            }
        };
        if offense && (left || matches!((slot, main), (3, 4 | 5) | (4, 8) | (5, 3 | 8))) {
            if damage
                || matches!(
                    set,
                    "CriticalSet" | "LifestealSet" | "CounterSet" | "WarfareSet"
                )
            {
                pick(
                    2,
                    tier(
                        atk + spd,
                        match slot {
                            0 | 1 => [(78, 3., 220.), (75, 2., 142.), (70, 1.4, 97.)],
                            2 => [(73, 3., 203.), (69, 2., 130.), (64, 1.4, 88.6)],
                            5 => [(74, 4., 277.5), (71, 2.5, 166.5), (65, 1.5, 95.5)],
                            _ => [(74, 4., 280.), (71, 2.5, 169.), (66, 1.5, 98.)],
                        },
                    ),
                );
            }
            if damage && slot != 2 && !(slot == 3 && main == 4) {
                pick(
                    2,
                    tier(
                        pure + value(&[5]) + spd,
                        match slot {
                            0 => [(72, 5., 340.5), (68, 2.5, 160.5), (63, 1.5, 92.5)],
                            1 => [(75, 5., 355.5), (71, 2.5, 168.), (66, 1.5, 97.)],
                            _ => [(66, 5., 310.5), (63, 3., 178.5), (59, 2., 115.5)],
                        },
                    ),
                );
            }
        }
        let hardy = tank || matches!(set, "ProtectionSet" | "ReversalSet" | "WarfareSet");
        let bulk = match slot {
            0 => [(74, 3., 204.), (70, 2., 130.), (64, 1.5, 95.)],
            1 | 2 => [(79, 3., 221.), (76, 2., 142.), (70, 1.5, 104.)],
            _ => [(74, 3., 203.), (70, 2., 129.), (64, 1.5, 94.)],
        };
        if defense {
            if (hardy || matches!(set, "ResistSet" | "CounterSet" | "PursuitSet"))
                && (left || matches!(main, 9 | 10) || matches!((slot, main), (4, 7) | (5, 3)))
            {
                pick(3, tier(def + spd + res, bulk));
            }
            if hardy && slot != 0 && (left || main == 9 || slot == 5 && main == 3) {
                pick(
                    3,
                    tier(
                        def + spd,
                        match slot {
                            1 | 2 => [(74, 3.5, 237.), (68, 2., 126.), (63, 1.8, 112.4)],
                            3 => [(70, 5., 321.), (64, 3., 181.), (58, 1.5, 85.)],
                            _ => [(68, 5., 319.), (64, 2.5, 149.), (58, 1.5, 85.)],
                        },
                    ),
                );
            }
            if (tank || matches!(set, "HitSet" | "PursuitSet" | "WeakeningSet"))
                && (left || matches!((slot, main), (3 | 4, 9 | 10) | (4, 6) | (5, 3)))
            {
                pick(4, tier(def + spd + eff, bulk));
            }
        }
        let mixed = [(75, 2., 146.), (72, 1., 71.)];
        if (tank || matches!(set, "ResistSet" | "HitSet" | "CounterSet"))
            && (hit || resist)
            && !(hit && resist && offense)
            && (left || matches!((slot, main), (3 | 4, 8..=10) | (4, 6 | 7) | (5, 3)))
        {
            pick(4, tier(pure + def + speed_points + res + eff, mixed));
        }
        if offense && defense {
            let hybrid = left || matches!((slot, main), (3, 4 | 5) | (4, 9 | 10) | (5, 3));
            if hybrid && (bruiser || matches!(set, "PursuitSet" | "FervorSet")) {
                pick(
                    5,
                    tier(
                        crit + def + speed_points,
                        if left {
                            [(77, 3., 221.), (74, 2., 144.), (71, 1., 70.)]
                        } else {
                            [(77, 4., 295.), (74, 2., 141.), (68, 1., 67.)]
                        },
                    ),
                );
            }
            if (hybrid || slot == 4 && main == 8)
                && (bruiser || matches!(set, "CriticalSet" | "LifestealSet" | "RiposteSet"))
            {
                pick(5, tier(atk + def + speed_points, mixed));
            }
            if (tank || matches!(set, "CounterSet" | "WarfareSet" | "PursuitSet"))
                && crit == 0.
                && (left || matches!((slot, main), (3 | 4, 8..=10) | (5, 3)))
            {
                pick(
                    5,
                    tier(
                        pure + def + speed_points,
                        match slot {
                            0 | 2 => [(74, 3., 204.), (70, 2., 130.), (65, 1.5, 95.)],
                            1 => [(79, 3., 221.), (76, 2., 142.), (71, 1.5, 104.)],
                            _ => [(74, 4., 280.), (71, 2.5, 169.), (67, 1.5, 98.)],
                        },
                    ),
                );
            }
        }
        if valid && total >= 75. {
            pick(6, (2. / 3. * (total - 73.5)) as u32);
        }
        if best.0 == 6 {
            self.future += best.1;
            return;
        }
        self.power[best.0] += best.1;
        if best.1 > 0 && slot != 5 && speed >= 18 && valid {
            self.power[1] += match set {
                "SpeedSet" => tier(total, [(78, 4., 285.), (73, 3., 207.), (68, 2., 134.)]),
                "CriticalSet" | "HealthSet" | "DefenseSet" | "ImmunitySet" | "PenetrationSet"
                | "TorrentSet" | "HitSet" | "ResistSet" | "FervorSet"
                    if total >= 70. =>
                {
                    if total >= 75. {
                        (total - 69.) as u32
                    } else {
                        (0.8 * (total - 67.5)) as u32
                    }
                }
                _ => 0,
            };
        }
    }
}

// 各档按下限降序排列，分值为截断后的「斜率 × 有效装等 − 偏移」。
fn tier<const N: usize>(value: f64, tiers: [(u8, f64, f64); N]) -> u32 {
    tiers
        .into_iter()
        .find(|&(min, _, _)| value >= f64::from(min))
        .map_or(0, |(_, factor, offset)| (factor * value - offset) as u32)
}
