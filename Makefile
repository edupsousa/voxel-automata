# Run inside the Rust devShell (direnv, or `nix develop /path/to/shells/rust`).

CARGO       ?= cargo
WIN_TARGET  ?= x86_64-pc-windows-gnu
APP         := ca-app
FRAMES      ?= 120
SHOT_FRAMES ?= 200
WIN_EXE     := target/$(WIN_TARGET)/release/$(APP).exe

.DEFAULT_GOAL := help
.PHONY: help build release run run-release smoke check fmt fmt-check clippy test test-core \
        test-script miri ci screenshots gifs windows windows-run windows-check dist-windows clean

help: ## Show this help
	@awk 'BEGIN {FS = ":.*##"} /^[a-zA-Z_-]+:.*##/ {printf "  \033[36m%-16s\033[0m %s\n", $$1, $$2}' $(MAKEFILE_LIST)

## ---- Build & run ----------------------------------------------------------

build: ## Debug build of the whole workspace
	$(CARGO) build --workspace

release: ## Optimized native build
	$(CARGO) build --workspace --release

run: ## Run the viewer (debug)
	$(CARGO) run -p $(APP)

run-release: ## Run the viewer (optimized)
	$(CARGO) run -p $(APP) --release

smoke: ## Smoke test: render FRAMES frames (default 120), print stats, exit
	$(CARGO) run -q -p $(APP) --release -- --frames $(FRAMES)

SHOTS ?= pyroclastic rain crystal_growth brians_brain

screenshots: ## Render README screenshots of sample models into docs/img (UI_SCALE=2)
	@mkdir -p docs/img
	$(CARGO) build -q -p $(APP) --release
	@for n in $(SHOTS); do \
	  echo "docs/img/$$n.png"; \
	  CA_UI_SCALE=$${UI_SCALE:-2} target/release/$(APP) --config samples/$$n.caconf --play \
	    --frames $(SHOT_FRAMES) --screenshot docs/img/$$n.png >/dev/null || exit 1; \
	done

GIFS       ?= rain pyroclastic
GIF_FRAMES ?= 400
GIF_WIDTH  ?= 640
# Viewport region (w:h:x:y) of the 1280x800 capture at CA_UI_SCALE=1.25.
GIF_CROP   ?= 630:466:340:46

gifs: ## Record orbiting GIFs of sample models into docs/img (needs ffmpeg)
	@mkdir -p docs/img
	$(CARGO) build -q -p $(APP) --release
	@for n in $(GIFS); do \
	  d=$$(mktemp -d); echo "docs/img/$$n.gif"; \
	  CA_UI_SCALE=1.25 target/release/$(APP) --config samples/$$n.caconf --play \
	    --frames $(GIF_FRAMES) --record $$d --record-every 3 --orbit 3 >/dev/null || exit 1; \
	  env -u LD_LIBRARY_PATH ffmpeg -v error -y -framerate 20 -i $$d/frame_%04d.png \
	    -vf "crop=$(GIF_CROP),scale=$(GIF_WIDTH):-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=128[p];[b][p]paletteuse=dither=bayer:bayer_scale=4" \
	    -loop 0 docs/img/$$n.gif || exit 1; \
	  rm -rf $$d; \
	done

## ---- Quality ---------------------------------------------------------------

check: ## Fast type-check of all targets
	$(CARGO) check --workspace --all-targets

fmt: ## Format the code
	$(CARGO) fmt --all

fmt-check: ## Verify formatting
	$(CARGO) fmt --all -- --check

clippy: ## Lint (warnings are errors)
	$(CARGO) clippy --workspace --all-targets -- -D warnings

## ---- Tests -----------------------------------------------------------------

test: ## Run all tests (nextest)
	$(CARGO) nextest run --workspace

test-core: ## Tests for ca-core only
	$(CARGO) nextest run -p ca-core

test-script: ## Tests for ca-script only (includes Verification Gate 2)
	$(CARGO) nextest run -p ca-script

miri: ## UB checks on the headless crates (slow)
	MIRIFLAGS=-Zmiri-disable-isolation PROPTEST_CASES=16 \
		$(CARGO) miri nextest run -p ca-core -p ca-script

ci: fmt-check clippy test ## Everything the final gate requires

## ---- Windows cross-build (MinGW, x86_64-pc-windows-gnu) --------------------

windows: ## Cross-compile a release ca-app.exe
	$(CARGO) build --release --target $(WIN_TARGET) -p $(APP)

windows-check: ## Type-check for Windows only (no linking)
	$(CARGO) check --workspace --target $(WIN_TARGET)

windows-run: windows ## Build, then run the .exe on the Windows side via WSL interop
	./$(WIN_EXE)

dist-windows: windows ## Copy the .exe to dist/ (ready to copy to Windows)
	mkdir -p dist
	cp $(WIN_EXE) dist/

## ---- Housekeeping ----------------------------------------------------------

clean: ## Remove build output and dist/
	$(CARGO) clean
	rm -rf dist
