# Release process (PcaxisPy)

Local-first release checklist. CI exists now: `.github/workflows/publish-testpypi.yml`
runs the full gate battery on `v*` tags and publishes to TestPyPI via Trusted
Publishing (see "Trusted Publishing to TestPyPI" below). The local path
documented here remains supported for ad-hoc releases and rehearsals.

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
   make wheels      # manylinux x86_64 wheels, Python 3.9-3.14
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
6. **Publish as release artifacts** on GitHub: create a release for
   the tag and attach everything from `dist/`.

## TestPyPI publication (prepared via `uv publish`)

The upload runs locally with `uv publish` (no CI dependency).
Account + token remain the only missing piece; everything else is
wired into the Makefile:

1. Create an account at https://test.pypi.org and generate an API
   token scoped to the `pcaxispy` project
   (https://test.pypi.org/manage/account/token/).
2. Build and validate the artifacts first (steps 3-4 above:
   `make clean-dist wheels sdist dist-check`).
3. Optionally rehearse with no account at all:
   ```
   make publish-test-dry
   ```
4. Upload using the token file (preferred) or the environment:
   - Store the token in `.testpypi-token` (single line, no spaces;
     gitignored, never committed — the `check-secrets` gate step
     refuses it staged or in a staged diff):
     ```
     echo 'pypi-xxxx...' > .testpypi-token
     make publish-test
     ```
   - Or without the file: `UV_PUBLISH_TOKEN=pypi-xxx make publish-test`
     Both paths pass the token to `uv publish --token` directly;
     the token never appears in shell history via the file path.
   The target calls `uv publish --publish-url
   https://test.pypi.org/legacy/ --check-url
   https://test.pypi.org/simple/` — the check-url makes re-runs
   idempotent (already-uploaded files are skipped).
5. Verify install from TestPyPI in a fresh venv:
   ```
   uv venv .tpcheck && uv pip install --python .tpcheck \
       --index-url https://test.pypi.org/simple/ pcaxispy
   ```

### Trusted Publishing to TestPyPI (CI, issue #6)

Since CI publication exists (`.github/workflows/publish-testpypi.yml`),
tagged releases (`v*`) are built and uploaded to TestPyPI through
GitHub Actions Trusted Publishing (OIDC). No token is stored in the
repository; GitHub's short-lived OIDC token authenticates the upload.

One-time manual prerequisite (cannot be automated):

1. Sign in at https://test.pypi.org and open
   https://test.pypi.org/manage/account/publishing/.
2. Register a "pending" trusted publisher for the `pcaxispy` project
   with exactly these values:
   - Owner: `networkscientist`
   - Repository: `PcAxisPy`
   - Workflow name: `publish-testpypi.yml`
   - Environment name: `testpypi`
3. Also create the environment in the GitHub repository settings
   (Settings > Environments > `testpypi`) if it does not exist yet;
   the publish job targets it.

After that, every pushed `v*` tag runs the full verification battery
(gates job: fmt, clippy, cargo test, ty, mypy, pytest), then builds
wheels for 3.9-3.14 on Linux, macOS and Windows native runners plus
the sdist, validates metadata with twine, and uploads to TestPyPI.
A failing check aborts the pipeline before anything is built or uploaded.
Re-runs are safe (`skip-existing: true`).

The local token path above remains supported for ad-hoc uploads; it
and the CI path can coexist.

### Trusted Publishing to PyPI (CI)

`.github/workflows/publish-pypi.yml` is the production counterpart of
the TestPyPI workflow: same job graph (gates -> build wheels + sdist ->
twine check -> OIDC upload), but it is **not** triggered by a tag push.
It runs only when started by hand from the Actions UI
(`workflow_dispatch`) with the tag to publish as input — after the tag
has been verified on TestPyPI. It targets PyPI and uses the `pypi`
environment. There is no `skip-existing`: a PyPI upload is final and a
version can never be re-uploaded.

The tag you pass is checked before anything is uploaded:

1. the tag exists on the remote and starts with `v`;
2. the tag equals the version in `pyproject.toml` (and `Cargo.toml`
   matches `pyproject.toml`);
3. that version is already present on TestPyPI — i.e. the tag went
   through `publish-testpypi.yml`.

Every job checks out that tag, so what is published is exactly what was
tagged and tested.

One-time manual prerequisite (cannot be automated), analogous to the
TestPyPI setup:

1. Sign in at https://pypi.org and open
   https://pypi.org/manage/account/publishing/.
2. Register a "pending" trusted publisher for the `pcaxispy` project
   with exactly these values:
   - Owner: `networkscientist`
   - Repository: `PcAxisPy`
   - Workflow name: `publish-pypi.yml`
   - Environment name: `pypi`
3. Create the `pypi` environment in the GitHub repository settings
   (Settings > Environments); consider adding a required reviewer there
   so a PyPI release needs an explicit approval.

Release flow: push the `v*` tag -> `publish-testpypi.yml` uploads to
TestPyPI -> inspect/install from TestPyPI -> Actions > publish-pypi >
Run workflow, enter the same tag -> PyPI upload.

## Platform coverage notes

- Binary wheels are built by the CI publish workflow on native runners:
  Linux x86_64 (ubuntu-latest), macOS arm64 (macos-latest) and Windows
  x64 (windows-latest), Python 3.9-3.14.
- Local `make wheels` still builds Linux x86_64 only (this machine is
  the local builder). aarch64 Linux and x86_64 macOS are not covered
  by wheels yet; those users install from sdist (requires a Rust
  toolchain; `pip install` handles it automatically via PEP 517).
