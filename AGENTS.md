# Repository Instructions

SpecWeave Studio is a general-purpose, local-first Rust application. Keep core crates independent from any single operating system, product, or project.

- Keep runtime code in Rust; PowerShell is limited to local development and deployment tooling.
- Preserve user data and source documents. Tests must use synthetic fixtures unless explicitly run against local private data.
- Do not upload documents, source code, logs, or metadata. Do not execute discovered content.
- Keep dependencies pinned through `Cargo.lock`; do not bypass network or security controls.
- Document unsupported formats and unverified platforms explicitly.
- Do not add a license file until the maintainer approves the licensing decision.
- Run formatting, Clippy, Debug/Release builds, and tests locally before accepting changes.
