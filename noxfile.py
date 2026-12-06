"""Nox sessions for PcaxisPy.

Each `tests-3.x` session builds the Rust extension against that Python
version in an isolated venv and runs the pytest suite. `gates` runs
the Rust verification battery. Interpreters are provisioned on demand
via uv (nox's uv backend), so no system Pythons are required beyond
the one running nox.

Usage:
    .venv/bin/nox -l                  # list sessions
    .venv/bin/nox -s tests-3.9        # one version
    .venv/bin/nox -s tests            # all supported versions
    .venv/bin/nox -s gates            # fmt, clippy, cargo test
"""

import nox

nox.options.default_venv_backend = 'uv'

SUPPORTED_PYTHONS = ['3.9', '3.10', '3.11', '3.12', '3.13']


@nox.session(name='tests', python=SUPPORTED_PYTHONS, venv_backend='uv')
def tests(session: nox.Session) -> None:
    """Build the extension and run the pytest suite (parametrized 3.9-3.13)."""
    session.install('maturin', 'polars', 'pyarrow', 'pytest')
    # The tests import `pcaxispy` from the project source dir, so an
    # editable install of the compiled extension is enough.
    session.run('maturin', 'develop', '--release', external=True)
    # Run pytest via THIS session's interpreter — not `uv run`, which
    # would jump to the project .venv and defeat the per-version
    # isolation this parametrized session exists to provide.
    session.run('python', '-m', 'pytest', 'tests/', '-q')


@nox.session(venv_backend='uv')
def gates(session: nox.Session) -> None:
    """Rust verification battery: fmt, clippy (deny warnings), cargo test."""
    session.run('cargo', 'fmt', '--check', external=True)
    session.run('cargo', 'clippy', '--', '-D', 'warnings', external=True)
    session.run('cargo', 'test', external=True)
