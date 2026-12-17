# Desktop and settings guide

A GPU particle-life wallpaper for Linux. Six particle families attract and repel one another; change their rules while the wallpaper runs.

## Requirements

Requires **Linux x86_64 with glibc**, Node.js 20+, and a Wayland compositor with `wlr-layer-shell` (such as Hyprland or Sway). You need the system Wayland client library (`libwayland-client.so.0`) and a working compute-capable graphics driver; Vulkan is recommended. X11, macOS, Windows, ARM and musl are not release targets. The release includes the renderer and shaders. No Rust toolchain, Python, or widget is needed.

Follow the [quickstart](../README.md) to install and start Particular.

`start` runs in the foreground. In a second terminal in the same login session:

```sh
particular control --speed 0.4
particular control --softness 0.7 --family red --color '#ff8844' --size 1.5 --opacity 0.8
particular control --matrix red blue -0.75
particular scene save evening
particular scene load chase
particular control --undo
particular control --get-state
particular stop
```

After registry publication the install command is `pnpm add -g particular-wallpaper`; for a one-off run use `pnpm dlx particular-wallpaper start`. For project-local installs use `pnpm exec particular`. If pnpm reports no global bin directory, run `pnpm setup` and open a new shell.

## Desktop panel (optional)

With a Wayland build of **Eww** on PATH, run `particular widget toggle`. The panel starts even when the wallpaper is stopped. Click **Start**, select a family, and adjust size, RGB, opacity or outgoing attractions. **Speed** scales simulation time (zero freezes the scene); **Softness** feathers the particle edges. Collapse with the arrow, hide with the same launcher, or click **Stop** to release the GPU. Use `particular widget open --monitor 1 --anchor 'top left'` to override placement. The bundled Eww instance uses its own config, independently of your existing widgets.

Open **Scenes** to apply a built-in or saved look. **Save as…** uses the optional `zenity` name dialog; the CLI needs no dialog. **Undo** reverses the last settings change from either interface. Each family keeps its stable name while its swatch shows its current RGB color.

For a Hyprland keybind, add **one** line for your config format:

```lua
-- hyprland.lua
hl.bind("SUPER + SHIFT + P", hl.dsp.exec_cmd("particular widget toggle"))
```
```ini
# hyprland.conf
bind = SUPER SHIFT, P, exec, particular widget toggle
```

For Waybar, add `"custom/particular"` to a `modules-*` list and merge the module in `desktop/waybar.jsonc` into your config. The button and keybind open the same panel. `desktop/hyprland.lua` and `desktop/hyprland.conf` also show optional compositor blur for the **panel background**; this is separate from particle softness.

`particular doctor` checks the display, executable, socket and Eww. `particular status --json` works whether running or stopped. The panel starts the renderer in the background by default; its log is `$XDG_RUNTIME_DIR/particular-renderer.log`. When upgrading, restart the renderer and reopen the upgraded panel to load the new controls. Existing settings and presets work.

### Arch and systemd

To build the native Arch package from this checkout, put `particular-wallpaper-0.3.0.tgz` beside `arch/PKGBUILD` and run `makepkg -si` in `arch/`. Use **either** the pacman package or the pnpm global install to avoid a PATH conflict. The Arch package includes `/usr/bin/particular` and a user service. It does not enable autostart.

For the pnpm install, to opt into systemd, generate the unit once (regenerate after upgrades because pnpm's install path may change):

```sh
mkdir -p ~/.config/systemd/user
particular service unit > ~/.config/systemd/user/particular.service
systemctl --user daemon-reload
```

With UWSM, use `systemctl --user enable --now particular.service` from the graphical session. For plain Hyprland, run `systemctl --user import-environment WAYLAND_DISPLAY XDG_RUNTIME_DIR && systemctl --user start particular.service` at session startup instead. To have the panel start the service too, launch it with `env PARTICULAR_USE_SYSTEMD=1 particular widget toggle` from the first invocation. `particular stop` works with either lifecycle. Choose one autostart method; don't also launch `particular start` via `exec-once`. Use `journalctl --user -u particular.service` for service logs.

## Settings

`particular scene list` lists scenes from the running renderer. Try `quiet-drift` for gentle motion, `clusters` for families that gather together, or `chase` for directional pursuit. `particular scene save NAME` snapshots the speed, softness, family appearances and all 36 rules into `scenes/NAME.json` in the settings directory. Names use 1–48 lowercase letters, digits or hyphens and must start with a letter or digit. Saving never replaces another scene. `particular scene load NAME` applies a snapshot; it does not rewind particle positions.

`particular control --undo` restores the settings from before the last edit, randomization, scene load, or default restore. Reading or saving a scene does not consume Undo. Undo is shared between the CLI and panel and clears on renderer restart.

`particular --help` lists the controls. Updates are validated and saved by the running renderer. `--get-state` queries that renderer, not a local cache. `--randomize` changes the whole matrix; `--save-default` stores a preset and `--reset-default` restores it. Restarting restores the last accepted settings from `${XDG_CONFIG_HOME:-$HOME/.config}/particular/state.json`. Presets use `default.json` in the same directory. To recover from a malformed saved file, stop Particular, move that file aside, and start again.

Only one instance runs per `$XDG_RUNTIME_DIR`. The socket is `particular.sock` within that directory. Stop any previous checkout-based renderer before upgrading: older versions used `/tmp/particular.sock`. Eww is optional; use `particular control --get-state` for JSON and the control commands above for sliders.

For Hyprland autostart, add `exec-once = particular start` to `hyprland.conf`. If the compositor doesn't inherit pnpm's PATH, use the absolute path from `command -v particular` and make sure `node` is also in the compositor's PATH. No desktop config is edited by the installer. To uninstall: `particular stop`, then `pnpm remove -g particular-wallpaper`; remove the settings directory only if you want to discard your presets.

## Build from source

From the repository root, use Rust 1.89+ (current stable recommended), pnpm 8.15.8, a C toolchain, pkg-config, and Wayland/xkbcommon development headers. On Ubuntu install `build-essential pkg-config libwayland-dev libxkbcommon-dev`. CI builds on Ubuntu 22.04 x64 for a consistent glibc baseline; a build on a newer distro can require a newer glibc. On Ubuntu the runtime packages include `libwayland-client0`, `libgcc-s1`, `libvulkan1`, and a Vulkan driver such as `mesa-vulkan-drivers` for Mesa GPUs.

```sh
pnpm install --frozen-lockfile
pnpm test
pnpm pack                         # prepack builds native/particle-paper with Cargo.lock
bash tests/packed.sh ./particular-wallpaper-0.3.0.tgz  # in a layer-shell session; exercises Eww if installed
```

To run from this checkout after packing, use `node bin/particular.mjs start`. See [Contributing](../CONTRIBUTING.md) for the release process.
