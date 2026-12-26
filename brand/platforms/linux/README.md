# XVP artwork for Linux

These are design assets for the planned player. The pack contains no executable or desktop entry.

- Use the scalable full-color icon for the launcher and dock. The hicolor folder also includes PNGs at 32, 48, 64, 128, 256 and 512 px.
- Use the 16 px symbolic SVG for monochrome panels. Let the desktop theme supply its foreground color.
- The proposed icon name is com.xvpfoundation.xvp. Install the hicolor tree under share/icons and use Icon=com.xvpfoundation.xvp in the desktop entry. If the application ID changes, rename the files and desktop entry together, preserving the -symbolic suffix.

Before release, check the installed icon in GNOME and KDE Plasma on light and dark panels. See the [GNOME template](https://developer.gnome.org/hig/guidelines/app-icons.html) and the [icon theme specification](https://specifications.freedesktop.org/icon-theme/latest/).
