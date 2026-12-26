# XVP artwork for Windows

These are design assets for the planned player. The pack contains no installer.

- Use XVP.ico for the Win32 application icon. It contains 14 PNG sizes from 16 to 256 px.
- For a packaged app, use Assets/AppList.png as the logical name for the app-list icon. Keep the target-size qualifiers on the supplied PNGs. The default has a deep green field. The transparent unplated files are mint for dark themes and teal for light themes.
- Start.svg contains the scalable default design. Let Windows supply the label, focus and running indicator.

Before release, check Start, the taskbar and title bar at 100%, 125% and 150% in both themes. Confirm that the two curves still meet at the center. Check the [Microsoft icon guidance](https://learn.microsoft.com/en-us/windows/apps/design/iconography/app-icon-construction) against the final manifest.
