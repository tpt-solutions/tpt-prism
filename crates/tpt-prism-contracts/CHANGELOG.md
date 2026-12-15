# Changelog

All notable changes to this crate are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The workspace changelog
is at [CHANGELOG.md](https://github.com/tpt-solutions/tpt-prism/blob/master/CHANGELOG.md).

## [Unreleased]

### Added

- `requires!` and `ensures!` contract macros, exported with `#[macro_export]`. They expand to `debug_assert!`.
- Sealed `State` trait with the `Acquired`, `Rendered` and `Presented` markers.
- Doctests for both macros.
