#!/usr/bin/env bash
set -euo pipefail

version=${RELEASE_VERSION:?}
binary="$PWD/target/${RUST_TARGET:?}/release/FlexyPad"
output="$PWD/target/release-assets"
source_dir="$PWD/packaging/linux"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$output"

desktop-file-validate "$source_dir/flexypad.desktop"
root="$work/deb"
install -Dm755 "$binary" "$root/usr/bin/flexypad"
install -Dm644 "$source_dir/flexypad.desktop" "$root/usr/share/applications/flexypad.desktop"
install -Dm644 assets/flexypad.svg "$root/usr/share/icons/hicolor/scalable/apps/flexypad.svg"
install -Dm644 LICENSE "$root/usr/share/doc/flexypad/copyright"

# Resolve linked libraries on the build distribution. GPUI also loads some libraries dynamically.
mkdir -p "$work/debian" "$root/DEBIAN"
printf 'Source: flexypad\n\nPackage: flexypad\nArchitecture: amd64\n' > "$work/debian/control"
linked_dependencies=$(cd "$work" && dpkg-shlibdeps -O -e"$root/usr/bin/flexypad")
cat > "$root/DEBIAN/control" <<EOF
Package: flexypad
Version: $version
Architecture: amd64
Section: editors
Priority: optional
Maintainer: Sergey Gulyaev
Depends: ${linked_dependencies#shlibs:Depends=}, libvulkan1, libwayland-client0, libwayland-cursor0, fontconfig
Recommends: xdg-desktop-portal
Homepage: https://github.com/ambyte/flexypad
Description: Fast, lightweight desktop text editor
EOF
dpkg-deb --root-owner-group --build "$root" "$output/flexypad_${version}_amd64.deb"

rpmbuild -bb "$source_dir/flexypad.spec" \
  --define "_topdir $work/rpmbuild" \
  --define "_dbpath $work/rpmdb" \
  --define "_sourcedir $work/deb" \
  --define "flexypad_version $version"
install -m644 "$work/rpmbuild/RPMS/x86_64/flexypad-$version-1.x86_64.rpm" "$output/"
