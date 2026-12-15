# tpt-prism-contracts

Type-state markers and contract macros for [tpt-prism](https://github.com/tpt-solutions/tpt-prism).

This crate holds the parts of the contract model that every other layer shares:

- **`requires!(cond, "message")`** and **`ensures!(cond, "message")`**: precondition and
  postcondition checks. They expand to `debug_assert!`, so they run in debug and test
  builds and compile to nothing in release builds.
- **Sealed type-state markers** (`Acquired`, `Rendered`, `Presented`, and the `State`
  trait). The trait cannot be implemented outside this crate, so the set of states is
  fixed.

## Example

```rust
use tpt_prism_contracts::requires;

/// Rounds `size` up to `alignment`, which must be a power of two.
fn align_up(size: u64, alignment: u64) -> u64 {
    requires!(alignment.is_power_of_two(), "alignment must be a power of two");
    (size + alignment - 1) & !(alignment - 1)
}

assert_eq!(align_up(100, 256), 256);
```

## Contract style

Contracts are part of the API. A function that has `requires!` or `ensures!` documents
them in a `# Contracts` section of its rustdoc. Invalid states that the type system can
express become type-state, not runtime checks. Invalid inputs that it cannot express
return `Result` at construction, and those checks run in all builds.

## Status

Stable for v0.1. The macros are `#[macro_export]`ed, so they are available at the crate
root.


## Licence

Dual-licensed under either of

- [MIT licence](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-MIT)
- [Apache licence, version 2.0](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-APACHE)

at your option. Copyright (c) 2026 TPT Solutions.
