# 贡献指南

感谢关注 **E7-Loom**！欢迎通过 Issue 或 Pull Request 参与改进。

## 开发环境

- Windows 10 / 11
- Rust stable toolchain（见 `Cargo.toml`：`edition = "2024"`）
- Python 3.11+（仅用于 `scripts/` 下的离线数据刷新与回归校验脚本）

## 常用命令

```powershell
# 编译主程序链路（不含开发期工具 e7-ocr）
cargo build --locked

# 运行核心单元测试
cargo test --locked -p e7-core

# 运行主程序链路测试（不含离线资源包也可通过）
cargo test --locked --workspace --exclude e7-ocr
```

## 提交规范

- 保持改动聚焦，避免无关格式化或顺手重构。
- 新增依赖、修改数据格式或配置契约前，建议先开 Issue 讨论。
- **严禁提交**以下内容：
  - 从游戏客户端或第三方提取的离线资源包（`assets/ui/gear-art.zip`、`skill-art.zip`、`effect-art.zip` 等）。
  - 个人账号导出的装备文件、抓包文件（`.pcap` / `.pcapng`）、云同步快照或登录令牌。
  - 构建产物、临时缓存与运行期失败截图。
- 与代码改动配套补充或更新相关测试，并在 PR 描述中说明验证命令与结果。

## 许可协议

向本项目提交贡献即表示你同意你的贡献遵循根目录 [LICENSE](LICENSE)（AGPL-3.0）发布。
