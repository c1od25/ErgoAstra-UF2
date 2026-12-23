# ErgoAstra-UF2 contributor instructions

Read [CONTRIBUTING.md](CONTRIBUTING.md) first. Start a focused branch from `main`, inspect existing changes and preserve unrelated work.

Keep parser tests in `src/firmware/host_tests.rs` with in-memory data. Preserve target, family and identity checks. Never scan or write a device during tests. Use stable Rust and Cargo.

Run `./scripts/test.sh` from the repository root. Test synthetic UF2 blocks with `cargo test --locked`. Use synthetic data only. Do not include credentials, device identifiers, logs, firmware images or internal tools. Do not flash or publish as part of testing.

Review the diff for attribution and license changes. Update English and Chinese instructions together. Report AI assistance, human review, commands, results and unverified behavior.

[Host tests](https://github.com/c1od25/ErgoAstra/blob/main/doc/TESTING.md) · [Architecture and dependencies](https://github.com/c1od25/ErgoAstra/blob/main/doc/ARCHITECTURE.md) · [AI-assisted development](https://github.com/c1od25/ErgoAstra/blob/main/doc/AI_DEVELOPMENT.md)
