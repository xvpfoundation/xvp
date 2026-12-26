# Website

The landing page, articles and documentation.

- Add no new imports from the rest of the repository. Use the built SDK in `dist-web` and exported results.
- [DESIGN.md](DESIGN.md) sets the look and the words. Keep headlines calm, and show no button, claim or number twice in one view.
- Link apps and SDKs to the releases page on GitHub, through `data/releases.mjs`. The web SDK installs from npm, the Android SDK from Maven Central, and the Mac player from Homebrew too.
- A push to `main` deploys the site.

Check with `npm run check -- site`. The [site guide](README.md) explains the build.
