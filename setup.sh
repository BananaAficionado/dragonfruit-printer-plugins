#!/bin/sh
# Fetches the DragonFruit source the plugins build against (SDK and packager crates).
set -e
cd "$(dirname "$0")"
REV=a75305d29ef3ee9beaed285077f01dafa3191663
DIR=reference/DragonFruit
if [ -e "$DIR" ]; then echo "$DIR already exists; leaving it alone"; exit 0; fi
git init -q "$DIR"
git -C "$DIR" remote add origin https://github.com/Open-Resin-Alliance/DragonFruit.git
git -C "$DIR" fetch -q --depth 1 origin "$REV"
git -C "$DIR" checkout -q FETCH_HEAD
echo "DragonFruit $REV is in $DIR"
