# SPDX-License-Identifier: GPL-3.0-only
# SPDX-FileCopyrightText: 2026 Alexis Paques
# shellcheck shell=bash
# Source this with ROOT (an empty folder) and OXY_BIN set: Vagrant and Packer then run on the
# engine with homes of their own in ROOT, and find this tree's tools first.
: "${ROOT:?set ROOT to an empty folder}" "${OXY_BIN:?set OXY_BIN to the engine}"
C=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
export HOME=$ROOT/home VAGRANT_HOME=$ROOT/vagrant.d PACKER_CONFIG_DIR=$ROOT/packer.d PACKER_CACHE_DIR=$ROOT/packer_cache PACKER_PLUGIN_PATH=$ROOT/packer.d/plugins
export TMPDIR=$ROOT OXY_BIN OXY_TEST=1 OXY_HOME=$ROOT/oxy VBOX_USER_HOME=$ROOT/vbox
export XDG_RUNTIME_DIR=$ROOT/run XDG_CONFIG_HOME=$ROOT/home/.config XDG_DATA_HOME=$ROOT/home/.local/share XDG_CACHE_HOME=$ROOT/home/.cache
export CHECKPOINT_DISABLE=1 VAGRANT_CHECKPOINT_DISABLE=1
export PATH=$C/target/release:$PATH
mkdir -p "$HOME" "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
