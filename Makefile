PY := .venv/bin/python
PY_VERSIONS := 3.9 3.10 3.11 3.12 3.13

.PHONY: gates wheels sdist dist-check clean-dist version-check corpus-check publish-test publish-test-dry help

help: ## Show available targets
	@grep -E '^[a-zA-Z_-]+:.*?## ' $(MAKEFILE_LIST) | awk 'BEGIN{FS=": "}; {printf "  %-14s %s\n", $$1, $$2}'

version-check: ## Verify Cargo.toml and pyproject.toml versions match
	@c=$$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2); \
	p=$$(grep -m1 '^version' pyproject.toml | cut -d'"' -f2); \
	if [ "$$c" = "$$p" ]; then echo "versions match: $$c"; \
	else echo "VERSION MISMATCH: Cargo=$$c pyproject=$$p"; exit 1; fi

corpus-check: ## Regression-parse every corpus .px file (if corpus present)
	@if ls corpus/*.px >/dev/null 2>&1; then \
		cargo run --release --example parse_check corpus/*.px; \
	else \
		echo "corpus/*.px not found - skipping (run tools/download_corpus.py to fetch)"; \
	fi

gates: version-check ## Full verification battery (fmt, clippy, cargo test, ty, mypy, pytest)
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

publish-test: ## Upload dist/ artifacts to TestPyPI via uv publish (token required)
	@if [ -z "$$UV_PUBLISH_TOKEN" ]; then \
		echo "UV_PUBLISH_TOKEN not set."; \
		echo "Create a TestPyPI token: https://test.pypi.org/manage/account/token/"; \
		echo "Then run: UV_PUBLISH_TOKEN=pypi-xxx make publish-test"; \
		exit 1; \
	fi
	uv publish \
		--publish-url https://test.pypi.org/legacy/ \
		--check-url https://test.pypi.org/simple/ \
		dist/*

publish-test-dry: ## Dry run of the TestPyPI upload (no account needed)
	uv publish --dry-run \
		--publish-url https://test.pypi.org/legacy/ \
		--check-url https://test.pypi.org/simple/ \
		dist/*

clean-dist: ## Remove build artifacts
	rm -rf dist
