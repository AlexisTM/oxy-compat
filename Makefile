# SPDX-License-Identifier: GPL-3.0-only
# SPDX-FileCopyrightText: 2026 Alexis Paques
# oxy-compat: build, test and install the compatibility tools.
#
#   make                 build every program (release)
#   make test            the tests; needs neither oxy nor anything beside this folder
#   make check           clippy, warnings are errors
#   make test-engine     the tests marked "needs the engine" (OXY_BIN: an oxy with the simulated runtime)
#   make test-guests     real guests on the real engine (OXY_BIN and the image variables of docs/guest-images.md)
#   make install         install under PREFIX (DESTDIR for packaging)

PREFIX ?= /usr/local
BINDIR ?= $(PREFIX)/bin
USERUNITDIR ?= $(PREFIX)/lib/systemd/user
DOCDIR ?= $(PREFIX)/share/doc/oxy-compat
CARGO ?= cargo
CARGO_TARGET_DIR ?= $(CURDIR)/target
override CARGO_TARGET_DIR := $(abspath $(CARGO_TARGET_DIR))
export CARGO_TARGET_DIR
PROGRAMS := VBoxManage vboxwebsrv vmrun ovftool vmware-vdiskmanager oxyc

.PHONY: all build check test test-engine test-guests install uninstall

all: build

build:
	$(CARGO) build --release -p vbox-cli -p oxy-svc -p vmware-cli -p oxyc

check:
	$(CARGO) clippy --workspace --all-targets -- -D warnings

test:
	$(CARGO) test --workspace

test-engine:
	OXY_ENGINE_TESTS=1 $(CARGO) test -p oxy-client -p vbox-cli -p vmware-cli -p oxy-svc --test engine --test providers --test soap_nvram --no-fail-fast -- --include-ignored

test-guests:
	OXY_REAL_GUESTS=1 $(CARGO) test -p vbox-cli -p vmware-cli --test real_guests --test real_debian --test real_guest -- --ignored --nocapture

install: build
	install -d $(DESTDIR)$(BINDIR) $(DESTDIR)$(USERUNITDIR) $(DESTDIR)$(DOCDIR)
	for p in $(PROGRAMS); do install -m 755 $(CARGO_TARGET_DIR)/release/$$p $(DESTDIR)$(BINDIR)/$$p || exit 1; done
	ln -sf VBoxManage $(DESTDIR)$(BINDIR)/vboxmanage
	sed 's|@BINDIR@|$(BINDIR)|' packaging/systemd/vboxwebsrv.service.in > $(DESTDIR)$(USERUNITDIR)/vboxwebsrv.service
	chmod 644 $(DESTDIR)$(USERUNITDIR)/vboxwebsrv.service
	install -m 644 LICENSE README.md CHANGELOG.md docs/*.md $(DESTDIR)$(DOCDIR)/

uninstall:
	for p in $(PROGRAMS) vboxmanage; do rm -f $(DESTDIR)$(BINDIR)/$$p; done
	rm -f $(DESTDIR)$(USERUNITDIR)/vboxwebsrv.service
	rm -rf $(DESTDIR)$(DOCDIR)
