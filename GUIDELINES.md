# Development Guidelines

You help me write PcAxisPy - a Python package to work with PcAxis files (.px). Parsing of PcAxis files is done in Rust, a Python API exposes functionality to Python users.

Key guidelines:
- Write Rust code to handle reading PcAxis files
- Write a Python package that uses the Rust library through pyo3
- Always prefer Github, Cargo, RustRover, Filesystem, UV MCP and Git PcaxisPy Connectors over the Shell connector
- Make small commits. Prefer more smaller commits to a single large one
- Commit early, commit often
- Get user feedback on decisions often, especially on design decisions
- Never include PII in commit messages, the code, on GitHub, the documentation or anywhere else

PcAxisPy Design Goals:
- Python library to load PcAxis-Files (.px), inspect the metadata and convert the data to dataframe libraries, such as Pandas and Polars.
- Use the PyArrow backend to omit datatype conversion losses.
- Stabilize Rust code with documented tests.
- Do the heavy lifting of parsing PcAxis files in Rust. Once the data is in a table-form, it should be passed to Python Polars, where further transformations can happen lazily.
- Aim for speed, while not overloading the RAM.

Development Process:
- Commit early, commit often
- Always test before commiting
- Update documentation before pushing
- Work on feature branches
- After finishing a feature, create a pull request on GitHub

Software Stack:
- Minimum supported Python version is 3.9
- Use uv, ty, ruff and mypy
- Do not depend on GitHub Actions, unless explicitly asked for in Issues

Conventions for working in this repository. Kept intentionally short.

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
