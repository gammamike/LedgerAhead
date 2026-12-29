PREFIX ?= $(HOME)/.local
APP = io.cleardue.Desktop
.PHONY: build install test

build:
	cargo build --locked --release

test:
	cargo test --locked --release
	node model.test.js

install: build
	install -Dm755 target/release/ledgerahead "$(PREFIX)/bin/ledgerahead.new"
	mv -f "$(PREFIX)/bin/ledgerahead.new" "$(PREFIX)/bin/ledgerahead"
	ln -sf ledgerahead "$(PREFIX)/bin/cleardue"
	install -Dm644 share/$(APP).svg "$(PREFIX)/share/icons/hicolor/scalable/apps/$(APP).svg"
	sed 's|@BIN@|$(PREFIX)/bin|g' share/$(APP).desktop > target/$(APP).desktop
	desktop-file-validate target/$(APP).desktop
	install -Dm644 target/$(APP).desktop "$(PREFIX)/share/applications/$(APP).desktop"
	update-desktop-database "$(PREFIX)/share/applications"
