#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scene {
    #[default]
    Unknown,
    Lobby,
    Main,
    Upgrade,
    LevelUp,
    Storage,
    Challenge,
    Battle,
    Win,
    Loss,
}

impl Scene {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "等待活动画面",
            Self::Lobby => "游戏大厅",
            Self::Main => "铁匠铺",
            Self::Upgrade => "能力升级",
            Self::LevelUp => "店铺升级",
            Self::Storage => "活动仓库",
            Self::Challenge => "级别突破",
            Self::Battle => "挑战中",
            Self::Win => "突破成功",
            Self::Loss => "突破失败",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Observation {
    pub scene: Scene,
    pub upgrade: Option<u8>,
    pub fever: bool,
    pub challenge: bool,
    pub claim: bool,
    pub locked: bool,
    pub sell_ready: bool,
    pub upgrade_ready: bool,
    pub full: bool,
    pub entrance: Option<(i32, i32)>,
    pub bag: Option<(u32, u32)>,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub upgrade: bool,
    pub fever: bool,
    pub challenge: bool,
    pub claim: bool,
    pub sell: Option<u32>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            upgrade: true,
            fever: true,
            challenge: true,
            claim: true,
            sell: None,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, serde::Serialize)]
pub struct Metrics {
    pub upgrades: u32,
    pub fevers: u32,
    pub claims: u32,
    pub sales: u32,
    pub wins: u32,
    pub losses: u32,
    pub bag: Option<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tap {
    pub position: (i32, i32),
    pub label: &'static str,
}

#[derive(Default)]
pub struct Forge {
    pub metrics: Metrics,
    expected: &'static [Scene],
    deadline: u64,
    next: u64,
    next_claim: u64,
    next_upgrade: u64,
    next_fever: u64,
    next_challenge: u64,
    inspected: bool,
    authorized: bool,
    retried: bool,
    empty_upgrade: bool,
    unknown_since: Option<u64>,
    sale_before: Option<(u32, u32)>,
    sale_sent: bool,
    challenge_started: bool,
    previous_bag: Option<(u32, u32)>,
    upgrade_streak: u8,
}

impl Forge {
    fn tap(
        &mut self,
        now: u64,
        position: (i32, i32),
        label: &'static str,
        pages: &'static [Scene],
    ) -> Option<Tap> {
        self.next = now + 550;
        self.expected = pages;
        self.deadline = now + 12_000;
        Some(Tap { position, label })
    }

    pub fn step(
        &mut self,
        now: u64,
        options: Options,
        frame: Observation,
    ) -> Result<Option<Tap>, &'static str> {
        use Scene::*;
        if now < self.next {
            return Ok(None);
        }
        if !self.expected.is_empty() {
            if !self.expected.contains(&frame.scene) {
                if now >= self.deadline {
                    return Err("未确认打铁操作结果");
                }
                return Ok(None);
            }
            self.expected = &[];
        }
        if frame.scene == Unknown {
            if now.saturating_sub(*self.unknown_since.get_or_insert(now)) >= 15_000 {
                return Err("未识别到阿蒂娜活动页面");
            }
            return Ok(None);
        }
        self.unknown_since = None;
        let action = match frame.scene {
            Lobby => self.tap(
                now,
                frame.entrance.ok_or("未定位到活动入口")?,
                "进入铁匠铺",
                &[Main, LevelUp],
            ),
            LevelUp => {
                self.next_upgrade = 0;
                self.authorized = false;
                self.tap(now, (960, 1046), "关闭升级提示", &[Main, Upgrade])
            }
            Main => {
                self.upgrade_streak = 0;
                self.metrics.bag = frame.bag;
                let stable = self.previous_bag == frame.bag;
                self.previous_bag = frame.bag;
                if self.sale_sent {
                    if stable
                        && !frame.full
                        && self.sale_before.zip(frame.bag).is_some_and(
                            |((before, capacity), (after, current_capacity))| {
                                after < before && capacity == current_capacity
                            },
                        )
                    {
                        self.metrics.sales += 1;
                        self.sale_before = None;
                        self.sale_sent = false;
                        self.next_upgrade = 0;
                    } else if now >= self.deadline {
                        return Err("未核实活动仓库数量下降，停止出售");
                    }
                    return Ok(None);
                }
                if options.fever && frame.fever && now >= self.next_fever {
                    self.next_fever = now + 2_000;
                    self.metrics.fevers += 1;
                    self.tap(now, (1547, 980), "开启 FEVER", &[Main, LevelUp])
                } else if options.claim && frame.claim && now >= self.next_claim {
                    self.next_claim = now + 30_000;
                    self.metrics.claims += 1;
                    self.tap(now, (1685, 180), "领取活动任务", &[Main, LevelUp])
                } else if let Some((_, bag)) =
                    options
                        .sell
                        .zip(frame.bag)
                        .filter(|&(limit, (count, capacity))| {
                            count > 0
                                && count <= capacity
                                && count
                                    >= if limit == 0 {
                                        capacity
                                    } else {
                                        limit.min(capacity)
                                    }
                        })
                {
                    if !stable {
                        return Ok(None);
                    }
                    self.sale_before = Some(bag);
                    self.tap(now, (1246, 933), "打开活动仓库", &[Storage])
                } else if frame.full {
                    return Err("活动仓库已满，未授权出售或无法核对数量");
                } else if options.challenge && frame.challenge && self.authorized {
                    self.challenge_started = true;
                    self.retried = false;
                    self.authorized = false;
                    self.tap(now, (960, 198), "打开级别突破", &[Challenge])
                } else if (options.upgrade
                    && (frame.upgrade_ready || self.next_upgrade == 0)
                    && now >= self.next_upgrade)
                    || (options.challenge && frame.challenge && now >= self.next_challenge)
                {
                    self.empty_upgrade = false;
                    self.inspected = options.challenge && frame.challenge;
                    self.tap(now, (104, 678), "查看能力", &[Upgrade, LevelUp])
                } else {
                    None
                }
            }
            Upgrade if options.upgrade || self.inspected => {
                if let Some(slot) = frame.upgrade.filter(|slot| options.upgrade && *slot < 5) {
                    if self.upgrade_streak >= 30 {
                        return Err("连续升级未退出，已停止");
                    }
                    self.upgrade_streak += 1;
                    self.empty_upgrade = false;
                    self.metrics.upgrades += 1;
                    self.tap(
                        now,
                        (222 + (f32::from(slot) * 337.5).round() as i32, 942),
                        "升级能力",
                        &[Upgrade, LevelUp],
                    )
                } else if !self.empty_upgrade {
                    self.empty_upgrade = true;
                    self.next = now + 500;
                    None
                } else {
                    self.next_upgrade = now + 30_000;
                    self.next_challenge = now + 30_000;
                    self.authorized = self.inspected && frame.locked;
                    self.inspected = false;
                    self.tap(now, (655, 258), "返回铁匠铺", &[Main, LevelUp])
                }
            }
            Storage
                if self.sale_before.is_some()
                    && options.sell.is_some()
                    && !self.sale_sent
                    && frame.sell_ready =>
            {
                self.sale_sent = true;
                self.tap(now, (960, 930), "一键出售活动装备", &[Storage, Main])
            }
            Storage
                if self.sale_before.is_some()
                    && options.sell.is_some()
                    && !self.sale_sent
                    && now < self.deadline =>
            {
                None
            }
            Storage if self.sale_sent => self.tap(now, (960, 1046), "关闭活动仓库", &[Main]),
            Storage => return Err("未授权或未确认出售按钮，未点击"),
            Challenge if options.challenge && self.challenge_started => {
                self.tap(now, (960, 950), "开始突破", &[Battle, Win, Loss])
            }
            Battle if self.challenge_started => None,
            Loss if self.challenge_started => {
                self.metrics.losses += 1;
                if self.retried {
                    return Err("突破重试失败");
                }
                self.retried = true;
                self.tap(now, (1053, 776), "重新挑战", &[Battle, Win])
            }
            Win if self.challenge_started => {
                self.challenge_started = false;
                self.next_upgrade = 0;
                self.metrics.wins += 1;
                self.tap(now, (960, 773), "确认突破成功", &[Main, LevelUp])
            }
            _ => return Err("当前活动页面不属于本轮任务"),
        };
        Ok(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selling_requires_authorization_and_verified_inventory_drop() {
        let mut flow = Forge::default();
        let main = Observation {
            scene: Scene::Main,
            bag: Some((10, 20)),
            ..Default::default()
        };
        let storage = Observation {
            scene: Scene::Storage,
            sell_ready: true,
            ..Default::default()
        };
        assert!(flow.step(0, Options::default(), storage).is_err());
        let options = Options {
            sell: Some(10),
            ..Default::default()
        };
        assert!(flow.step(1, options, main).unwrap().is_none());
        assert_eq!(
            flow.step(250, options, main).unwrap().unwrap().position,
            (1246, 933)
        );
        assert_eq!(
            flow.step(850, options, storage).unwrap().unwrap().position,
            (960, 930)
        );
        assert_eq!(
            flow.step(1500, options, storage).unwrap().unwrap().position,
            (960, 1046)
        );
        assert!(flow.step(2100, options, main).unwrap().is_none());
        assert_eq!(flow.metrics.sales, 0);
        let sold = Observation {
            bag: Some((1, 20)),
            ..main
        };
        flow.step(2600, options, sold).unwrap();
        flow.step(3000, options, sold).unwrap();
        assert_eq!(flow.metrics.sales, 1);
    }

    #[test]
    fn challenge_requires_locked_card_and_only_retries_once() {
        let mut flow = Forge::default();
        let options = Options::default();
        let main = Observation {
            scene: Scene::Main,
            challenge: true,
            ..Default::default()
        };
        let panel = Observation {
            scene: Scene::Upgrade,
            locked: true,
            ..Default::default()
        };
        let loss = Observation {
            scene: Scene::Loss,
            ..Default::default()
        };
        let mut step = |time, frame| {
            flow.step(time, options, frame)
                .map(|action| action.map(|tap| tap.position))
        };
        assert_eq!(step(0, main), Ok(Some((104, 678))));
        assert_eq!(step(600, panel), Ok(None));
        assert_eq!(step(1200, panel), Ok(Some((655, 258))));
        assert_eq!(step(1800, main), Ok(Some((960, 198))));
        assert_eq!(
            step(
                2400,
                Observation {
                    scene: Scene::Challenge,
                    ..main
                }
            ),
            Ok(Some((960, 950)))
        );
        assert_eq!(step(3000, loss), Ok(Some((1053, 776))));
        assert_eq!(
            step(
                3600,
                Observation {
                    scene: Scene::Battle,
                    ..main
                }
            ),
            Ok(None)
        );
        assert!(step(4200, loss).is_err());
    }
}
