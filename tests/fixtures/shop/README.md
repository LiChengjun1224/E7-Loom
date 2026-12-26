# 截图 Fixture 说明

真实游戏截图，Rust 回放测试（`crates/e7-vision/tests/*.rs`）通过
`CARGO_MANIFEST_DIR` 相对定位读取本目录。分辨率统一为 2880×1704。

## 已入库的截图（6 张）

| 文件 | 内容 | 消费方 |
| --- | --- | --- |
| `shop_with_covenant.png` | 商店列表含圣约书签 | `ratio_anchor_consistency.rs`、`dialog_verify_replay.rs` |
| `shop_with_mystic.png` | 商店列表含神秘奖牌 | `ratio_anchor_consistency.rs`、`dialog_verify_replay.rs` |
| `shop_empty.png` | 空商店 | `ocr_replay.rs`、`digit_reader.rs` |
| `shop_empty_with_dialogue.png` | 带 NPC 对话气泡的空商店 | `ocr_replay.rs`、`dialog_verify_replay.rs` |
| `purchase_dialog_wrong_item.png` | 非目标商品购买弹窗 | `dialog_verify_replay.rs`、`ratio_anchor_consistency.rs` |
| `refresh_dialog.png` | 刷新确认弹窗 | `dialog_verify_replay.rs`、`ratio_anchor_consistency.rs` |

`test_image_replay.py:34` 的 `test_expected_real_shop_fixtures_are_present`
锁定这 6 个文件名，缺任何一张都会失败。

## 未入库但代码会按名探测的截图

以下文件当前**不存在**，对应测试会被 `skipif` 跳过。补齐后严格验证会自动启用：

- `shop_with_items.png` — 含目标物品的商店列表
- `purchase_dialog_covenant.png` — 圣约书签购买确认弹窗
- `purchase_dialog_mystic.png` — 神秘奖牌购买确认弹窗

## 截图要求

- 分辨率：与游戏窗口一致（当前 6 张均为 2880×1704）
- 格式：PNG
- 内容：清晰可见，没有遮挡
- 允许带人工红框标注；测试只验证检测链路是否仍能识别目标

## 注意

`crates/e7-vision` 的回放测试失败时会把「截图 + JSON」写到
`crates/e7-vision/failures/`（相对于 crate 的工作目录），**跑测试会重新生成该目录**，
它不是入库内容。
