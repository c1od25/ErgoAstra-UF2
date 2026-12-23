# ErgoAstra · UF2 更新器

[English](README.md) | **简体中文** · [第三方许可清单](https://github.com/c1od25/ErgoAstra/blob/main/doc/THIRD_PARTY_LICENSES.zh-CN.md)

> [!IMPORTANT]
> 本项目文档在 AI 模型的辅助下编写，尚未完成人工修改与校对。内容可能存在错误或遗漏，请仔细甄别，并在操作前核实关键信息。后续将逐步完成人工修改与校对。

> **射频性能：尚未验证射频性能是否符合预期。** 暂不对通信距离、时延、吞吐量或可靠性作出承诺。

[项目主页](https://github.com/c1od25/ErgoAstra/blob/main/README.zh-CN.md) · [写盘保护机制](docs/WRITE_SAFETY.zh-CN.md)

`ea-updater` 是面向 EA3 和 EAair 的命令行固件更新工具，使用 Rust 编写。Windows x64 支持设备识别、UF2 写入及重连验证；Linux 支持离线校验固件包。

三个设备角色为左半区（`left`）、右半区（`right`）和 2.4 GHz USB 接收器（Dongle），命令行角色名为 `dongle`。

## 更新流程

下图展示 Windows HID 常规更新和两种续刷情况。自动补刷条件和 EAair 特例见[中断恢复](#中断恢复)。

```mermaid
flowchart TB
    A["校验镜像和目标"] --> B["核对 UID 和 USB 位置"]
    B --> V["核对引导卷"]
    V --> C["向引导卷写入 UF2"]
    C --> D{"重连后构建匹配？"}
    D -->|是| E["标记为已验证"]
    D -->|未确认| F["保留会话以便恢复"]
    G["resume"] --> H["复核镜像和会话"]
    H -->|已验证| I["跳过"]
    H -->|写入结果不明| D
```

**Windows 更新路径：** 校验镜像与目标 → 核对 UID 和 USB 位置 → 写入 UF2 → 重连后核对版本与 Build ID。

1. [校验固件包并识别设备](#固件校验与设备识别)。`verify`、`scan` 和 `flash --dry-run` 均为只读操作。
2. 已支持 `HID_1` 的设备可在确认预演结果后[写入固件](#固件写入)。旧版固件请先查阅[首次安装](#首次安装)。
3. 设备重连后，更新器核对版本和 Build ID。若更新中断，请保留原固件包、会话文件及 USB 连接位置，按[恢复流程](#中断恢复)处理。

> **更新或回退前请注意：** EA3 和 EAair 在 Build ID 变化后，首次启动会重置模式、端点、无线偏好、外部供电和灯光设置，保留蓝牙配对和 Studio 键位。设备成功记录新 Build ID 后会再重启一次，请保持连接。重刷同一构建会保留这些偏好。

## 首次安装

**文件名说明：** 下表和命令使用固件包示例文件名。产品仓本地完整构建生成 `left.uf2`、`right.uf2` 和 `dongle.uf2`。该目录不能直接用于 `--package`，整包还需包含 `firmware.json` 和 `SHA256SUMS`。校验单个本地镜像时，使用 `--file` 并提供预期的 SHA-256 摘要。

旧固件没有 `HID_1` 时，默认扫描找不到设备。可按下表手动安装；支持旧串口协议的 EA3 另见[迁移说明](#兼容旧版-ea3)。

每次只连接一块电路板。进入 UF2 模式后，仅将**与该设备角色对应的应用镜像**复制到引导盘。等待设备重启后再连接下一块板。切勿复制整个目录或写入 `settings_reset`。

EA3 接收器使用 TinyUF2。引导卷标为 `S3DKC1BOOT`，更新器核对的 `Board-ID` 为 `ESP32S3-DevKitC-v1.0`。升级后只接原生 USB 即可。
左右半区和 EAair 接收器的 `Board-ID` 为 `nRF52840-nicenano`。仅对 EAair 接收器，更新器还接受
`nRF52840-pca10059-v1`，并在挂载和写入时核对引导 USB 序列号与应用 UID。仅凭 `Board-ID` 无法区分左右半区。

| 产品 | 左 | 右 | 接收器 |
|---|---|---|---|
| EA3 | `EA3_ea3_left.uf2` | `EA3_ea3_right.uf2` | `EA3-ESP32S3-screen_tinyuf2.uf2` |
| EAair | `EAair_left.uf2` | `EAair_right.uf2` | `EAair_dongle.uf2` |

## 固件校验与设备识别

在解压后的目录打开 PowerShell。`verify` 只读文件；`scan` 只查询 HID，
`--dry-run` 额外核对 Windows USB 位置，均不请求重启。

```powershell
.\ea-updater.exe verify --package .\EA3
.\ea-updater.exe verify --package .\EAair
.\ea-updater.exe scan
.\ea-updater.exe flash --model EA3 --package .\EA3 --dry-run
```

`scan` 输出 JSON。首次手动刷入前旧固件没有 `HID_1`，不出现在默认扫描中。
型号及角色由应用 Target ID 判断；UID 取自 HWINFO，与 USB 序列号比对。
同型号同角色接入多块时按 UID 逐一选择。整套选择按角色，不推断无线配对关系。

## 固件写入

**以下命令可能写入设备。** 请按需选择一条，并将 `DEVICE_UID` 替换为设备的实际 UID。关闭其他更新工具，更新过程中保持 USB 插口不变。

```powershell
.\ea-updater.exe flash --uid "DEVICE_UID" --file .\EA3\EA3_ea3_left.uf2
.\ea-updater.exe flash --model EAair --role dongle --package .\EAair
.\ea-updater.exe flash --model EA3 --package .\EA3
.\ea-updater.exe resume --session last
```

单文件更新需要同目录下的 `SHA256SUMS`，也可通过 `--sha256` 指定完整摘要。整包更新时，工具会交叉核对 `firmware.json`、文件摘要和 UF2 内嵌的设备标识。摘要校验无法验证发布者身份。

本仓库不分发固件。请确认 EAU1 应用镜像的来源、适用硬件和用途。**禁止使用上述命令写入 `settings_reset` 或引导程序。**

## 中断恢复

会话保存在 `%LOCALAPPDATA%\ErgoAstra\Updater`。写入过程中的 I/O 错误记录在 `last_io_error`。
EA3 和 EAair 遇到明确的写入或落盘错误（包括 Windows 34）先检查应用：
目标版本与 Build ID 已匹配则继续；连续两次识别到原应用，且 UID、Target、USB 位置均匹配，
才重新进入引导并自动补刷一次，补刷前持久化 `retried`。旧串口迁移、超时、身份不明、
仍处于引导模式或第二次失败时停下检查。写入成功仍以目标应用重连验证为准。

`resume` 重新校验原路径、摘要与目标，
跳过已验证设备；对重启或写入后结果不明的设备只重新核对 UID、位置及构建号，
不会重复写入。未返回应用时先手动恢复该设备，再续刷。需要重新发起时请明确指定 UID。

仅当单台 EAair 接收器会话在 `RebootRequested` 阶段中断、尚未写入且仍在原 USB 位置的
UF2 模式时，可用 `.\ea-updater.exe resume --session <会话文件路径> --boot-uid <原应用UID>`
继续首次写入。已进入 `Writing` 或后续阶段的会话拒绝此选项。

## 兼容旧版 EA3

仅显式指定 `--legacy-port COMxx --uid <原生USB序列号>` 时使用旧 `EA3-UPDATE/1`。
用于 `scan` 或 `flash`；半区选对应 CDC，ESP32-S3 需要同时接原生 USB 和 CH343 UART0，
且只接一台该型号接收器。旧 UART 无法提供唯一芯片身份；若不确定接线请手动升级。
旧 EAair 不支持该协议。旧端只能作为升级来源，目标必须为新版 HID 应用。

## 源码与构建

在仓库根目录使用稳定版 Rust 和 Cargo，首次构建会下载 `Cargo.lock` 中的依赖。构建无需连接设备或访问私有服务。Linux 可以执行离线校验；Windows 设备操作需要在 Windows x64 上构建并运行。发布模式生成 `target/release/ea-updater.exe`。

```sh
cargo check --locked
cargo run --locked -- --help
cargo build --release --locked
```

| 功能 | 源文件 |
|---|---|
| 解析命令、选择目标、保存和恢复会话 | [main.rs](src/main.rs) 的 `main()`、`run()` |
| 加载包、核对摘要、读取 UF2 身份 | [firmware.rs](src/firmware.rs) 的 `load()`、`parse_uf2()` |
| 枚举设备、请求重启、写入与重连 | [transport.rs](src/transport.rs)、[native.rs](src/native.rs) |
| 旧版 EA3 串口迁移 | [usb.ps1](src/usb.ps1) |

在仓库根目录运行 `./scripts/test.sh` 或 `cargo test --locked` 可用合成数据块测试 UF2 解析，无需连接设备。

### 引导卷识别与写入保护

设备进入 UF2 模式后，更新器会重新核对物理插口、引导盘和卷身份。详见[写盘保护机制](docs/WRITE_SAFETY.zh-CN.md)。

## 致谢

本仓采用 [MIT 许可](LICENSE)。感谢 [Microsoft UF2](https://github.com/microsoft/uf2)、[Adafruit TinyUF2](https://github.com/adafruit/tinyuf2)、[hidapi](https://github.com/ruabmbua/hidapi-rs)、[windows-rs](https://github.com/microsoft/windows-rs)，以及 [anyhow](https://crates.io/crates/anyhow)、[clap](https://crates.io/crates/clap)、[hex](https://crates.io/crates/hex)、[Serde](https://serde.rs/) 和 [RustCrypto](https://github.com/RustCrypto/hashes) 的维护者。各依赖保留自身许可条款，详见[锁定版本](Cargo.lock)。

[贡献指南](CONTRIBUTING.zh-CN.md) · [安全政策](SECURITY.zh-CN.md)
