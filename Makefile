# Crew Signal Board. See CLAUDE.md.
BIN := $(HOME)/.local/bin/csb
UNITS := $(HOME)/.config/systemd/user

.PHONY: build check test firefox install run uninstall local-tests systemd-user

build:
	cargo build --release

# Private tests: one link tests/local_<name>.rs to each local/tests/<name>.rs (docs/TESTS.md).
# A link whose target is gone is removed.
local-tests:
	@for l in tests/local_*.rs; do \
	  if [ -L "$$l" ] && [ ! -e "$$l" ]; then rm -f "$$l"; fi; \
	done
	@for f in local/tests/*.rs; do \
	  if [ -f "$$f" ]; then ln -sfn "../$$f" "tests/local_$$(basename "$$f")"; fi; \
	done

test: local-tests
	cargo test

firefox: build
	node tests/firefox_check.js target/release/csb

check: local-tests
	cargo fmt --check
	cargo clippy --all-targets -- -D warnings
	cargo test
	$(MAKE) firefox

# First step of `install`: without a systemd user session, stop before anything is written.
systemd-user:
	@systemctl --user show-environment >/dev/null 2>&1 || { \
	  echo "make install needs a systemd user session (systemctl --user does not answer)." >&2; \
	  echo "Nothing was written. To try csb without it, see the quick start of README.md." >&2; \
	  exit 1; }

install: systemd-user build
	# A broken configuration stops here: the installed binary and the units stay as they were.
	target/release/csb --root $(CURDIR) check
	install -Dm755 target/release/csb $(BIN).new
	mv -f $(BIN).new $(BIN)
	# Skills and routines assembled in out/, links of skills_dir (local/harness.json).
	$(BIN) --root $(CURDIR) skills sync
	install -Dm644 systemd/csb.socket $(UNITS)/csb.socket
	install -Dm644 systemd/csb.service $(UNITS)/csb.service
	install -Dm644 systemd/csb-backup.service $(UNITS)/csb-backup.service
	install -Dm644 systemd/csb-backup.timer $(UNITS)/csb-backup.timer
	# Installed but not enabled: systemctl --user enable --now csb-admiral.timer
	install -Dm644 systemd/csb-admiral.service $(UNITS)/csb-admiral.service
	install -Dm644 systemd/csb-admiral.timer $(UNITS)/csb-admiral.timer
	# Installed but not enabled: systemctl --user enable --now csb-collect.timer
	install -Dm644 systemd/csb-collect.service $(UNITS)/csb-collect.service
	install -Dm644 systemd/csb-collect.timer $(UNITS)/csb-collect.timer
	# Tick installed, not turned on: docs/OPERATING.md, section Tick.
	install -Dm644 systemd/csb-tick.service $(UNITS)/csb-tick.service
	install -Dm644 systemd/csb-tick.timer $(UNITS)/csb-tick.timer
	systemctl --user daemon-reload
	systemctl --user stop csb.service || true
	systemctl --user enable --now csb.socket
	# Backup timer enabled only when backup.command is set (docs/OPERATING.md, Backup).
	if $(BIN) --root $(CURDIR) backup status >/dev/null; then \
	  systemctl --user enable --now csb-backup.timer; \
	else \
	  echo "No backup configured (backup.command): backup timer disabled."; \
	  systemctl --user disable --now csb-backup.timer 2>/dev/null || true; \
	fi
	@echo "Installed. Bookmark: http://127.0.0.1:8737/"

uninstall:
	# Links of `csb skills sync` in skills_dir: only a symbolic link whose target is in out/skills/
	# of this clone. skills_dir comes from local/harness.json, else ~/.claude/skills.
	# Another folder: make uninstall SKILLS_DIR=<folder>.
	@dir="$(SKILLS_DIR)"; \
	if [ -z "$$dir" ] && [ -f "$(CURDIR)/local/harness.json" ]; then \
	  dir=$$(sed -n 's/.*"skills_dir"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$(CURDIR)/local/harness.json"); \
	fi; \
	[ -n "$$dir" ] || dir="$(HOME)/.claude/skills"; \
	case "$$dir" in "~/"*) dir="$(HOME)/$${dir#??}" ;; /*) ;; *) dir="$(CURDIR)/$$dir" ;; esac; \
	for l in "$$dir"/*; do \
	  [ -L "$$l" ] || continue; \
	  case "$$(readlink "$$l")" in \
	    "$(CURDIR)/out/skills/"*) rm -f -- "$$l" && echo "removed link $$l" ;; \
	  esac; \
	done
	systemctl --user disable --now csb-admiral.timer || true
	systemctl --user disable --now csb-collect.timer || true
	systemctl --user disable --now csb-tick.timer || true
	systemctl --user disable --now csb-backup.timer || true
	systemctl --user disable --now csb.socket || true
	systemctl --user stop csb.service || true
	rm -f $(UNITS)/csb.socket $(UNITS)/csb.service \
	  $(UNITS)/csb-backup.service $(UNITS)/csb-backup.timer \
	  $(UNITS)/csb-admiral.service $(UNITS)/csb-admiral.timer \
	  $(UNITS)/csb-collect.service $(UNITS)/csb-collect.timer \
	  $(UNITS)/csb-tick.service $(UNITS)/csb-tick.timer $(BIN)
	systemctl --user daemon-reload

# Dev server on the real database, port 8738, without systemd. Ctrl+C to stop.
run:
	cargo run -- serve --port 8738 --idle-minutes 0
