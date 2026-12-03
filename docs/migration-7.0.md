# Migration Guide: 6.x to 7.0

This guide covers the breaking changes in `ibapi` 7.0, which is in development on `release/7.x`.
Each breaking change adds its section here in the PR that makes it. The sections are grouped by
area, and each has a row in its area's table in [Contents](#contents) with its class.
For 5.x → 6.0, see [`migration-6.0.md`](migration-6.0.md).

## Contents

Each row's class says what code written for 6.x sees:

- **compile**: code that used the changed API stops compiling, so the compiler finds every site.
- **compile + serde**: the same, and the only runtime difference is the serialized form (serde
  JSON, `utoipa` schema).
- **serde**: code compiles unchanged, and the only runtime difference is the serialized form.
- **runtime**: code compiles unchanged and behaves differently beyond serde; find the sites by hand.
- **mixed**: a compile break plus a behavior change beyond serde, named in the Audit column.
- **none**: changes an API new in 7.0, so no 6.x code breaks.

No breaking changes yet.
