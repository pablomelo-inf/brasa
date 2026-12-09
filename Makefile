# Dev tasks for this repo. The session commands live in bin/tm ("bin/tm help"); "make setup" installs it.

.DEFAULT_GOAL := help
DIR := $(patsubst %/,%,$(dir $(abspath $(lastword $(MAKEFILE_LIST)))))
.PHONY: help setup test docker-test audit lint ui ui-test ui-smoke ui-release ui-pin release-prep release-tag hooks site site-test site-shots apt-test

help:
	@echo "make setup        Install everything: tmux, config, the tm command, plugins, boot service"
	@echo "make test         Run the tests here (throwaway HOME and tmux socket). RUN_NETWORK=1 also installs plugins"
	@echo "make docker-test  Run the tests in clean Ubuntu 22.04 and 24.04 containers (UBUNTU=24.04 for one)"
	@echo "make audit        Security checks, same as CI (secrets, Actions, Dockerfile, CVEs)"
	@echo "make lint         shellcheck, markdownlint and the systemd unit, same as CI"
	@echo "make ui           Build the brasa window (egui, in docker): ui/target/release/brasa"
	@echo "make ui-test      Tests of the window: fmt, clippy, unit and interface tests (in docker)"
	@echo "make ui-smoke     Open the built window headless against a throwaway tmux and check it lists the sessions"
	@echo "make ui-release   The window for this machine's CPU, as released: dist/brasa-ARCH-linux"
	@echo "make deb           The .deb of this CPU (after make ui-release): dist/brasa_VERSION_ARCH.deb"
	@echo "make deb-test      Install that .deb in clean Ubuntu 22.04 and 24.04 containers and use it"
	@echo "make release-prep VERSION=x.y.z  Bump the versions and the changelog for a release (then PR, merge, release-tag)"
	@echo "make release-tag VERSION=x.y.z   Tag and push the release, only from the merged main with the versions in step"
	@echo "make ui-pin VERSION=x.y.z  Pin a published release's window (version + SHA256) in bin/tm"
	@echo "make site         Build the landing page into _site/ (SITE_URL=https://... for another address)"
	@echo "make site-shots   Retake the window pictures of the landing page (virtual display, throwaway tmux; after make ui)"
	@echo "make apt-test     Build the APT repository from made-up packages (throwaway key) and use it with apt in Ubuntu 22.04 and 24.04"
	@echo "make site-test    Test the landing page build (languages, SEO, structured data, nothing personal)"
	@echo "make hooks        Enable the git hooks of this repo (pre-push: no personal data or secrets in a push)"
	@echo "Session commands: bin/tm help (after setup, just: tm help)"

setup:
	@"$(DIR)/bin/tm" setup

test:
	@"$(DIR)/tests/test.sh"

docker-test:
	@"$(DIR)/tests/docker-test.sh"

audit:
	@"$(DIR)/tests/audit.sh"

lint:
	@"$(DIR)/tests/lint.sh"

# The landing page (site/): three static pages built from one template and texts.json.
site:
	@python3 "$(DIR)/site/build.py" "$(DIR)/_site" && echo "Built: $(DIR)/_site"

site-shots:
	@"$(DIR)/site/screenshot.sh"

apt-test:
	@"$(DIR)/packaging/test-apt.sh"

site-test:
	@python3 "$(DIR)/site/test_site.py"

# This repo is public: .githooks/pre-push stops a push that would publish this machine's paths, email,
# session names or a secret. Once per clone.
hooks:
	@git -C "$(DIR)" config core.hooksPath .githooks && echo "Git hooks enabled (.githooks). A false positive: git push --no-verify"

ui:
	@"$(DIR)/ui/cargo.sh" build --release --locked

# Built in the Ubuntu 22.04 toolchain: runs there and on newer distros. CI builds each CPU on its own runner.
ui-release:
	@"$(DIR)/ui/release.sh"

# The .deb of this CPU from dist/brasa-ARCH-linux (make ui-release first); deb-test installs it in clean Ubuntu containers.
deb:
	@"$(DIR)/packaging/deb.sh"

deb-test:
	@"$(DIR)/packaging/test-deb.sh"

release-prep:
	@"$(DIR)/packaging/prepare-release.sh" "$(VERSION)"

release-tag:
	@"$(DIR)/packaging/tag-release.sh" "$(VERSION)"

ui-pin:
	@"$(DIR)/ui/pin.sh" "$(VERSION)"

ui-test:
	@"$(DIR)/ui/cargo.sh" fmt --check
	@"$(DIR)/ui/cargo.sh" clippy --all-targets --locked -- -D warnings
	@"$(DIR)/ui/cargo.sh" test --locked

# BIN=path picks another build (the release one, say); it must be inside the repo, which the container sees as /repo.
ui-smoke:
	@"$(DIR)/ui/toolchain.sh" bash -c 'cd /repo && ui/smoke.sh $(if $(BIN),"/repo/$(BIN)")'

# Older versions had a "tm" alias that ran make with the command as a target ("tm attach work").
# Those calls land here: point to the new tm once, instead of a cryptic "No rule to make target".
.DEFAULT:
	@echo "\"$@\" is now a command of bin/tm. Run once: make -C \"$(DIR)\" setup  (or: \"$(DIR)/bin/tm\" link)"
	@echo "Then open a new terminal and use: tm $@ ..."
	@exit 1
