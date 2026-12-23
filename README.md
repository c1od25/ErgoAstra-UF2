# ErgoAstra · UF2 updater

**English** | [简体中文](README.zh-CN.md) · [Third-party licenses](https://github.com/c1od25/ErgoAstra/blob/main/doc/THIRD_PARTY_LICENSES.md)

> [!IMPORTANT]
> This project’s documentation was written with AI assistance. Human editing and proofreading are still pending. The documentation may contain errors or omissions. Read it critically and verify key details before taking action. Human editors will revise and proofread the documents in stages.

> **RF performance:** It has not been verified that radio performance meets the intended requirements. No claims are made about range, latency, throughput or reliability.

[Project overview](https://github.com/c1od25/ErgoAstra) · [Write safeguards](docs/WRITE_SAFETY.md)

`ea-updater` is a command-line firmware updater for EA3 and EAair, written in Rust. Windows x64 supports device discovery, UF2 installation and verification after reconnect. Linux supports offline package verification.

The three roles are `left`, `right` and `dongle` (the 2.4 GHz USB dongle).

## Update procedure

The diagram covers a standard Windows HID update and two recovery cases. For retry conditions and the EAair exception, see [Recovery](#recovery).

```mermaid
flowchart TB
    A["Check image and target"] --> B["Match UID and USB location"]
    B --> V["Verify boot volume"]
    V --> C["Write UF2 to boot volume"]
    C --> D{"Build verified on reconnect?"}
    D -->|Yes| E["Mark verified"]
    D -->|Unconfirmed| F["Keep session for recovery"]
    G["resume"] --> H["Recheck images and session"]
    H -->|Already verified| I["Skip"]
    H -->|Uncertain write| D
```

**Windows update path:** Check image and target → match UID and USB location → write UF2 → verify version and Build ID after reconnect.

1. [Verify the package and identify the devices](#verification-and-discovery). `verify`, `scan` and `flash --dry-run` are read-only operations.
2. For devices that support `HID_1`, confirm the dry run matches the hardware before [writing firmware](#firmware-installation). For older devices, see [first installation](#first-installation).
3. The updater checks the version and Build ID after each device reconnects. If interrupted, keep the original package, session file and USB port and follow the [recovery procedure](#recovery).

> **Before upgrading or rolling back:** On the first boot after a Build ID change, EA3 and EAair reset mode, endpoint, radio preferences, external power and lighting settings. Bluetooth pairings and Studio keymaps are retained. Keep the device connected for one more reboot after it records the new Build ID. Reinstalling the same build preserves preferences.

## First installation

**File names:** The table and commands use example package names. A local product build produces `left.uf2`, `right.uf2` and `dongle.uf2`. That directory alone cannot be used with `--package`, which also requires `firmware.json` and `SHA256SUMS`. For one local image, use `--file` with its expected SHA-256 digest.

Default discovery cannot find older firmware without `HID_1`. Install manually using the table below, or see [legacy EA3 migration](#legacy-ea3-migration) for supported serial devices.

Connect one board at a time. Enter UF2 mode and copy **one application for that role** to the boot drive. Wait for the reboot before connecting the next board. Do not copy the whole directory or use `settings_reset`.

The EA3 dongle uses TinyUF2. The volume label `S3DKC1BOOT` and the `Board-ID` checked by the updater (`ESP32S3-DevKitC-v1.0`) are different identifiers. After migration, only native USB is needed. Both halves and the EAair dongle use `nRF52840-nicenano`. For the EAair dongle only, the updater also accepts `nRF52840-pca10059-v1` and checks the bootloader USB serial against the application UID at mount and write time. The Board-ID alone cannot distinguish the left half from the right.

| Model | Left | Right | Dongle |
|---|---|---|---|
| EA3 | `EA3_ea3_left.uf2` | `EA3_ea3_right.uf2` | `EA3-ESP32S3-screen_tinyuf2.uf2` |
| EAair | `EAair_left.uf2` | `EAair_right.uf2` | `EAair_dongle.uf2` |

## Verification and discovery

Open PowerShell in the extracted directory. `verify` reads files, default `scan` queries HID, and `--dry-run` also checks the Windows USB location. None requests a reboot.

```powershell
.\ea-updater.exe verify --package .\EA3
.\ea-updater.exe verify --package .\EAair
.\ea-updater.exe scan
.\ea-updater.exe flash --model EA3 --package .\EA3 --dry-run
```

`scan` returns JSON. Older firmware without `HID_1` will not appear until the first manual installation. The application Target ID identifies model and role. The updater compares the HWINFO UID with the USB serial number. Select devices individually by UID if several share a model and role. Set selection uses roles and cannot infer radio pairing.

## Firmware installation

**These commands can write firmware.** Choose one command and replace `DEVICE_UID` with the actual UID where applicable. Close other update tools and keep the USB port unchanged.

```powershell
.\ea-updater.exe flash --uid "DEVICE_UID" --file .\EA3\EA3_ea3_left.uf2
.\ea-updater.exe flash --model EAair --role dongle --package .\EAair
.\ea-updater.exe flash --model EA3 --package .\EA3
.\ea-updater.exe resume --session last
```

Use trusted EAU1 application images intended for daily use. For a single file, provide `SHA256SUMS` in the same directory or the full digest via `--sha256`. For packages, the updater cross-checks `firmware.json`, hashes and embedded UF2 identities. A digest does not authenticate the publisher.

**Passing verification does not guarantee suitability for daily use.** This repository distributes no firmware. Use only trusted applications for your exact hardware. Never use these commands for `settings_reset` or bootloader images.

## Recovery

Sessions live in `%LOCALAPPDATA%\ErgoAstra\Updater`. The updater records write errors in `last_io_error`. After a definite write or flush error, including Windows error 34, it checks the application first. If the target version and Build ID match, it proceeds. Only if it sees the original application twice in succession with matching UID, Target and USB location does it re-enter boot mode and repeat the flash once. It persists `retried` before that attempt.

Stop and inspect the device for legacy serial migration, a timeout, ambiguous identity, a device still in boot mode or a second failure. Success requires verification after the target application reconnects.

`resume` rechecks original paths, digests and targets and skips verified devices. For uncertain outcomes after reboot or writing, it rechecks UID, location and build without writing again. If the application has not returned, restore that device manually before resuming. Specify the UID explicitly when starting over.

One exception allows a first write: a single EAair dongle session interrupted at `RebootRequested`, before writing, with the dongle still in UF2 mode at the original USB location. Use `.\ea-updater.exe resume --session <session-file> --boot-uid <original-application-UID>`. The option is rejected from `Writing` onward.

## Legacy EA3 migration

Only explicit `--legacy-port COMxx --uid <native-USB-serial>` enables `EA3-UPDATE/1` for `scan` or `flash`. Select the corresponding CDC port for a half. For ESP32-S3 connect native USB and CH343 UART0 simultaneously, with only one dongle of that model attached. The legacy UART cannot uniquely identify the chip. Upgrade manually if the wiring is uncertain. Older EAair firmware does not support this protocol. Migration must target a new HID application.

## Source and build

Use stable Rust and Cargo from the repository root. The first build downloads the dependencies in `Cargo.lock`. Building requires no device or private service. Linux supports offline verification. For device operations, build and run on Windows x64. The release executable is `target/release/ea-updater.exe`.

```sh
cargo check --locked
cargo run --locked -- --help
cargo build --release --locked
```

| Step | Source |
|---|---|
| Parse commands, select targets and persist or restore sessions | `main()` and `run()` in [main.rs](src/main.rs) |
| Load packages, check digests and parse UF2 identity | `load()` and `parse_uf2()` in [firmware.rs](src/firmware.rs) |
| Enumerate, reboot, write and reconnect | [transport.rs](src/transport.rs), [native.rs](src/native.rs) |
| Migrate legacy EA3 serial devices | [usb.ps1](src/usb.ps1) |

Run `./scripts/test.sh` or `cargo test --locked` at the repository root to test the parser with synthetic UF2 blocks. No device is required.

### Boot volume identification and write protection

After the device enters UF2 mode, the updater rechecks the physical port, boot drive and volume identity. See [write safeguards](docs/WRITE_SAFETY.md).

## Credits

[MIT](LICENSE). Thanks to [Microsoft UF2](https://github.com/microsoft/uf2), [Adafruit TinyUF2](https://github.com/adafruit/tinyuf2), [hidapi](https://github.com/ruabmbua/hidapi-rs), [windows-rs](https://github.com/microsoft/windows-rs), and the Rust maintainers of [anyhow](https://crates.io/crates/anyhow), [clap](https://crates.io/crates/clap), [hex](https://crates.io/crates/hex), [Serde](https://serde.rs/) and [RustCrypto](https://github.com/RustCrypto/hashes). Dependencies retain their own terms; see [locked versions](Cargo.lock).

[Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)
