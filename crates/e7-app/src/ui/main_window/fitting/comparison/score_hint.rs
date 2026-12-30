use super::*;
use iced::widget::column;

use super::super::hints::{
    BODY_WIDTH, Item, PENALTY, ROW_GAP, SCORE_SIZE, label, line, mechanism_rows, pair, stat,
};

pub(super) fn view(plan: &Build, hero: &Hero) -> Item {
    let s = &plan.score_detail.parts;
    let mut body = column![
        row![
            hints::title("有效分明细"),
            Space::new().width(Length::Fill),
            text(format!("{:.1}", plan.score))
                .size(SCORE_SIZE)
                .font(title_font())
                .color(epic::GOLD),
            label("分", epic::MUTED),
        ]
        .spacing(4)
        .align_y(Center),
        separator()
    ]
    .width(BODY_WIDTH)
    .spacing(ROW_GAP);
    if s.target != 0. {
        body = body.push(line(
            "目标收益",
            [label("优先于属性权重", epic::TEXT)],
            Some(format!("{:.2}", s.target)),
        ));
    }
    if s.manual_weights {
        body = body.push(line(
            "权重收益",
            [label("同分时优先成套", epic::TEXT)],
            Some(format!("{:.2}", s.weighted)),
        ));
    }
    let (name, mask, bonus) = if s.growth > 0. {
        ("核心属性", s.growth_mask, Some(format!("{:+.1}", s.growth)))
    } else {
        ("计分属性", s.useful, None)
    };
    if mask.contains(&true) {
        let stats = (0..LABELS.len())
            .filter(|&i| mask[i])
            .map(|i| stat(i, LABELS[i]));
        body = body.push(line(name, stats, bonus));
    } else {
        body = body.push(line(
            "评分依据",
            [label("装备带来的属性提升", epic::TEXT)],
            None,
        ));
    }
    if let Some((from, to, delta, points)) = s.conversion {
        let recipient = if from == to { "后排队友" } else { "" };
        let unit = if to >= 4 { "%" } else { "" };
        body = body.push(line(
            "被动转化",
            [
                stat(from, LABELS[from]),
                label(format!("→ {recipient}"), epic::MUTED),
                stat(to, format!("{} {delta:+.1}{unit}", LABELS[to])),
            ],
            Some(format!("{points:+.1}")),
        ));
    }
    if s.turn > 0. {
        body = body.push(line(
            "额外回合",
            [stat(4, "暴击率达标")],
            Some(format!("{:+.1}", s.turn)),
        ));
    }
    let threshold = hero.stat_threshold();
    if let Some((index, target, name)) = threshold {
        let met = s.threshold > 0.;
        let sign = if met { "≥" } else { "<" };
        let mut items = vec![stat(index, format!("{sign} {}", grouped(target as u64)))];
        let value = if met {
            items.push(label("未达标时扣5%", PENALTY));
            format!("{:+.1}", s.threshold)
        } else {
            "-5%".to_owned()
        };
        body = body.push(line(&format!("{name}门槛"), items, Some(value)));
    }
    let rate = format!("暴击 {}", short_percent(s.cap));
    let damage = format!("暴伤 {}", short_percent(s.damage_cap));
    match (s.cap > 0., s.damage_cap > 0.) {
        (true, true) => body = body.push(pair("面板上限", rate, damage)),
        (true, false) => body = body.push(line("面板上限", [stat(4, rate)], None)),
        (false, true) => body = body.push(line("面板上限", [stat(5, damage)], None)),
        _ => {}
    }
    if s.crit_shortfall > 0. {
        body = body.push(line(
            "暴击不足",
            [
                stat(4, format!("目标 {}%", s.cap)),
                label(format!("差 {:.1}%", s.crit_shortfall), PENALTY),
            ],
            Some(format!("-{:.2}%", s.shortfall_penalty())),
        ));
    }
    if s.excess_crit.iter().any(|&v| v > 0.) {
        let items = [4, 5]
            .into_iter()
            .zip(s.excess_crit)
            .filter(|&(_, n)| n > 0.)
            .map(|(i, n)| stat(i, format!("{} {n:.1}%", LABELS[i])));
        body = body.push(line(
            "属性溢出",
            items,
            Some(format!("-{:.2}%", s.overflow_penalty())),
        ));
    }
    if plan.overflow.dual_attack > 0. {
        body = body.push(line(
            "夹攻溢出",
            [stat(8, format!("{:.1}%", plan.overflow.dual_attack))],
            Some(format!("-{:.2}%", (1. - s.dual_overflow) * 100.)),
        ));
    }
    let mechanics = mechanism_rows(hero);
    if !mechanics.is_empty() {
        body = body.push(separator()).extend(mechanics);
    }
    container(body).padding(3).into()
}

#[test]
fn all_hero_hints_keep_complete_groups_offscreen() {
    use crate::ui::main_window::tests::test_renderer;
    use iced::advanced::{layout, widget::Tree};

    // 换行可以改变分组的位置，不能让任一文字或图标比宽版缩短。
    fn check(wide: &layout::Node, narrow: &layout::Node, id: &str) {
        if wide.children().is_empty() && wide.size().height > 2. {
            assert_eq!(wide.size(), narrow.size(), "{id} 图文被压缩");
        }
        for (a, b) in wide.children().iter().zip(narrow.children()) {
            assert!(
                b.bounds().x + b.size().width <= narrow.size().width + 0.5,
                "{id} 横向溢出"
            );
            assert!(
                b.bounds().y + b.size().height <= narrow.size().height + 0.5,
                "{id} 纵向溢出"
            );
            check(a, b, id);
        }
    }

    platform::install_cjk_font();
    let renderer = test_renderer();
    let catalog = Catalog::embedded().unwrap();
    let pieces: Vec<_> = ["Weapon", "Helmet", "Armor", "Necklace", "Ring", "Boots"]
        .into_iter().enumerate().map(|(slot, gear)| serde_json::json!({
            "gear":gear,"id":slot+1,"set":"HealthSet","level":85,"enhance":15,
            "main":{"type":"Health","value":3500},"substats":[{"type":"Speed","value":12},
            {"type":"CriticalHitChancePercent","value":6},{"type":"CriticalHitDamagePercent","value":8}]
        })).collect();
    let doc = serde_json::Value::Array(pieces);
    let inventory = Inventory::from_export(
        std::path::Path::new("score-hint.json"),
        &serde_json::to_vec(&doc).unwrap(),
        &doc,
    )
    .unwrap()
    .unwrap();
    let ids = std::array::from_fn(|slot| inventory.items[slot].id.clone());
    let indices = inventory
        .items
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.clone(), i))
        .collect();
    for hero in catalog.heroes.values() {
        let plan = inventory
            .restore_build(hero, &Goal::default(), &ids, &indices)
            .unwrap();
        assert!(
            serde_json::to_value(&plan.score_detail)
                .unwrap()
                .as_str()
                .unwrap()
                .starts_with("总计 ")
        );
        let measure = |width| {
            let mut hint = view(&plan, hero);
            let mut tree = Tree::new(hint.as_widget());
            hint.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, Size::new(width - 12., 600.)),
            )
        };
        let wide = measure(372.);
        if hero.id == "c5019" {
            assert_eq!(plan.score_detail.parts.threshold, 3.);
            assert!(wide.size().height < 300., "青血萝菲明细应紧凑");
        }
        for width in [320., 348., 372.] {
            let hint = measure(width);
            assert!(hint.size().width <= width - 12. && hint.size().height < 600.);
            check(&wide, &hint, &hero.id);
        }
    }
}
