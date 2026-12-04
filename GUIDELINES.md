# Development Guidelines

Conventions for working in this repository. Kept intentionally short.

## Definition of done

- **Always run `cargo clippy` before claiming done.** No new clippy
  warnings may be introduced by a change.
- **Always run `rustfmt` (`cargo fmt`) before claiming done.** Code must
  be formatted with no diffs left by `cargo fmt --check`.
- `cargo test` must pass before any commit.
- Real-file regression check before commits that touch the parser:
  ```
  cargo run --release --example parse_check tests/data/*.px
  ```
  All seven fixtures must report OK (exit code 0).

## Commits

- Commit only after fixes pass verification, and say what was verified
  in the commit message.
- Wait for explicit user approval before committing.

## Process

- Work iteratively: small increments, feedback, then continue.
- Check back with the user often, especially before bigger steps.

## Fixtures and test data

- `tests/data/*.px` are pinned as binary (`-text` in .gitattributes).
  Never modify, reformat, or re-save them.
- The 152 MB fixture is gitignored on purpose; do not force-add it.
