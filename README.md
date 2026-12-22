# ErgoAstra · UF2 updater

> **RF performance:** It has not been verified that radio performance meets the intended requirements. No claims are made about range, latency, throughput or reliability.
>
> **射频性能：尚未验证射频性能是否符合预期。** 暂不对通信距离、时延、吞吐量或可靠性作出承诺。

[中文使用指南](README.zh-CN.md) · [Project overview](https://github.com/c1od25/ErgoAstra) · [Write safeguards](docs/WRITE_SAFETY.md)

A Rust CLI for EA3 and EAair. A removable drive can appear under a different name after a reboot. The updater checks the keyboard role, matches the boot volume and verifies the returning application before marking the update complete.

## Start without hardware

Use stable Rust and Cargo on Linux. The first build downloads the dependencies in `Cargo.lock`.

```sh
cargo check --locked
cargo run --locked -- --help
```

No device or private service is needed to build. Linux covers offline logic. Live discovery and device operations require Windows x64 and compatible hardware; use a compatible build for those paths.

## Read the update path

1. [Parse the UF2 blocks and image identity](src/firmware.rs).
2. [Plan a target and persist session state](src/main.rs).
3. [Check USB and volume identity](src/native.rs) before writing.
4. [Reconcile the returning device](src/transport.rs). Keep the original package and session file if interrupted.

**Safety:** no firmware is distributed here. Use only trusted packages for your exact hardware. Format checks and hashes do not establish who built an image. `verify`, `scan` and `flash --dry-run` do not write firmware. Keep bootloader and settings-reset images out of application updates. A changed Build ID may reset device preferences.

## Credits

[MIT](LICENSE). Thanks to [Microsoft UF2](https://github.com/microsoft/uf2), [Adafruit TinyUF2](https://github.com/adafruit/tinyuf2), [hidapi](https://github.com/ruabmbua/hidapi-rs), [windows-rs](https://github.com/microsoft/windows-rs), and the Rust maintainers of [anyhow](https://crates.io/crates/anyhow), [clap](https://crates.io/crates/clap), [hex](https://crates.io/crates/hex), [Serde](https://serde.rs/) and [RustCrypto](https://github.com/RustCrypto/hashes). Dependencies retain their own terms; see [locked versions](Cargo.lock).
