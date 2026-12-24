#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-only
# SPDX-FileCopyrightText: 2026 Alexis Paques
# Boots copies of old VirtualBox images through VBoxManage on the engine, one at a time, and
# takes a screenshot of each after WAIT seconds.
# Usage: OXY_BIN=/path/to/oxy IMG=FOLDER boot-vbox-images.sh OUTDIR [NAMES...]
# FOLDER holds one folder per image. The machines live in OUTDIR, not in your home.
set -u
OUT=${1:?OUTDIR is missing}; shift
: "${OXY_BIN:?set OXY_BIN to the engine}" "${IMG:?set IMG to the folder with the images}"
WAIT=${WAIT:-150}
V=${VBOXMANAGE:-$(cd "$(dirname "$0")/.." && pwd)/target/release/VBoxManage}
export OXY_BIN TMPDIR=$OUT OXY_TEST=1 OXY_HOME=$OUT/oxy HOME=$OUT XDG_RUNTIME_DIR=$OUT/run XDG_CONFIG_HOME=$OUT/config VBOX_USER_HOME=$OUT/vbox
mkdir -p "$OUT/run" "$OUT/shots"
chmod 700 "$OUT/run"
names=${*:-debian-3.1 dsl-4.4.10 freebsd-zfs haiku-r1alpha3 minix-3.1.2 minix-3.1.8 plan9 reactos-0.3.12 reactos-0.3.13 slitaz-3.0 tinycore-2.1}
declare -A OS=([haiku-r1alpha3]=Other [minix-3.1.8]=Other [plan9]=Other [reactos-0.3.12]=WindowsXP [reactos-0.3.13]=Windows2003 [slitaz-3.0]=Linux26)
for n in $names; do
  cp -r --reflink=auto "$IMG/$n" "$OUT/$n"
  xml=$(find "$OUT/$n" -name '*.xml' | head -1)
  vdi=$(find "$OUT/$n" -name '*.vdi' | head -1)
  if [ -n "$xml" ]; then
    $V showmediuminfo "$vdi" >/dev/null || echo "$n: showmediuminfo failed"
    $V registervm "$xml" || { echo "$n: registervm failed"; continue; }
    vm=$(grep -o '<Machine [^>]*name="[^"]*"' "$xml" | sed 's/.*name="//;s/"$//')
  else
    vm=$n
    $V createvm --name "$vm" --ostype "${OS[$n]}" --register >/dev/null
    $V modifyvm "$vm" --memory 256 --nic1 nat --cableconnected1 on
    $V storagectl "$vm" --name IDE --add ide --controller PIIX4
    $V storageattach "$vm" --storagectl IDE --port 0 --device 0 --type hdd --medium "$vdi"
  fi
  if ! $V startvm "$vm" --type headless >"$OUT/$n.start" 2>&1; then
    echo "$n: start failed"; cat "$OUT/$n.start"; continue
  fi
  sleep "$WAIT"
  st=$($V showvminfo "$vm" --machinereadable 2>/dev/null | grep '^VMState=')
  $V controlvm "$vm" screenshotpng "$OUT/shots/$n.png" >/dev/null 2>&1
  echo "$n: $st"
  $V controlvm "$vm" poweroff >/dev/null 2>&1
  $V unregistervm "$vm" >/dev/null 2>&1
  rm -rf "${OUT:?}/$n"
done
