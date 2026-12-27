# Contributing

Issues and pull requests in English are welcome.

- Before you open a pull request, run the checks locally: `scripts/check.ps1` on Windows or `scripts/check.sh` on Linux.
- Keep platform dependencies behind `cfg(target_os)` and optional features. Core does not import operating system APIs.
- Every `unsafe` block needs a `SAFETY` comment that explains the lifetime, the thread and the ownership.
- Document changes to contracts in [docs/architecture.md](docs/architecture.md).
- Do not add telemetry, ads, payments or mandatory sign-in.
- Mark GPU tests as hardware tests; do not present `cargo check` alone as a test of recording.
- Add every change that users can see to the change list ([docs/development.md](docs/development.md), “List of changes”); `CHANGELOG.md` is generated from it.

Contributions are covered by GPL-3.0-or-later.
