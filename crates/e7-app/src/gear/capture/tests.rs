use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

fn sample_account() -> Value {
    json!({
        "sources": {
            "units": [{
                "code": "c1002", "id": "hero-1", "g": 6, "z": 3,
                "d": 4, "opt": "000000100"
            }],
            "stored_units": [],
            "gacha_temp_inventory": [],
            "equips": {
                "inst-weapon": {
                    "code": "e1j6w", "p": "hero-1", "g": 5, "sk": 0, "f": "set_speed",
                    "e": 99999999,
                    "op": [["att", "103"], ["speed", "4"], ["cri", "0.08"], ["att_rate", "0.06"], ["att_rate", "0.04"]]
                },
                "inst-ring": {
                    "code": "ecw5r", "p": "", "g": 5, "sk": 0, "f": "set_max_hp",
                    "e": 99999999,
                    "op": [["acc", "0.13"], ["max_hp_rate", "0.06"]]
                },
                "inst-random": {
                    "code": "e1j6w", "p": "", "g": 5, "sk": 0, "f": "set_armory",
                    "e": 99999999, "op": [["att", "103"]]
                }
            },
            "equip_storage": {
                "inst-art": {
                    "code": "ef101", "p": "hero-1", "g": 1, "sk": 5, "f": "",
                    "e": 99999999, "op": [["att", "100"]]
                },
                "inst-exc": {
                    "code": "exc100201", "p": "hero-1", "g": 5, "sk": 0, "f": "",
                    "e": 0, "op": [["acc", "0.16"], ["ek_c100201", "3"]]
                }
            }
        }
    })
}

#[test]
fn missing_storage_timestamp_excludes_stale_rows_and_reports_coverage() {
    let mut account = sample_account();
    account["sources"]["stored_units"] = json!([{"code":"c1001","id":"gone"}]);
    account["sources"]["equip_storage"]["old"] = account["sources"]["equips"]["inst-ring"].clone();
    account["sourceTimes"] = json!({"equip_storage":null,"stored_units":null});
    let (doc, report) = prepare_export(&account).unwrap();
    assert_eq!(report.items, 2);
    assert_eq!(report.heroes, 1);
    assert_eq!(report.artifacts, 0);
    account["sources"]["equips"]["inst-weapon"]["p"] = json!("gone");
    let (fresh, _) = prepare_export(&account).unwrap();
    assert!(
        fresh["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["equippedById"].is_null())
    );
    assert_eq!(report.skipped, 1);
    assert_eq!(doc["coverage"]["equipStorage"], false);
    assert!(report.notes.iter().any(|n| n.contains("装备仓库未采集")));
    account["sources"]["equips"]["inst-ring"]["id"] = json!("inst-weapon");
    assert!(prepare_export(&account).is_err());
    account["sources"]["equips"] = Value::Null;
    assert!(prepare_export(&account).is_err());
}

#[test]
fn explicit_import_excludes_uncaptured_storage_only() {
    let mut doc = json!({"coverage":{"heroStorage":false,"equipStorage":false},
        "heroes":[{"id":"one"},{"id":"two","storage":true}],
        "items":[{"id":"first"},{"id":"second","storage":1}]});
    let mut notes = Vec::new();
    assert!(normalize_import(&mut doc, &mut notes));
    assert_eq!(doc["heroes"], json!([{"id":"one"}]));
    assert_eq!(doc["items"], json!([{"id":"first"}]));
    assert_eq!(notes.len(), 2);
    assert!(!normalize_import(&mut doc, &mut Vec::new()));
}

#[test]
fn damaged_snapshot_never_replaces_a_good_export() {
    let path = std::env::temp_dir().join(format!("e7-capture-test-{}.json", std::process::id()));
    let mut account = sample_account();
    save_export(&account, path.clone()).unwrap();
    let good = fs::read(&path).unwrap();
    let mut partial = account.clone();
    partial["sourceTimes"] = json!({"equip_storage": null});
    assert!(
        save_export(&partial, path.clone())
            .err()
            .unwrap()
            .contains("神器")
    );
    assert_eq!(fs::read(&path).unwrap(), good);
    for (field, message) in [("units", "英雄"), ("equips", "装备")] {
        let mut partial = account.clone();
        partial["sources"][field] = json!([]);
        assert!(
            save_export(&partial, path.clone())
                .unwrap_err()
                .contains(message)
        );
        assert_eq!(fs::read(&path).unwrap(), good);
    }
    let mut broken = account.clone();
    broken["sources"]["equips"]["inst-weapon"]["p"] = json!("unknown");
    assert!(
        save_export(&broken, path.clone())
            .unwrap_err()
            .contains("穿戴者")
    );
    assert_eq!(fs::read(&path).unwrap(), good);
    broken["sources"]["equips"]["inst-weapon"]["p"] = json!(0);
    assert!(prepare_export(&broken).is_ok());
    account["sources"]["equips"]["inst-ring"]["op"][0][1] = json!(0);
    assert!(save_export(&account, path.clone()).is_err());
    assert_eq!(fs::read(&path).unwrap(), good);
    fs::remove_file(path).unwrap();
}

#[test]
fn newer_equipment_tables_require_all_previous_templates_and_valid_power() {
    let base = statics();
    let mut next = Static::decode(catalog::UPDATED, EMBEDDED).unwrap();
    assert!(next.covers(base));
    let mut account = sample_account();
    account["sources"]["equips"]["inst-ring"]["code"] = json!("new_ring");
    let template = next.equip["ecw5r"].clone();
    next.equip.insert("new_ring".into(), template);
    assert!(next.covers(base));
    assert_eq!(convert_with_tables(&account, &next).unwrap().1, 1);
    assert_eq!(convert_account_data(&account).unwrap().1, 2);
    next.power[15] = 0.;
    assert!(!next.covers(base));
    next.power[15] = base.power[15];
    next.equip.remove("ecw5r");
    assert!(!next.covers(base));
}

#[test]
fn export_recovers_unknown_template_only_with_consistent_raw_stats() {
    let mut item = json!({
        "code":"econs_2n", "level":0, "enhance":15, "set":"SpeedSet",
        "main":{"type":"AttackPercent","value":0}, "op":[["att_rate",0.13]],
        "substats":[{"type":"Speed","value":5}]
    });
    let doc = json!([item]);
    let data = crate::gear::Inventory::parse_export(std::path::Path::new("fixture"), &[], &doc)
        .unwrap()
        .unwrap();
    let piece = &data.items[0];
    assert_eq!(SLOT_KEYS[piece.slot], "Necklace");
    assert_eq!(piece.level, 88);
    assert_eq!(piece.main.amount, 65.);
    assert_eq!(piece.subs[0].amount, 5.);

    item["gear"] = json!("Weapon");
    assert!(recover_unknown_piece(&item).is_none());
    item["gear"] = json!("Necklace");
    item["op"] = json!([["def_rate", 0.13]]);
    assert!(recover_unknown_piece(&item).is_none());
    item["op"] = json!([]);
    assert!(recover_unknown_piece(&item).is_none());
}

#[test]
fn export_recovers_sets_from_game_ids() {
    let mut doc = json!({"items": [
        {"f":"set_might"},
        {"f":"set_chase", "set":null},
        {"f":"set_opener", "set":""},
        {"f":"set_weak", "set":"WeakSet"},
        {"f":"set_armory"},
        {"f":"set_chase", "set":"SpeedSet"},
        {"set":"set_chase"}
    ]});
    for item in doc["items"].as_array_mut().unwrap() {
        item["gear"] = json!("Weapon");
        item["level"] = json!(90);
        item["enhance"] = json!(15);
        item["main"] = json!({"type":"Attack","value":525});
        item["substats"] = json!([]);
    }
    let data = crate::gear::Inventory::parse_export(std::path::Path::new("fixture"), &[], &doc)
        .unwrap()
        .unwrap();
    let sets: Vec<_> = data.items.iter().map(|item| SETS[item.set].0).collect();
    assert_eq!(
        sets,
        [
            "FervorSet",
            "PursuitSet",
            "WarfareSet",
            "WeakeningSet",
            "SpeedSet",
            "PursuitSet"
        ]
    );
}

#[test]
fn account_data_converts_with_static_tables() {
    let response = json!({"game_account": {"account_data": sample_account()}});
    let (doc, report) = convert_response(&response).unwrap();
    assert_eq!(report.heroes, 1);
    assert_eq!(report.items, 2);
    let hero = &doc["heroes"][0];
    assert_eq!(hero["artifact"], "ef101");
    assert_eq!(doc["artifacts"][0]["limitBreak"], 5);
    assert_eq!(doc["artifacts"][0]["id"], "inst-art");
    assert_eq!(hero["exclusiveEquipment"], "exc100201");
    assert_eq!(hero["exclusiveValue"], 16);
    let data = crate::gear::Inventory::parse_export(std::path::Path::new("fixture"), &[], &doc)
        .unwrap()
        .unwrap();
    let db = crate::gear::Catalog::embedded().unwrap();
    let (slot, index, note) =
        crate::gear::skills::exclusive(&db.heroes["c1002"], Some(&data)).unwrap();
    assert_eq!((slot, index), (2, 3));
    assert!(note.contains("无法恢复"));
    let weapon = doc["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["gear"] == "Weapon")
        .unwrap();
    assert_eq!(weapon["set"], "SpeedSet");
    assert_eq!(weapon["enhance"], 15);
    assert_eq!(weapon["main"], json!({"type": "Attack", "value": 515}));
    assert_eq!(weapon["equippedById"], "hero-1");
    let subs: Vec<_> = weapon["substats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|stat| (stat["type"].as_str().unwrap(), stat["value"].clone()))
        .collect();
    assert!(subs.contains(&("AttackPercent", json!(10))), "{subs:?}");
    assert!(subs.contains(&("Speed", json!(4))), "{subs:?}");
    assert!(
        subs.contains(&("CriticalHitChancePercent", json!(8))),
        "{subs:?}"
    );
    let ring = doc["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["gear"] == "Ring")
        .unwrap();
    assert_eq!(ring["set"], "HealthSet");
    assert_eq!(
        ring["main"],
        json!({"type": "EffectivenessPercent", "value": 65})
    );
    assert_eq!(report.skipped, 1);
    // 转出文档可被现有解析层直接读入。
    let path = std::env::temp_dir().join(format!(
        "capture-convert-{}-{}.json",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
    let inventory = Inventory::load(&path).unwrap();
    let _ = fs::remove_file(&path);
    assert_eq!(inventory.items.len(), 2);
    assert_eq!(inventory.worn.len(), 1);
}

#[test]
fn temp_inventory_and_non_hero_units_are_preserved() {
    let mut account = sample_account();
    account["sources"]["gacha_temp_inventory"] = json!([
        {"code": "c1002", "count": 2},
        {"code": "c1002", "count": 1},
        {"code": "c2001", "count": 1}
    ]);
    account["sources"]["units"]
        .as_array_mut()
        .unwrap()
        .push(json!({"code": "m0063", "id": "m-1", "g": 6}));
    account["sources"]["units"]
        .as_array_mut()
        .unwrap()
        .push(json!({"code": "s0001", "id": "s-1", "g": 5}));
    account["sources"]["stored_units"] = Value::Null;
    account["sourceTimes"] = json!({
        "units": "2026-12-17T00:00:00Z",
        "stored_units": null,
        "gacha_temp_inventory": "2026-12-17T00:00:00Z",
        "equip_storage": "2026-12-17T00:00:00Z"
    });
    let response = json!({"game_account": {"account_data": account}});
    let (doc, report) = convert_response(&response).unwrap();
    assert_eq!(report.heroes, 3);
    assert_eq!(
        report.notes,
        vec!["英雄仓库未采集", "未识别装备或套装 1 件"]
    );
    let temp: Vec<_> = doc["heroes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|hero| hero["temporary"] == true)
        .collect();
    assert_eq!(temp.len(), 2);
    let c1002 = temp.iter().find(|hero| hero["code"] == "c1002").unwrap();
    assert_eq!(c1002["id"], "temp:c1002");
    assert_eq!(c1002["count"], 3);
    assert_eq!(doc["otherUnits"].as_array().unwrap().len(), 2);
    assert_eq!(doc["coverage"]["heroStorage"], false);
    assert_eq!(doc["coverage"]["tempInventory"], true);
    assert_eq!(doc["coverage"]["otherUnits"], 2);
    // 临时副本不生成独立 Worn 实例，不影响原英雄的装备、神器与刻印归属。
    let data = crate::gear::Inventory::parse_export(std::path::Path::new("fixture"), &[], &doc)
        .unwrap()
        .unwrap();
    assert_eq!(data.worn.len(), 1);
    assert!(!data.worn[0].stored);
}

#[test]
fn stored_units_are_marked_with_storage_flag() {
    let mut account = sample_account();
    account["sources"]["stored_units"] = json!([
        {"code": "c1123", "id": "stored-1", "g": 5},
        {"code": "c1002", "id": "hero-1", "g": 6}
    ]);
    let (doc, _) = convert_account_data(&account).unwrap();
    assert_eq!(doc["coverage"]["heroStorage"], true);
    let stored = doc["heroes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["id"] == "stored-1")
        .unwrap();
    assert_eq!(stored["storage"], true);
    let active = doc["heroes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["id"] == "hero-1")
        .unwrap();
    assert!(active.get("storage").is_none());
    let inv = crate::gear::Inventory::parse_export(std::path::Path::new("fixture"), &[], &doc)
        .unwrap()
        .unwrap();
    assert!(
        inv.worn
            .iter()
            .any(|w| w.instance.as_deref() == Some("stored-1") && w.stored)
    );
    assert!(
        inv.worn
            .iter()
            .any(|w| w.instance.as_deref() == Some("hero-1") && !w.stored)
    );
}

#[test]
fn strip_link_filters_game_ports() {
    let mut packet = vec![0u8; 14];
    packet[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
    let mut ip = vec![0u8; 40];
    ip[0] = 0x45;
    ip[2..4].copy_from_slice(&40u16.to_be_bytes());
    ip[9] = 6;
    ip[20..22].copy_from_slice(&50000u16.to_be_bytes());
    ip[22..24].copy_from_slice(&3333u16.to_be_bytes());
    packet.extend_from_slice(&ip);
    assert_eq!(strip_link(1, &packet).map(<[u8]>::len), Some(40));
    assert_eq!(strip_link(101, &ip).map(<[u8]>::len), Some(40));
    let mut other = ip.clone();
    other[22..24].copy_from_slice(&443u16.to_be_bytes());
    assert!(strip_link(101, &other).is_none());
    let mut v6 = vec![0u8; 40];
    v6[0] = 0x60;
    assert!(strip_link(101, &v6).is_none());

    // 畸形 IPv4 包：总长度字段小于首部+TCP 长度，不得越界 panic。
    let mut truncated = [0u8; 40];
    truncated[0] = 0x45;
    truncated[2..4].copy_from_slice(&21u16.to_be_bytes());
    truncated[9] = 6;
    truncated[20..22].copy_from_slice(&5222u16.to_be_bytes());
    assert!(strip_link(101, &truncated).is_none());
}

#[test]
fn sniffer_starts_and_stops_on_windows() {
    #[cfg(windows)]
    {
        match Sniffer::start() {
            Ok(sniffer) => {
                std::thread::sleep(std::time::Duration::from_millis(200));
                let outcome = sniffer.finish().unwrap();
                let path = outcome.path;
                let mut header = [0u8; 24];
                let mut file = fs::File::open(&path).unwrap();
                use std::io::Read as _;
                file.read_exact(&mut header).unwrap();
                assert_eq!(header[..4], [0xd4, 0xc3, 0xb2, 0xa1]);
                assert_eq!(u32::from_le_bytes(header[20..24].try_into().unwrap()), 101);
                let _ = fs::remove_file(&path);
            }
            Err(error) if error.contains("Npcap") => {}
            Err(error) => panic!("{error}"),
        }
    }
}

#[test]
fn stop_waits_for_final_packet_count() {
    let stop = Arc::new(AtomicBool::new(false));
    let packets = Arc::new(AtomicUsize::new(0));
    let payload_bytes = Arc::new(AtomicU64::new(0));
    let flag = stop.clone();
    let count = packets.clone();
    let bytes = payload_bytes.clone();
    let thread = std::thread::spawn(move || {
        while !flag.load(Ordering::Relaxed) {
            std::thread::yield_now();
        }
        count.fetch_add(1, Ordering::Relaxed);
        bytes.fetch_add(128, Ordering::Relaxed);
        Ok((PathBuf::from("final.pcap"), 0))
    });
    let sniffer = Sniffer {
        stop,
        packets,
        payload_bytes,
        thread: Some(thread),
    };
    let outcome = sniffer.finish().unwrap();
    assert_eq!(outcome.packets, 1);
    assert_eq!(outcome.payload_bytes, 128);
    assert_eq!(outcome.dropped, 0);
}

#[test]
fn abandoning_sniffer_stops_worker() {
    let stop = Arc::new(AtomicBool::new(false));
    drop(Sniffer {
        stop: stop.clone(),
        packets: Default::default(),
        payload_bytes: Default::default(),
        thread: None,
    });
    assert!(stop.load(Ordering::Relaxed));
}

#[test]
fn deduper_drops_cross_interface_duplicates_and_counts_payload() {
    fn build_ipv4_tcp(src_port: u16, dst_port: u16, seq: u32, payload: &[u8]) -> Vec<u8> {
        let total = (40 + payload.len()) as u16;
        let mut pkt = vec![0u8; 40];
        pkt[0] = 0x45; // IPv4, IHL=20
        pkt[2..4].copy_from_slice(&total.to_be_bytes());
        pkt[9] = 6; // TCP
        pkt[12..16].copy_from_slice(&[10, 0, 0, 1]);
        pkt[16..20].copy_from_slice(&[1, 2, 3, 4]);
        pkt[20..22].copy_from_slice(&src_port.to_be_bytes());
        pkt[22..24].copy_from_slice(&dst_port.to_be_bytes());
        pkt[24..28].copy_from_slice(&seq.to_be_bytes());
        pkt[32] = 0x50; // TCP header len = 20
        pkt[33] = 0x18; // PSH+ACK
        pkt.extend_from_slice(payload);
        pkt
    }
    let mut a = build_ipv4_tcp(55000, 5222, 100, b"hello-e7");
    let mut b = a.clone();
    b[8] = 63; // 跨网桥 TTL 变化仍应判为同一帧
    let c = build_ipv4_tcp(55000, 5222, 108, b"next-chunk");

    assert_eq!(tcp_payload_len(&a), 8);
    assert_eq!(tcp_payload_len(&build_ipv4_tcp(55000, 5222, 100, b"")), 0);
    assert!(strip_link(101, &a).is_some());

    let mut deduper = PacketDeduper::new();
    assert!(deduper.accept(&a));
    assert!(!deduper.accept(&b));
    assert!(deduper.accept(&c));
    // 改变载荷字节即使同 seq 也不能误去重
    a[40] ^= 0xff;
    assert!(deduper.accept(&a));
}

#[test]
fn proxy_unwrapper_extracts_http_connect_and_socks5_game_tunnels() {
    let mut unwrapper = ProxyUnwrapper::new(vec![7897]);

    let loopback_tcp = |src_port, dst_port, seq, ack, payload: &[u8]| {
        build_raw_ipv4_tcp(
            Ipv4TcpHeader {
                src_ip: [127, 0, 0, 1],
                dst_ip: [127, 0, 0, 1],
                src_port,
                dst_port,
                seq,
                ack,
                flags: 0x18,
                window: 65535,
            },
            payload,
        )
    };

    // 1. 非游戏端口（443）应直接忽略，不产出任何包
    let p443 = loopback_tcp(
        40001,
        7897,
        1000,
        1,
        b"CONNECT epic-down.game.playstove.com:443 HTTP/1.1\r\nHost: epic-down.game.playstove.com:443\r\n\r\n",
    );
    assert!(unwrapper.process(&p443).is_empty());
    let p443_resp = loopback_tcp(
        7897,
        40001,
        2000,
        1095,
        b"HTTP/1.1 200 Connection Established\r\n\r\nignored-tls",
    );
    assert!(unwrapper.process(&p443_resp).is_empty());

    // 2. HTTP CONNECT 到 3333：解出标准 3 次握手 + 端口重写为 3333 的有效载荷包
    let req = b"CONNECT e7.game.server:3333 HTTP/1.1\r\nHost: e7.game.server:3333\r\n\r\n";
    let resp = b"HTTP/1.1 200 Connection Established\r\n\r\n";
    let c1 = loopback_tcp(40002, 7897, 1000, 1, req);
    assert!(unwrapper.process(&c1).is_empty());
    let s1 = loopback_tcp(7897, 40002, 5000, 1000 + req.len() as u32, resp);
    let handshake = unwrapper.process(&s1);
    assert_eq!(handshake.len(), 3);
    assert!(strip_link(101, &handshake[0]).is_some());

    let game_data = b"\x13\x42\xaf\xfdhello-game";
    let s2 = loopback_tcp(
        7897,
        40002,
        5000 + resp.len() as u32,
        1000 + req.len() as u32,
        game_data,
    );
    let unwrapped = unwrapper.process(&s2);
    assert_eq!(unwrapped.len(), 1);
    let pkt = &unwrapped[0];
    assert!(strip_link(101, pkt).is_some());
    assert_eq!(u16::from_be_bytes([pkt[20], pkt[21]]), 3333);
    assert_eq!(u16::from_be_bytes([pkt[22], pkt[23]]), 40002);
    assert_eq!(u32::from_be_bytes(pkt[24..28].try_into().unwrap()), 5000);
    assert_eq!(tcp_payload_len(pkt), game_data.len());
    assert_eq!(&pkt[40..], game_data);
    assert_eq!(internet_checksum(0, &pkt[..20]), 0);

    // 3. SOCKS5 到 5222（IPv4 地址类型）
    let mut s5_c = vec![5, 1, 0, 5, 1, 0, 1, 1, 2, 3, 4];
    s5_c.extend_from_slice(&5222u16.to_be_bytes());
    let mut s5_s_with_data = vec![5, 0, 5, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    let p_c = loopback_tcp(40003, 7897, 300, 1, &s5_c);
    assert!(unwrapper.process(&p_c).is_empty());
    s5_s_with_data.extend_from_slice(b"abc");
    let p_s = loopback_tcp(7897, 40003, 900, 300 + s5_c.len() as u32, &s5_s_with_data);
    let out = unwrapper.process(&p_s);
    assert_eq!(out.len(), 4); // 3-way handshake + trailing "abc"
    assert_eq!(u16::from_be_bytes([out[3][20], out[3][21]]), 5222);
    assert_eq!(&out[3][40..], b"abc");

    // 4. 代理端口解析
    assert_eq!(
        parse_port_from_proxy_spec("http://127.0.0.1:7897"),
        vec![7897]
    );
    assert_eq!(
        parse_port_from_proxy_spec("http=127.0.0.1:10809;https=localhost:10809"),
        vec![10809]
    );
    assert!(parse_port_from_proxy_spec("http://192.168.1.2:7897").is_empty());
}

#[test]
fn empty_pcap_is_rejected_before_upload() {
    let path = std::env::temp_dir().join(format!(
        "capture-empty-{}-{}.pcap",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::write(&path, []).unwrap();
    let error = upload_pcap(&path, "pcap-file").unwrap_err();
    let _ = fs::remove_file(&path);
    assert!(error.contains("抓包文件为空"), "{error}");
}

#[test]
fn pcap_header_is_linktype_raw() {
    let mut bytes = Vec::new();
    write_pcap_header(&mut bytes).unwrap();
    write_pcap_record(&mut bytes, 1, 2, &[0x45, 0x00]).unwrap();
    assert_eq!(bytes[..4], [0xd4, 0xc3, 0xb2, 0xa1]);
    assert_eq!(u32::from_le_bytes(bytes[20..24].try_into().unwrap()), 101);
    assert_eq!(bytes.len(), 24 + 16 + 2);
}

#[test]
fn schannel_revoke_detection_covers_all_curl_versions_and_backends() {
    assert_eq!(
        parse_schannel_revoke(
            "curl 8.23.0 (Windows) libcurl/8.23.0 Schannel zlib/1.3.2 WinIDN WinLDAP\n"
        ),
        SchannelRevoke::BestEffort
    );
    assert_eq!(
        parse_schannel_revoke("curl 7.70.0 (Windows) libcurl/7.70.0 Schannel"),
        SchannelRevoke::BestEffort
    );
    assert_eq!(
        parse_schannel_revoke("curl 7.69.1 (Windows) libcurl/7.69.1 Schannel"),
        SchannelRevoke::NoRevokeOnly
    );
    assert_eq!(
        parse_schannel_revoke("curl 7.55.1 (Windows) libcurl/7.55.1 WinSSL"),
        SchannelRevoke::NoRevokeOnly
    );
    assert_eq!(
        parse_schannel_revoke("curl 8.10.0 (x86_64-pc-linux-gnu) libcurl/8.10.0 OpenSSL/3.0.13"),
        SchannelRevoke::None
    );
    assert_eq!(
        parse_schannel_revoke("curl 7.40.0 (Windows) libcurl/7.40.0 WinSSL"),
        SchannelRevoke::None
    );
    assert_eq!(parse_schannel_revoke(""), SchannelRevoke::None);
}

#[test]
fn curl_command_places_disable_rc_first_and_applies_revoke_strategy() {
    let default_cmd = curl_command().unwrap();
    let default_args: Vec<_> = default_cmd.get_args().collect();
    assert_eq!(
        default_args.first().copied(),
        Some(std::ffi::OsStr::new("-q"))
    );

    let fallback_cmd = curl_command_no_revoke().unwrap();
    let fallback_args: Vec<_> = fallback_cmd.get_args().collect();
    assert_eq!(
        fallback_args.first().copied(),
        Some(std::ffi::OsStr::new("-q"))
    );

    #[cfg(windows)]
    if can_retry_without_revoke() {
        assert_eq!(
            default_args.get(1).copied(),
            Some(std::ffi::OsStr::new("--ssl-revoke-best-effort"))
        );
        assert_eq!(
            fallback_args.get(1).copied(),
            Some(std::ffi::OsStr::new("--ssl-no-revoke"))
        );
    }
}

#[test]
fn dictionary_ids_keep_hero_gear_and_accessories_linked() {
    let mut account = sample_account();
    let mut hero = account["sources"]["units"][0].take();
    hero["id"] = json!(0);
    account["sources"]["units"] = json!({"hero-1":hero});
    account["sources"]["equips"]["inst-weapon"]["id"] = json!("0");
    let (doc, _) = prepare_export(&account).unwrap();
    assert_eq!(doc["heroes"][0]["id"], "hero-1");
    assert_eq!(doc["exclusives"][0]["id"], "inst-exc");
    assert_eq!(doc["artifacts"][0]["id"], "inst-art");
    assert!(
        doc["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["ingameId"] == "inst-weapon" && row["equippedById"] == "hero-1")
    );
}
