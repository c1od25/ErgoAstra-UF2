# 贡献指南

[English](CONTRIBUTING.md) | **简体中文**

> [!IMPORTANT]
> 本项目当前所有文档均由 AI 模型编写，尚未完成人工修改与校对。内容可能存在错误或遗漏，请仔细甄别，并在操作前核实关键信息。后续将逐步完成人工修改与校对。

请从 `main` 分支开始，说明用户能看到的变化及其局限。请勿在公开贡献中加入内部工具、实机测量数据或设备日志。

请使用虚构的标识符。不要提交设备存储镜像、凭据、日志、构建产物、专有 SDK 或未经授权的素材。请在拉取请求中列出来源、作者、许可证和修改内容，保留上游声明，并确认你有权按照相关文件的许可条款提交这些内容。

涉及 ZMK 的工作（包括使用 AI 辅助的部分）须遵守[洁净室开发要求](https://zmk.dev/docs/development/contributing/clean-room)。开发 ZMK 功能时，不得研读 GPL 源码或复用非 MIT 许可的实现。桌面端代码应独立维护。

使用合成数据运行 `./scripts/test.sh`，列出命令、结果和未验证项。使用 AI 时说明参与范围和人工审查情况。

[AGENTS.md](AGENTS.md) · [主机测试](https://github.com/c1od25/ErgoAstra/blob/main/doc/TESTING.zh-CN.md) · [架构与依赖](https://github.com/c1od25/ErgoAstra/blob/main/doc/ARCHITECTURE.zh-CN.md) · [AI 辅助开发](https://github.com/c1od25/ErgoAstra/blob/main/doc/AI_DEVELOPMENT.zh-CN.md)
