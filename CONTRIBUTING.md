# Working on Particular

Start in the directory containing `Cargo.toml` and `package.json`. Install the [build prerequisites](docs/guide.md#build-from-source), then run:

```sh
pnpm install --frozen-lockfile
pnpm test
pnpm pack
bash tests/packed.sh ./particular-wallpaper-0.3.0.tgz
```

Unit and CLI tests need no live desktop. The last check needs a layer-shell compositor and `rg`; it installs the exact archive offline in a temporary project and uses separate runtime and settings directories. It also exercises the panel if Eww is installed. CI runs the renderer path under headless Sway.

## First change: add a scene

1. In `src/control.rs`, add a stable name to `STARTERS`. In `starter()`, set the speed and softness and define the directional forces for that name. Keep the existing scenes’ behavior unchanged.
2. Run `pnpm run build`, start `node bin/particular.mjs start` in a Wayland session and try `node bin/particular.mjs scene load YOUR-NAME` from another terminal. Undo should restore the previous settings. Stop with `node bin/particular.mjs stop`.
3. Add a check to `tests/packed.sh` that loads the scene by name and verifies a distinguishing setting. Describe the effect in the [scene guide](docs/guide.md#settings). For visual changes, include a screenshot or short clip in the PR.

When reporting a problem, include the compositor, GPU/driver, package version, `particular doctor` output and the shortest steps that reproduce it.

## Cutting a release

- Confirm the GitHub destination in `package.json` and the README. Keep `package.json`, Cargo manifests/lockfile, Arch recipe and versioned install examples in sync.
- Once the release commit is on GitHub, push a matching `v<VERSION>` tag. The package workflow rejects version mismatches, tests the tarball on Ubuntu 22.04, and creates a GitHub Release containing **that tarball** and its SHA-256 file. Regular pushes and PRs only produce CI artifacts.
- Check the README install instructions against the downloaded release. Registry publication is separate: after confirming npm name ownership, publish the downloaded and verified `.tgz`, not a fresh local build.
