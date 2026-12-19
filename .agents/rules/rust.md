---
paths:
  - "**/*.rs"
  - "**/Cargo.toml"
---

# Rust

Rule `rust-build` holds the contract of the workspace, lint, check and pipeline files. This rule covers the code.

## Check
- `scripts/rust-check.sh` checks formatting on changed files. Rule `rust-build` defines build and test scope.
- One package by hand: `cargo clippy -p <crate> --all-targets -- -D warnings`, `cargo test -p <crate> <filter>`.
  A `-p` build resolves other features than the workspace, so it builds some dependencies again once.
- Never a bare `cargo test` or `cargo test --workspace` by hand: the check picks the scope.
- `cargo check` or `cargo build` alone is not done: runtime failures survive compilation.
- Every committed `.rs` file is rustfmt-formatted. Never a workspace-wide `cargo fmt` in a parallel worktree,
  and no formatter hook that rewrites files behind the agent.

## Lints in code
- A suppression is only `#[expect(<lint>, reason = "<the real cause>")]` on the narrowest item. Never `#[allow]`.
  Why: a stale `expect` warns, so suppression debt only shrinks.
- Never `#![deny(warnings)]` in source: a new compiler release then breaks the build.
- Never loosen the gate to get green: no level change in `Cargo.toml` or `clippy.toml`, no `#[ignore]` on a failing
  test, no weakened assertion, unless the maintainer asked.
- No `todo!()`, `unimplemented!()`, `dbg!()`, `println!`, `TODO` comment or commented-out code in a commit.

## Ownership
- Never end a borrow error with `.clone()`, `Rc<RefCell<_>>`, `Arc<Mutex<_>>`, a `'static` bound, `Box::leak` or
  `mem::forget`. Why: these compile and move the bug to run time (a `RefCell` panic) or allocate every frame.
- Immutable data with several consumers is an `Arc<str>` or `Arc<[T]>`, not a `String` or `Vec` cloned per consumer.

## Errors and outside data
- Never panic on data from outside the process (files, network, IPC, settings): `get()`, checked arithmetic and
  `?`, not indexing, `unwrap` or `as` narrowing. `expect` only for a true invariant, named in its message.
- Never drop a `Result` or `#[must_use]` value with `let _ =` or a bare call. Each one is handled, logged, or bound to a
  named `_reason` with a comment.
- Libraries return typed errors (`thiserror`) or `io::Error` with context.
- A command-line `main` stays thin: parse the input, call the logic, report. It returns `ExitCode` and writes
  with `writeln!` to a locked `io::stdout()`, handling the error. Why: `print_stdout` warns on `println!`.

## Blocking
- Never block a UI or async path: no `std::thread::sleep`, `Command::output` or `status`, `block_on`, unbounded
  synchronous file read or long-held lock there. That work runs on a worker whose result wakes the waiting side once.
- `clippy.toml` bans the blocking calls. A thread that may block (a worker, a test driver, a command-line `main`)
  carries `#[expect(clippy::disallowed_methods, reason = "<who owns the thread>")]` at the call.

## Dependencies
- Every external crate is declared once in `[workspace.dependencies]`, with `default-features = false` where the crate
  allows it and only the features in use. Crates write `<dep>.workspace = true` and may add features.
- A crate is added with `cargo add` after it is in the workspace table; `Cargo.lock` is committed with the change.
- No new crate, feature or async for a small need. Pure logic stays synchronous and free of runtime types.
- An API of a fast-moving crate is used as the docs or the registry source of the pinned version show it.
  Why: recalled methods of an older release compile nowhere or behave differently.
- All `[profile.*]` settings live in the root `Cargo.toml`; Cargo ignores them in member manifests.

## Unsafe
- `unsafe` only in `platform/` modules that carry `#![expect(unsafe_code, reason = "...")]`. Each block holds one
  unsafe operation, sits in a safe function and has a `// SAFETY:` comment with its preconditions.
- Raw handles stay inside the module, in owning wrappers that release them on drop.

## Names and shape
- No `get_` prefix on getters; `as_` is free, `to_` costs or converts, `into_` consumes.
- No type named `*Manager`, `*Service`, `*Helper` or `*Handler`; no module `utils`, `helpers` or `common`.
- Guard clauses with `let ... else` and `?`. A compound condition gets a named bool; a two-variant enum replaces a
  bool parameter.
- Units live in types: a duration is a `Duration`, a size or rate is a newtype, never a bare `f64` or `u64`.
