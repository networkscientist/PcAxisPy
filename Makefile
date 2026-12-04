PY := .venv/bin/python
MATURIN := .venv/bin/maturin
TWINE := .venv/bin/twine
PY_VERSIONS := 3.9 3.10 3.11 3.12 3.13

.PHONY: gates wheels sdist dist-check clean-dist help

help: ## Show available targets
	@grep -E '^[a-zA-Z_-]+:.*?## ' $(MAKEFILE_LIST) | awk 'BEGIN{FS=": "}; {printf "  %-14s %s\n", $$1, $$2}'

gates: ## Run the full verification battery (fmt, clippy, cargo test, pytest)
	cargo fmt --check
	cargo clippy -- -D warnings
	cargo test
	$(PY) -m pytest tests/

wheels: ## Build manylinux x86_64 wheels for all supported Python versions
	@mkdir -p dist
	@for v in $(PY_VERSIONS); do \
		echo "=== building wheel for Python $$v ==="; \
		uv venv --python $$v .build-$$v && \
		uv pip install --python .build-$$v maturin && \
		VIRTUAL_ENV=$$(pwd)/.build-$$v PATH="$$(pwd)/.build-$$v/bin:$$PATH" \
			.build-$$v/bin/maturin build --release --interpreter .build-$$v/bin/python --out dist && \
		rm -rf .build-$$v || exit 1; \
	done
	@echo "wheels in dist/:"
	@ls -la dist/

sdist: ## Build the source distribution
	@mkdir -p dist
	$(MATURIN) sdist --out dist

dist-check: ## Validate dist/ artifacts with twine (offline metadata check)
	$(TWINE) check dist/*

clean-dist: ## Remove build artifacts
	rm -rf dist
