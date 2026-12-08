Name:           flexypad
Version:        %{flexypad_version}
Release:        1
Summary:        Fast, lightweight desktop text editor
License:        Apache-2.0
URL:            https://github.com/ambyte/flexypad
ExclusiveArch:  x86_64
Requires:       libvulkan.so.1()(64bit)
Requires:       libwayland-client.so.0()(64bit)
Requires:       libwayland-cursor.so.0()(64bit)
Requires:       fontconfig
Recommends:     xdg-desktop-portal

# Cargo already produces a stripped release binary.
%global debug_package %{nil}

%description
FlexyPad is a desktop text editor with tabs, syntax highlighting and session recovery.

%install
install -Dm755 "%{_sourcedir}/usr/bin/flexypad" "%{buildroot}%{_bindir}/flexypad"
install -Dm644 "%{_sourcedir}/usr/share/applications/flexypad.desktop" "%{buildroot}%{_datadir}/applications/flexypad.desktop"
install -Dm644 "%{_sourcedir}/usr/share/icons/hicolor/scalable/apps/flexypad.svg" "%{buildroot}%{_datadir}/icons/hicolor/scalable/apps/flexypad.svg"
install -Dm644 "%{_sourcedir}/usr/share/doc/flexypad/copyright" "%{buildroot}%{_datadir}/licenses/flexypad/LICENSE"

%files
%{_bindir}/flexypad
%{_datadir}/applications/flexypad.desktop
%{_datadir}/icons/hicolor/scalable/apps/flexypad.svg
%dir %{_datadir}/licenses/flexypad
%license %{_datadir}/licenses/flexypad/LICENSE
