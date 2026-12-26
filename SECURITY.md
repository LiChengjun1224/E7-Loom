# 安全政策

## 漏洞报告

如果你发现安全隐患（例如令牌处理、本地配置文件、抓包上传或 MCP 接口相关问题），请勿在公开 Issue 中直接披露细节。请通过 GitHub 仓库页面的 **Security → Report a vulnerability**（Private Vulnerability Reporting）提交报告。

## 隐私边界说明

- 默认的文件导入、配装求解与本地 MCP 服务均在本机运行，不监听网络端口。
- 仅在用户主动触发抓包解析或百里账号云同步时才会发起对应网络请求；请勿在公开 Issue 或 PR 中附带个人 `gear-vault`、`cloud-session.json`、`cloud-device.json` 或原始 `.pcap` 文件。
