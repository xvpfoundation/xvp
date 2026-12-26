# Lab

Test media, servers and measurements for every platform. The [lab guide](README.md) explains each tool.

| Folder     | Holds                                                       |
| ---------- | ----------------------------------------------------------- |
| `shared/`  | The media server, generated clips, codec lists and reports  |
| `web/`     | Browser playback, installed browsers, faults and soak tests |
| `apple/`   | iOS, macOS and tvOS                                         |
| `android/` | Android                                                     |
| `compare/` | Comparisons with other players                              |

- Run every tool from the repository root: `node lab/shared/server.mjs`.
- Results and generated clips go to `.lab/`, outside git.
- `*.test.mjs` files directly in these folders run with the lab check. Those for Android are in `android/compare/`.
- GitHub does not run the lab, because it takes hours. Run it on a computer.

Check with `npm run check -- lab`. It takes several minutes.
