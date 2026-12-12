#!/bin/sh
# Add .deb files to an APT repository folder and regenerate its signed indexes.
#   usage: update-apt-repo.sh REPO_DIR FILE.deb...
# Needs apt-ftparchive (apt-utils) and gpg with the signing key imported
# (SIGNING_KEY=<fingerprint> picks the key; default: gpg's default key).
set -eu
REPO=$1; shift
mkdir -p "$REPO/pool/main/m/metube" "$REPO/dists/stable/main/binary-amd64"
for deb in "$@"; do cp "$deb" "$REPO/pool/main/m/metube/"; done
cd "$REPO"
apt-ftparchive --arch amd64 packages pool > dists/stable/main/binary-amd64/Packages
gzip -9nkf dists/stable/main/binary-amd64/Packages
apt-ftparchive \
  -o APT::FTPArchive::Release::Origin=MeTube \
  -o APT::FTPArchive::Release::Label=MeTube \
  -o APT::FTPArchive::Release::Suite=stable \
  -o APT::FTPArchive::Release::Codename=stable \
  -o APT::FTPArchive::Release::Architectures=amd64 \
  -o APT::FTPArchive::Release::Components=main \
  -o APT::FTPArchive::Release::Description="MeTube packages" \
  release dists/stable > dists/stable/Release.new
mv dists/stable/Release.new dists/stable/Release
KEYARG=${SIGNING_KEY:+--local-user $SIGNING_KEY}
gpg --batch --yes $KEYARG --clearsign -o dists/stable/InRelease dists/stable/Release
gpg --batch --yes $KEYARG --armor --detach-sign -o dists/stable/Release.gpg dists/stable/Release
echo "APT repository updated in $REPO:"
ls pool/main/m/metube
