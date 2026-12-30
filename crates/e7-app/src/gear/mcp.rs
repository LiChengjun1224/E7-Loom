use super::*;
use sha2::{Digest, Sha256};
use std::io::{BufRead, Write};

#[derive(Serialize, Deserialize)]
struct Shared {
    path: PathBuf,
    key: String,
}

fn config(name: &str) -> PathBuf {
    crate::app::default_profile_path().with_file_name(name)
}

#[derive(Serialize, Deserialize)]
struct Batch {
    key: String,
    revision: String,
    request: roster::Request,
    digest: String,
}

fn batch_digest(report: &roster::Report) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(report).expect("全队方案"))
    )
}

pub fn roster_preview(inventory: &Inventory, catalog: &Catalog) -> Result<roster::Report, String> {
    let batch: Batch = fs::read(config("gear-roster.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or("暂无全队推荐")?;
    if !is_shared(inventory)
        || batch.key != inventory.key()
        || batch.revision != inventory.revision()
    {
        return Err("装备数据已变更，请重新规划全队".into());
    }
    let report = batch.request.run(catalog, inventory)?;
    if batch_digest(&report) != batch.digest {
        return Err("方案已变更，请重新规划全队".into());
    }
    Ok(report)
}

fn shared() -> Result<Shared, String> {
    fs::read(config("gear-share.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| "尚未共享。请在智能配装页导入装备并开启 Magpie MCP".into())
}

pub fn is_shared(inventory: &Inventory) -> bool {
    shared().is_ok_and(|share| share.key == inventory.key())
}

pub fn stop_sharing() -> Result<(), String> {
    if shared().is_ok() {
        save_json(&config("gear-share.json"), &Option::<Shared>::None)?;
    }
    Ok(())
}

pub fn switch_inventory(inventory: &Inventory) -> Result<bool, String> {
    if let Ok(previous) = shared() {
        if previous.key == inventory.key() {
            share(inventory, true)?;
            return Ok(true);
        }
        share(inventory, false)?;
    }
    Ok(false)
}

pub fn share(inventory: &Inventory, enabled: bool) -> Result<(), String> {
    let state = if enabled {
        Some(Shared {
            path: inventory
                .path
                .canonicalize()
                .map_err(|_| "原始文件已移动，请重新导入")?,
            key: inventory.key().into(),
        })
    } else {
        None
    };
    save_json(&config("gear-share.json"), &state)
}

fn read_inventory() -> Result<Inventory, String> {
    let active = shared()?;
    let inventory = Inventory::load(&active.path).map_err(|_| "共享装备档不可用，请重新导入")?;
    if inventory.key() != active.key {
        return Err("装备文件已更新，请在界面重新导入并共享".into());
    }
    Ok(inventory)
}

#[derive(Deserialize, Serialize)]
pub struct Recommendation {
    pub hero: String,
    pub goal: Goal,
    pub note: String,
    pub selected: usize,
    token: String,
}

fn token(inventory: &Inventory, hero: &Hero, goal: &Goal, plan: &Build) -> Result<String, String> {
    let bytes = serde_json::to_vec(&(
        inventory.key(),
        inventory.revision(),
        hero.id.as_str(),
        goal,
        plan,
    ))
    .map_err(|error| error.to_string())?;
    Ok(format!("{:x}", Sha256::digest(bytes))[..24].into())
}

pub fn recommendation(
    inventory: &Inventory,
    catalog: &Catalog,
) -> Result<(Recommendation, Vec<Build>), String> {
    let message: Recommendation = fs::read(config("gear-recommendation.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or("尚无 Agent 推荐")?;
    let hero = catalog.heroes.get(&message.hero).ok_or("英雄资料已更新")?;
    let plans = solve_single(inventory, hero, &message.goal)?;
    let plan = plans.get(message.selected).ok_or("方案已失效")?;
    if !is_shared(inventory) || token(inventory, hero, &message.goal, plan)? != message.token {
        return Err("推荐与当前装备档不符，请让 Agent 重新配装".into());
    }
    Ok((message, plans))
}

fn tools() -> Value {
    let [rate, damage] = CRIT_CAPS;
    let numbers = |kind: &str| json!({"type":"array","minItems":8,"maxItems":9,"items":{"type":kind,"minimum":0}});
    let goal = json!({
        "type":"object","additionalProperties":false,
        "description":"数组顺序为攻击、生命、防御、速度、暴击、暴伤、效命、效抗、夹攻率。百分比按百分数。兼容省略末项的旧版数组。只传需要更改的条件。",
        "properties":{
            "style":{"enum":Style::ALL},
            "damage_skill":{"enum":[1,2,3],"description":"只接受面板和技能校验通过的导出记录"},
            "target_defense":{"type":"integer","minimum":0,"maximum":9999},
            "battle":{"type":"object","description":"使用离线技能库需 template=true；hit=0 命中期望、1 暴击、2 普通、3 强击、4 回避；reduction 为敌方伤害降低百分比","properties":{"template":{"type":"boolean"},"hit":{"type":"integer","minimum":0,"maximum":4},"pen_resist":{"type":"integer","minimum":0,"maximum":100},"base":{"type":"boolean"},"soulburn":{"type":"boolean"},"reduction":{"type":"integer","minimum":0,"maximum":100},"flags":{"type":"integer","minimum":0,"maximum":4095}}},
            "minimum":numbers("integer"),
            "maximum":{"type":"array","minItems":8,"maxItems":9,"items":{"type":["integer","null"],"minimum":0},"description":format!("显式填写才按含溢出的合计值筛选；留空不设固定上限，暴击率、暴伤、夹攻率超过 {rate}%、{damage}%、{DUAL_CAP}% 的部分越多，有效分折减越多。stats 按生效上限封顶，overflow 单列溢出百分点。")},
            "weights":{"type":"array","minItems":8,"maxItems":9,"items":{"type":"integer","minimum":0,"maximum":10}},
            "sets":{"type":"array","maxItems":3,"items":{"type":"string"},"description":"必选套装，若含四件套请放在首位"},
            "excluded_sets":{"type":"array","items":{"type":"string"}},
            "include_equipped":{"type":"boolean","description":"允许使用其他英雄已佩戴的未锁定装备，默认关闭"},
            "full_sets":{"type":"boolean","description":"只接受 4+2 或 2+2+2，默认关闭；仅允许重复可叠加的两件套"},
            "strict":{"type":"boolean","description":"仅筛选有效词条和套装，不改变评分公式；暴击率、暴伤、夹攻率仍可溢出，但按全局规则折减有效分。"},
            "useful":{"type":"array","minItems":8,"maxItems":9,"items":{"type":"boolean"},"description":"有效属性掩码，顺序与 minimum 相同。不能暴击的英雄不允许暴击、暴伤"},
            "min_grade":{"type":"integer","minimum":0,"maximum":5},
            "min_level":{"type":"integer","minimum":0,"maximum":999},
            "max_level":{"type":"integer","minimum":1,"maximum":999},
            "min_score":{"type":"integer","minimum":0,"maximum":999},
            "min_enhance":{"enum":[0,3,6,9,12,15]},
            "main_stats":{"type":"array","minItems":3,"maxItems":3,"items":{"type":["string","null"]},"description":"项链、戒指、鞋子的 Fribbels 属性键，不限制填 null"},
            "imprint":{"type":"object","properties":{"team":{"type":"boolean"},"grade":{"type":"integer","minimum":0,"maximum":7}}},
            "accessories":{"type":"object","additionalProperties":false,"description":"默认沿用当前神器和专属，改用新神器时同时指定等级。专属按 gear_hero 返回范围填整数，百分比填百分数。",
                "properties":{"artifact":{"type":"string","description":"神器代码，空串表示卸下"},"level":{"type":"integer","minimum":0,"maximum":30},"exclusive_value":{"type":"integer","minimum":1},"imported":{"type":"boolean","description":"以原导入值代替本地保存值"}}}
        }
    });
    json!({"tools":[
        {"name":"gear_context","description":"分页获取全图鉴角色特性、导入名单、技能倍率和条件变体、装备明细与归属。offset 从 0 开始，next 为空表示结束。","inputSchema":{"type":"object","additionalProperties":false,"required":["section"],"properties":{"section":{"enum":["catalog","owned","skills","equipment"]},"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":60}}}},
        {"name":"gear_roster","description":"一键分配全队，默认导入名单、纯净模式、不借用其他英雄装备。priority 按英雄 ID 从高到低排列，未列的导入英雄依导入顺序追加。goals 按 ID 设定个性条件，优先依据技能、用途给出 useful 和属性需求。listed 仅指定名单，catalog 为不可保存的全图鉴模拟。只提交本地预览，不能自动保存。","inputSchema":{"type":"object","additionalProperties":false,"properties":{"scope":{"enum":["imported","listed","catalog"]},"priority":{"type":"array","items":{"type":"string"},"uniqueItems":true},"strict":{"type":"boolean"},"include_equipped":{"type":"boolean"},"goals":{"type":"object","additionalProperties":goal}}}},
        {"name":"gear_hero","description":"用中英文名或 ID 查英雄、技能加成方向、当前面板与可选套装。空查询列出已导入英雄。","inputSchema":{"type":"object","properties":{"query":{"type":"string"}},"additionalProperties":false}},
        {"name":"gear_solve","description":format!("调用内置算法求解最多 {PLAN_LIMIT} 套。先满足硬条件，再依次比较配装目标、有效属性权重和成套情况。无有效手动权重时使用综合分。抢一速、极限抢速或无明确目标且只有速度权重达到 10 时先比最终速度。指定伤害技能时优先按伤害排序。mean 为装备均分；core 为核心属性，useful 中其余为次要属性，无效项不加分。返回可提交的候选 token，不修改装备。"),"inputSchema":{"type":"object","required":["hero"],"properties":{"hero":{"type":"string"},"goal":goal},"additionalProperties":false}},
        {"name":"gear_recommend","description":"将同一服务最近一次求解的候选和简短中文理由提交到本地界面预览，由玩家确认保存。","inputSchema":{"type":"object","required":["token","note"],"properties":{"token":{"type":"string"},"note":{"type":"string","maxLength":160}},"additionalProperties":false}}
    ]})
}

#[derive(Default)]
struct Server {
    candidates: Vec<Recommendation>,
}

fn validate_ui_goal(goal: &Goal) -> Result<(), String> {
    if goal.only_current
        || goal.min_level > 999
        || goal.max_level.is_some_and(|level| level > 999)
        || goal.min_enhance > 15
        || !goal.min_enhance.is_multiple_of(3)
        || goal.min_score > 999
        || goal.sets.iter().skip(1).any(|name| {
            SETS.iter()
                .any(|set| set.2 == 4 && (set.0 == name || set.1 == name))
        })
    {
        return Err("目标不符合界面条件，请按工具参数重新选择".into());
    }
    Ok(())
}

impl Server {
    fn call(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        let catalog = Catalog::load()?;
        match name {
            "gear_context" => {
                let section = args["section"].as_str().unwrap_or_default();
                let start = usize::try_from(args["offset"].as_u64().unwrap_or_default())
                    .unwrap_or(usize::MAX);
                let limit = args["limit"]
                    .as_u64()
                    .unwrap_or(20)
                    .clamp(1, if section == "skills" { 5 } else { 60 })
                    as usize;
                let (total, entries) = match section {
                    "catalog" | "skills" | "owned" => {
                        let ids = if section == "owned" {
                            roster::imported(&catalog, &read_inventory()?)
                        } else {
                            catalog.heroes.keys().cloned().collect()
                        };
                        let entries = ids.iter().skip(start).take(limit).map(|id| {
                            let hero = &catalog.heroes[id];
                            if section == "skills" {
                                json!({"id":id,"name":hero.name,"mechanics":hero.mechanics,"imprints":hero.imprints})
                            } else {
                                json!({"id":id,"name":hero.name,"role":hero.role,"element":hero.element,"scaling":hero.scaling,"base":hero.base,"passive":hero.passive,"crit":hero.crit,"skills":hero.skills,"style":hero.recommended(),"evidence":hero.evidence,"crit_need":hero.crit_needed(),"crit_damage_only":hero.crit_damage_only,"gear_sets":hero.gear_sets,"useful":Goal::default().effective_attributes(hero)})
                            }
                        }).collect::<Vec<_>>();
                        (ids.len(), entries)
                    }
                    "equipment" => {
                        let data = read_inventory()?;
                        let entries = data.items.iter().skip(start).take(limit).enumerate().map(|(index, piece)| {
                            json!({"index":index+start,"slot":SLOTS[piece.slot],"set":SETS[piece.set].1,"level":piece.level,"grade":piece.grade,
                                "enhance":piece.enhance,"locked":piece.locked,"main":piece.main,"subs":piece.subs,"equipped":!piece.owner.is_empty(),
                                "hero":Worn::wearer(&data.worn,&catalog,piece).map(|owner| &owner.id)})
                        }).collect::<Vec<_>>();
                        (data.items.len(), entries)
                    }
                    _ => return Err("未知资料类型".into()),
                };
                let end = start.saturating_add(entries.len());
                Ok(
                    json!({"total":total,"next":(end<total).then_some(end),"stat_order":LABELS,"entries":entries}),
                )
            }
            "gear_roster" => {
                let inventory = read_inventory()?;
                let request: roster::Request = serde_json::from_value(if args.is_null() {
                    json!({})
                } else {
                    args.clone()
                })
                .map_err(|error| error.to_string())?;
                for goal in request.goals.values() {
                    validate_ui_goal(goal)?;
                }
                let report = request.run(&catalog, &inventory)?;
                let assigned: Vec<_> = report.assigned.iter().map(|entry| {
                    let mut hero = catalog.heroes[&entry.hero].clone();
                    hero.instance.clone_from(&entry.instance);
                    json!({"id":entry.hero,"instance":entry.instance,"name":hero.name,"stats":entry.plan.stats,"overflow":entry.plan.overflow,"accessories":entry.plan.accessories,"sets":entry.plan.sets,"score":entry.plan.score,"score_detail":entry.plan.score_detail,"pattern":entry.plan.combination(),
                        "borrowed":entry.plan.borrowed(&hero,Worn::for_hero(&inventory.worn,&hero)),"useful":entry.goal.effective_attributes(&hero)})
                }).collect();
                let batch = Batch {
                    key: inventory.key().into(),
                    revision: inventory.revision(),
                    digest: batch_digest(&report),
                    request,
                };
                save_json(&config("gear-roster.json"), &batch)?;
                Ok(
                    json!({"stat_order":LABELS,"assigned":assigned,"skipped":report.skipped,"simulation":report.simulation,"status":"待本地预览，未保存"}),
                )
            }
            "gear_hero" => {
                let query = args["query"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_lowercase();
                let inventory = read_inventory().ok();
                let heroes: Vec<_> = catalog.heroes.values().filter(|hero| {
                    if query.is_empty() {
                        inventory.as_ref().is_some_and(|data| data.worn.iter().any(|record| record.matches(hero)))
                    } else {
                        [&hero.name, &hero.id, &hero.english].iter().any(|text| text.to_lowercase().contains(&query))
                    }
                }).take(24).map(|hero| {
                    let current = inventory.as_ref().and_then(|data| data.current_build(hero));
                    let accessories = Accessories::default().resolve(hero, inventory.as_ref()).ok();
                    let exclusive = Accessories::exclusive(hero, inventory.as_ref()).and_then(|item| {
                        let range = item.range?;
                        Some(json!({"code":item.code,"name":item.name,"stat":ATTRS[range.attr],"min":range.min,"max":range.max}))
                    });
                    json!({"id":hero.id,"name":hero.name,"role":hero.role,"element":hero.element,"evidence":hero.evidence,"scaling":hero.scaling,"can_crit":hero.crit,"scoring_note":hero.scoring_note(),"references":hero.ranked_builds(),"reference_order":&LABELS[..8],
                        "accessories":accessories,"exclusive":exclusive,
                        "style":hero.recommended(),"crit_need":hero.crit_needed(),"crit_damage_only":hero.crit_damage_only,"gear_sets":hero.gear_sets,"base":hero.base,"passive":hero.passive,
                        "current":current.as_ref().map(|build| build.stats),"overflow":current.as_ref().map(|build| build.overflow),"sets":current.map(|build| build.sets)})
                }).collect();
                Ok(
                    json!({"heroes":heroes,"shared":inventory.is_some(),"stat_order":LABELS,"sets":SETS,"main_stats":ATTRS}),
                )
            }
            "gear_solve" => {
                let inventory = read_inventory()?;
                let hero = catalog
                    .heroes
                    .get(args["hero"].as_str().unwrap_or_default())
                    .ok_or("请用 gear_hero 查找英雄 ID")?;
                let goal: Goal =
                    serde_json::from_value(args.get("goal").cloned().unwrap_or_else(|| json!({})))
                        .map_err(|error| error.to_string())?;
                validate_ui_goal(&goal)?;
                let plans = solve_single(&inventory, hero, &goal)?;
                let record = Worn::for_hero(&inventory.worn, hero);
                self.candidates.clear();
                let mut results = Vec::new();
                for (selected, plan) in plans.iter().enumerate() {
                    let key = token(&inventory, hero, &goal, plan)?;
                    let damage = goal
                        .damage_skill
                        .and_then(|n| goal.formula(&inventory, hero, n))
                        .map(|skill| skill.estimate(plan));
                    results.push(json!({"damage_estimate":damage,"token":key,"stats":plan.stats,"overflow":plan.overflow,"accessories":plan.accessories,"sets":plan.sets,"score":plan.score,"score_detail":plan.score_detail,"pattern":plan.combination(),"mean":plan.mean_score(),
                        "effective_hp":effective_hp(plan.stats),"borrowed":plan.borrowed(hero, record),
                        "wearers":plan.pieces.iter().map(|piece| Worn::wearer(&inventory.worn,&catalog,piece).map(|owner| &owner.name)).collect::<Vec<_>>()}));
                    self.candidates.push(Recommendation {
                        hero: hero.id.clone(),
                        goal: goal.clone(),
                        selected,
                        token: key,
                        note: String::new(),
                    });
                }
                let current = inventory.current_build(hero);
                Ok(
                    json!({"hero":hero.name,"stat_order":LABELS,"slots":SLOTS,"approximate":plans[0].approximate,"useful":goal.effective_attributes(hero),"core":goal.core_attributes(hero).iter().zip(goal.effective_attributes(hero)).map(|(c,u)| *c && u).collect::<Vec<_>>(),
                    "current":current.as_ref().map(|build| build.stats),"current_overflow":current.map(|build| build.overflow),"plans":results}),
                )
            }
            "gear_recommend" => {
                let inventory = read_inventory()?;
                let choice = self
                    .candidates
                    .iter_mut()
                    .find(|candidate| args["token"] == candidate.token)
                    .ok_or("候选编号无效，请重新求解")?;
                let hero = catalog.heroes.get(&choice.hero).ok_or("英雄数据已更新")?;
                let plans = solve_single(&inventory, hero, &choice.goal)?;
                let plan = plans.get(choice.selected).ok_or("候选已过期")?;
                if token(&inventory, hero, &choice.goal, plan)? != choice.token {
                    return Err("当前装备已改变，请重新求解".into());
                }
                let note = args["note"].as_str().unwrap_or_default().trim();
                if note.is_empty() || note.chars().count() > 160 {
                    return Err("请给出 1 到 160 字的推荐理由".into());
                }
                choice.note = note.split_whitespace().collect::<Vec<_>>().join(" ");
                save_json(&config("gear-recommendation.json"), choice)?;
                Ok(
                    json!({"hero":hero.name,"plan":choice.selected + 1,"status":"待玩家在智能配装页查看推荐，未修改穿戴"}),
                )
            }
            _ => Err("未知工具".into()),
        }
    }

    fn dispatch(&mut self, request: &Value) -> Option<Value> {
        let Some(object) = request.as_object() else {
            return Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Invalid Request"}}),
            );
        };
        let id = object.get("id");
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            return Some(
                json!({"jsonrpc":"2.0","id":id.cloned().unwrap_or(Value::Null),"error":{"code":-32600,"message":"Invalid Request"}}),
            );
        };
        let id = id?;
        let result = match method {
            "initialize" => {
                let version = request["params"]["protocolVersion"]
                    .as_str()
                    .filter(|value| matches!(*value, "2024-11-05" | "2025-03-26" | "2025-06-18"))
                    .unwrap_or("2025-11-25");
                json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"e7-gear","version":env!("CARGO_PKG_VERSION")}})
            }
            "ping" => json!({}),
            "tools/list" => tools(),
            "tools/call" => {
                let Some(params) = object.get("params").and_then(Value::as_object) else {
                    return Some(
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"Invalid params"}}),
                    );
                };
                let Some(tool_name) = params.get("name").and_then(Value::as_str) else {
                    return Some(
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"Invalid params"}}),
                    );
                };
                let arguments = params.get("arguments").unwrap_or(&Value::Null);
                let response = self.call(tool_name, arguments);
                let error = response.is_err();
                let text = response
                    .map(|data| data.to_string())
                    .unwrap_or_else(|message| message);
                json!({"isError":error,"content":[{"type":"text","text":text}]})
            }
            _ => {
                return Some(
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}}),
                );
            }
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
}

pub(super) fn serve() -> Result<(), String> {
    const MAX_LINE_BYTES: usize = 1024 * 1024;
    let mut server = Server::default();
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    let mut buf = Vec::with_capacity(4096);
    loop {
        buf.clear();
        let mut oversized = false;
        loop {
            let available = input.fill_buf().map_err(|error| error.to_string())?;
            if available.is_empty() {
                break;
            }
            let newline = available.iter().position(|&b| b == b'\n');
            let take = newline.map_or(available.len(), |pos| pos + 1);
            if !oversized {
                if buf.len().saturating_add(take) <= MAX_LINE_BYTES {
                    buf.extend_from_slice(&available[..take]);
                } else {
                    oversized = true;
                    buf.clear();
                }
            }
            input.consume(take);
            if newline.is_some() {
                break;
            }
        }
        if buf.is_empty() && !oversized {
            break;
        }
        let response = if oversized {
            Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Request too large"}}),
            )
        } else {
            let line = match std::str::from_utf8(&buf) {
                Ok(text) => text.trim(),
                Err(_) => {
                    let err = json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}});
                    writeln!(output, "{err}")
                        .and_then(|()| output.flush())
                        .map_err(|error| error.to_string())?;
                    continue;
                }
            };
            if line.is_empty() {
                continue;
            }
            match serde_json::from_str(line) {
                Ok(request) => server.dispatch(&request),
                Err(_) => Some(
                    json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
                ),
            }
        };
        if let Some(response) = response {
            writeln!(output, "{response}")
                .and_then(|()| output.flush())
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_returns_jsonrpc_errors_for_malformed_requests() {
        let mut server = Server::default();
        let non_obj = server.dispatch(&json!([])).unwrap();
        assert_eq!(non_obj["error"]["code"], -32600);

        let missing_method = server
            .dispatch(&json!({"jsonrpc": "2.0", "id": 7}))
            .unwrap();
        assert_eq!(missing_method["id"], 7);
        assert_eq!(missing_method["error"]["code"], -32600);

        let bad_params = server
            .dispatch(&json!({"jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": 123}))
            .unwrap();
        assert_eq!(bad_params["id"], 8);
        assert_eq!(bad_params["error"]["code"], -32602);
    }

    #[test]
    fn validate_ui_goal_rejects_enhance_above_15() {
        let mut goal = Goal {
            min_enhance: 18,
            ..Default::default()
        };
        assert!(validate_ui_goal(&goal).is_err());
        goal.min_enhance = 15;
        assert!(validate_ui_goal(&goal).is_ok());
    }
}
