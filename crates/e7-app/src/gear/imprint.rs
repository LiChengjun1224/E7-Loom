use super::*;

pub const GRADES: [&str; 8] = ["未刻印", "D", "C", "B", "A", "S", "SS", "SSS"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImprintChoice {
    pub team: bool,
    pub grade: u8,
}

impl ImprintChoice {
    pub(super) fn read(hero: &Value) -> Option<Self> {
        let imprint = &hero["imprint"];
        let grade = [
            &imprint["grade"],
            &hero["imprintGrade"],
            &hero["devotionGrade"],
            imprint,
        ]
        .into_iter()
        .find_map(|entry| {
            let text = entry.as_str().unwrap_or_default();
            if text.eq_ignore_ascii_case("Z") || text.eq_ignore_ascii_case("none") {
                return Some(0);
            }
            GRADES
                .iter()
                .position(|name| name.eq_ignore_ascii_case(text))
                .or_else(|| text.parse().ok())
                .or_else(|| entry.as_u64()?.try_into().ok())
                .filter(|index| *index < GRADES.len())
        })?;
        let mode = [
            &imprint["mode"],
            &imprint["type"],
            &hero["imprintMode"],
            &hero["imprintType"],
        ]
        .into_iter()
        .find_map(Value::as_str);
        let team = match mode?.to_ascii_lowercase().as_str() {
            "team" | "release" | "群阵" | "阵型" => true,
            "self" | "concentration" | "自身" => false,
            _ => return None,
        };
        Some(Self {
            team,
            grade: grade as u8,
        })
    }

    pub fn grade_name(self) -> &'static str {
        GRADES
            .get(self.grade as usize)
            .copied()
            .unwrap_or(GRADES[0])
    }

    pub fn label(self) -> String {
        if self.grade == 0 {
            return GRADES[0].into();
        }
        let mode = if self.team { "群阵" } else { "自身" };
        format!("{mode} {}", self.grade_name())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Imprints {
    personal: Option<Bonus>,
    team: Option<Bonus>,
    slots: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Bonus {
    attr: usize,
    values: [f64; 8],
}

impl Bonus {
    fn read(record: &Value) -> Option<Self> {
        let attr = [
            "att",
            "max_hp",
            "def",
            "speed",
            "cri",
            "cri_dmg",
            "acc",
            "res",
            "att_rate",
            "max_hp_rate",
            "def_rate",
            "coop",
        ]
        .iter()
        .position(|key| record["type"] == *key)?;
        let values = GRADES.map(|name| {
            let grades = &record["grades"];
            let amount = grades[name]
                .as_f64()
                .or_else(|| grades[name.to_ascii_lowercase()].as_f64())
                .unwrap_or_default();
            let scale = if attr >= 4 { 100. } else { 1. };
            (amount * scale * 10.).round() / 10.
        });
        Some(Self { attr, values })
    }
}

impl Imprints {
    pub(crate) fn self_is_dual(&self) -> bool {
        self.personal.as_ref().is_some_and(|bonus| bonus.attr == 11)
    }

    pub(super) fn read(info: &Value) -> Self {
        Self {
            personal: Bonus::read(&info["devotionSkillSelf"])
                .or_else(|| Bonus::read(&info["self_devotion"])),
            team: Bonus::read(&info["devotionSkill"]),
            slots: identifier(&info["devotionSkillSlot"])
                .and_then(|slots| slots.parse().ok())
                .unwrap_or_default(),
        }
    }

    pub(super) fn fill_missing(&mut self, fallback: &Self) {
        if self.personal.is_none() {
            self.personal.clone_from(&fallback.personal);
        }
        if self.team.is_none() {
            self.team.clone_from(&fallback.team);
            self.slots = fallback.slots;
        }
    }

    pub fn options(&self) -> impl Iterator<Item = ImprintChoice> + '_ {
        [false, true]
            .into_iter()
            .flat_map(|team| (1..=7).map(move |grade| ImprintChoice { team, grade }))
            .filter(|choice| self.get(*choice).is_some())
    }

    pub fn get(&self, choice: ImprintChoice) -> Option<Imprint> {
        let bonus = if choice.team {
            self.team.as_ref()?
        } else {
            self.personal.as_ref()?
        };
        let value = *bonus.values.get(choice.grade as usize)?;
        (value > 0. && bonus.attr <= 11).then_some(Imprint {
            choice,
            attr: bonus.attr,
            value,
            slots: self.slots,
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Imprint {
    pub choice: ImprintChoice,
    pub slots: u16,
    attr: usize,
    value: f64,
}

impl Imprint {
    pub fn description(self) -> String {
        let label = match self.attr {
            11 => "夹攻率",
            4 => "暴击率",
            index => LABELS[index % 8],
        };
        let unit = if self.attr >= 4 { "%" } else { "" };
        format!("{label} +{}{unit}", self.value)
    }

    pub(super) fn apply(self, values: &mut [f64; 12]) {
        if !self.choice.team
            && let Some(stat) = values.get_mut(self.attr)
        {
            *stat += self.value;
        }
    }
}

impl Inventory {
    pub fn imprint(&self, hero: &Hero) -> Option<Imprint> {
        if let Some(choice) = self.local_imprint(hero) {
            return hero.imprints.get(choice);
        }
        self.imported_imprint(hero)
    }

    pub fn imported_imprint(&self, hero: &Hero) -> Option<Imprint> {
        let record = Worn::for_hero(&self.worn, hero)?;
        if let Some(choice) = record.imprint {
            return hero.imprints.get(choice);
        }
        let number = record.imprint_number?;
        let mut matches = hero
            .imprints
            .options()
            .filter(|option| !option.team)
            .filter_map(|option| hero.imprints.get(option))
            .filter(|bonus| (bonus.value - number).abs() < 0.001);
        let imprint = matches.next()?;
        matches.next().is_none().then_some(imprint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_actual_grades_and_team_positions() {
        let catalog = Catalog::embedded().unwrap();
        let hero = &catalog.heroes["c1002"];
        let mut inventory = Inventory {
            audit: Default::default(),
            local: Default::default(),
            path: PathBuf::new(),
            items: vec![],
            skipped: 0,
            worn: Worn::read(
                &json!({"heroes":[{"code":"c1002","imprintNumber":"21"}]}),
                &[],
            ),
        };
        let personal = inventory.imprint(hero).unwrap();
        assert_eq!(personal.choice.label(), "自身 SSS");
        assert_eq!(personal.description(), "生命 +21%");
        let mut values = [0.; 12];
        personal.apply(&mut values);
        assert_eq!(values[9], 21.);
        inventory.worn = Worn::read(
            &json!({"heroes":[{"code":"c1002","imprint":{"mode":"team","grade":"ss"}}]}),
            &[],
        );
        let team = inventory.imprint(hero).unwrap();
        assert_eq!(team.description(), "防御 +10%");
        assert_eq!(team.slots, 1234);
        team.apply(&mut values);
        assert_eq!(values[10], 0.);
        assert!(
            hero.imprints
                .get(ImprintChoice {
                    grade: 1,
                    team: false
                })
                .is_none()
        );
        for grade in 1..=7 {
            assert!(
                catalog
                    .heroes
                    .values()
                    .any(|hero| hero.imprints.options().any(|option| option.grade == grade))
            );
        }
    }
}
