use super::*;

pub(super) fn name(target: Objective) -> &'static str {
    match target {
        Objective::Score => "有效分",
        Objective::Bulk => "有效生命",
        Objective::Stat(i) => LABELS[i],
        Objective::Skill(1) => "S1 伤害",
        Objective::Skill(2) => "S2 伤害",
        Objective::Skill(_) => "S3 伤害",
    }
}

impl Fitting {
    pub(super) fn suggested_analysis(&self, goal: &Goal) -> Analysis {
        if let Some(active) = self.analysis {
            return active;
        }
        let skill = goal.damage_skill.or_else(|| {
            self.tags.iter().find_map(|tag| match tag {
                Tag::Skill(n) => Some(*n),
                _ => None,
            })
        });
        let link = if self.tag_draft.factors != 0 {
            Some(self.tag_draft)
        } else {
            self.tags.iter().find_map(|tag| tag.as_link())
        };
        let mut axis = 3;
        let mut target = skill.map_or(Objective::Score, Objective::Skill);
        if let Some(link) = link {
            let mut stats = (0..LABELS.len()).filter(|&i| link.contains(i));
            axis = if link.contains(3) {
                3
            } else {
                stats.next().unwrap_or(3)
            };
            if let Some(n) = (1..=3).find(|&n| link.uses_skill(n)) {
                target = Objective::Skill(n);
            } else if link.contains(9) {
                target = Objective::Bulk;
            } else if let Some(i) = stats.find(|&i| i != axis) {
                target = Objective::Stat(i);
            }
        } else if self.tags.contains(&Tag::Slow) {
            axis = if self.tags.contains(&Tag::Tank) || self.tags.contains(&Tag::Health) {
                1
            } else if self.tags.contains(&Tag::Defense) {
                2
            } else if self.tags.contains(&Tag::Accuracy) {
                6
            } else if self.tags.contains(&Tag::Resistance) {
                7
            } else {
                0
            };
            if skill.is_none() {
                if self.tags.contains(&Tag::Tank) {
                    target = Objective::Bulk;
                } else if self.tags.contains(&Tag::Accuracy) && axis != 6 {
                    target = Objective::Stat(6);
                } else if self.tags.contains(&Tag::Resistance) && axis != 7 {
                    target = Objective::Stat(7);
                }
            }
        } else if skill.is_none() {
            if self.tags.contains(&Tag::Tank) {
                target = Objective::Bulk;
            } else if self.tags.contains(&Tag::Accuracy) {
                target = Objective::Stat(6);
            } else if self.tags.contains(&Tag::Resistance) {
                target = Objective::Stat(7);
            }
        }
        if let Objective::Skill(n) = target
            && !self.can_compare_skill(goal, n)
        {
            target = Objective::Score;
        }
        Analysis { axis, target }
    }

    pub(super) fn can_compare_skill(&self, goal: &Goal, n: u8) -> bool {
        let mut battle = goal.clone();
        battle.battle.template = true;
        self.current()
            .and_then(|hero| battle.equipped_formula(hero, n, self.inventory.as_deref()))
            .is_some_and(|formula| formula.unsupported_hit().is_none())
    }

    pub(super) fn tradeoff(&self, hero: &Hero) -> Option<String> {
        let a = self.applied_analysis?;
        let plan = self.plans.get(self.selected)?;
        let Some(previous) = self.selected.checked_sub(1).and_then(|i| self.plans.get(i)) else {
            return Some(format!(
                "{}最高 · 按{}递增查看取舍",
                name(a.target),
                LABELS[a.axis]
            ));
        };
        let goal = self.applied.as_ref()?;
        let formula = goal
            .damage_skill
            .and_then(|n| goal.formula(self.inventory.as_ref()?, hero, n));
        let value = |p: &Build| {
            a.target
                .value(p.stats, p.score, formula.map(|f| f.estimate(p)))
        };
        let before = value(previous);
        let cost = before - value(plan);
        let delta = stat_amount(a.axis, plan.stats[a.axis] - previous.stats[a.axis]);
        if cost <= 0.05 {
            return Some(format!(
                "相比方案 {:02} · {} +{delta}，{}持平",
                self.selected,
                LABELS[a.axis],
                name(a.target)
            ));
        }
        let loss = match a.target {
            Objective::Stat(i) => stat_amount(i, cost),
            Objective::Score => format!("{cost:.1}"),
            _ => grouped(cost.round() as u64),
        };
        let rate = if before > 0. {
            format!("（-{:.1}%）", cost * 100. / before)
        } else {
            String::new()
        };
        Some(format!(
            "相比方案 {:02} · {} +{delta}，{} -{loss}{rate}",
            self.selected,
            LABELS[a.axis],
            name(a.target)
        ))
    }
}
