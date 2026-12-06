# Release process (PcaxisPy)

Manual, local-first release checklist. No CI yet; everything runs on
the dev machine. Designed so a future CI pipeline calls the same
targets unchanged.

## Versioning scheme: CalVer

This project uses calendar versioning: **`YYYY.MM.PATCH`** (e.g.
`2026.12.0`). Released today as `2026.12.0`.

- The date parts track the release month (UTC).
- Multiple releases within the same month increment PATCH:
  `2026.12.1`, `2026.12.2`, ...
- The scheme is simultaneously valid SemVer (major=YYYY) and PEP 440,
  so `Cargo.toml` and `pyproject.toml` accept it unchanged.

## Every release

1. **Bump version** in both `Cargo.toml` (`[package] version`) and
   `pyproject.toml` (`[project] version`). Keep them identical.
   Scheme: `YYYY.MM.PATCH` (see above).
2. **Run the full gate battery**:
   ```
   nox -s gates && nox -s tests
   ```
   (or, for a quick single-version pass: `make gates`)
3. **Build artifacts**:
   ```
   make clean-dist
   make wheels      # manylinux x86_64 wheels, Python 3.9-3.13
   make sdist       # source distribution (also used on Win/macOS)
   make dist-check  # twine metadata validation
   ```
4. **Smoke-test at least one wheel**: install it into a scratch venv
   (`uv venv .smoke && uv pip install --python .smoke dist/<wheel>`)
   and run `python -c "from pcaxispy import PxFile"`.
5. **Tag**:
   ```
   git tag -a vX.Y.Z -m "PcaxisPy vX.Y.Z"
   ```
   With CalVer the tag reads e.g. `v2026.12.0`.
6. **Publish as release artifacts** on Codeberg (once the repo is
   pushed): create a release for the tag and attach everything from
   `dist/`.

## TestPyPI publication (prepared, currently NOT connected)

When we decide to publish, the upload path is already wired:

1. Create an account at https://test.pypi.org and generate an API
   token (account settings). Configure `~/.pypirc`:
   ```
   [testpypi]
   username = __token__
   password = <token>
   ```
   Alternatively use Trusted Publishing once a Codeberg repository
   exists (PyPI supports Codeberg as a Trusted Publisher forge).
2. Upload:
   ```
   twine upload --repository testpypi dist/*
   ```
3. Verify install from TestPyPI in a fresh venv:
   ```
   uv venv .tpcheck && uv pip install --python .tpcheck \
       --index-url https://test.pypi.org/simple/ pcaxispy
   ```

Public PyPI follows the same steps with the real index once the
TestPyPI rehearsal has passed.

## Platform coverage notes

- Binary wheels: linux x86_64 only (this is what this machine can
  build honestly). aarch64 would need a corresponding builder.
- Windows/macOS users: install from sdist (requires a Rust toolchain
  and maturin; `pip install` handles it automatically via PEP 517).
