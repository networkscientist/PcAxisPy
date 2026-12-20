PY := .venv/bin/python
PY_VERSIONS := 3.9 3.10 3.11 3.12 3.13 3.14

.PHONY: gates wheels sdist dist-check clean-dist version-check corpus-check check-secrets publish-test publish-test-dry help

help: ## Show available targets
	@grep -E '^[a-zA-Z_-]+:.*?## ' $(MAKEFILE_LIST) | awk 'BEGIN{FS=": "}; {printf "  %-14s %s\n", $$1, $$2}'

version-check: ## Verify Cargo.toml and pyproject.toml versions match
	@c=$$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2); \
	p=$$(grep -m1 '^version' pyproject.toml | cut -d'"' -f2); \
	if [ "$$c" = "$$p" ]; then echo "versions match: $$c"; \
	else echo "VERSION MISMATCH: Cargo=$$c pyproject=$$p"; exit 1; fi

check-secrets: ## Refuse staged secret material (token files, pypi-* strings)
	@if git diff --cached --name-only | grep -qx '~/.testpypi-token'; then \
		echo 'REFUSED: ~/.testpypi-token is staged. Unstage it: git restore --staged ~/.testpypi-token'; \
		exit 1; \
	fi
	@if git diff --cached -U0 | grep -E '^\+.*pypi-[A-Za-z0-9_-]{20,}' >/dev/null 2>&1; then \
		echo 'REFUSED: staged diff contains a pypi- token string. Remove it before committing.'; \
		exit 1; \
	else echo 'check-secrets: clean'; fi

corpus-check: ## Regression-parse every corpus .px file (if corpus present)
	@if ls corpus/*.px >/dev/null 2>&1; then \
		cargo run --release --example parse_check corpus/*.px; \
	else \
		echo "corpus/*.px not found - skipping (run tools/download_corpus.py to fetch)"; \
	fi

gates: version-check check-secrets ## Full verification battery (fmt, clippy, cargo test, ty, mypy, pytest)
	cargo fmt --check
	cargo clippy -- -D warnings
	cargo test
	uv run ty check
	uv run mypy
	$(PY) -m pytest tests/
	$(MAKE) corpus-check

wheels: ## Build manylinux x86_64 wheels for all supported Python versions
	@mkdir -p dist
	@for v in $(PY_VERSIONS); do \
		echo "=== building wheel for Python $$v ==="; \
		uv venv --python $$v .build-$$v && \
		uv pip install --python .build-$$v maturin && \
		.build-$$v/bin/maturin build --release \
			--interpreter .build-$$v/bin/python --out dist && \
		rm -rf .build-$$v || exit 1; \
	done
	@echo "wheels in dist/:"
	@ls -la dist/

sdist: ## Build the source distribution
	@mkdir -p dist
	uv build --sdist --out-dir dist

dist-check: ## Validate dist/ artifacts with twine (offline metadata check)
	uv run twine check dist/*

publish-test: ## Upload dist/ artifacts to TestPyPI via uv publish (token file or env)
	@if [ ! -f ~/.testpypi-token ] && [ -z "$$UV_PUBLISH_TOKEN" ]; then \
		echo "No ~/.testpypi-token file and UV_PUBLISH_TOKEN not set."; \
		echo "Create a TestPyPI token: https://test.pypi.org/manage/account/token/"; \
		echo "Store it in ~/.testpypi-token (single line, no spaces) or export UV_PUBLISH_TOKEN."; \
		exit 1; \
	fi
	@if [ -f ~/.testpypi-token ]; then \
		TOKEN=$$(tr -d '[:space:]' < ~/.testpypi-token); \
		uv publish --token "$$TOKEN" \
			--publish-url https://test.pypi.org/legacy/ \
			--check-url https://test.pypi.org/simple/ \
			dist/*; \
	else \
		uv publish --token "$$UV_PUBLISH_TOKEN" \
			--publish-url https://test.pypi.org/legacy/ \
			--check-url https://test.pypi.org/simple/ \
			dist/*; \
	fi

publish-test-dry: ## Dry run of the TestPyPI upload (no account needed)
	uv publish --dry-run \
		--publish-url https://test.pypi.org/legacy/ \
		--check-url https://test.pypi.org/simple/ \
		dist/*

clean-dist: ## Remove build artifacts
	rm -rf dist
