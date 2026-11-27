#!/bin/sh
# Make the test data of UAT 24 in /tmp/tuifile-git.
set -e
mkdir -p /tmp/tuifile-git
cd /tmp/tuifile-git
git init -q
printf 'one\n' > kept.txt
printf 'two\n' > changed.txt
git add -A
git commit -qm start
printf 'more\n' >> changed.txt
printf 'new\n' > new.md
ln -sf /nonexistent broken
printf 'h\351llo w\366rld\n' > latin1.txt
