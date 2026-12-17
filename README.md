# Particular

A living wallpaper for Wayland. Give six particle families different rules for attraction and repulsion, then watch 2,000 particles gather, scatter, or chase one another across your desktop. Change the rules while it runs; save a scene when you like the result.

[![Particular wallpaper and its live controls on a Wayland desktop](docs/media/preview.png)](https://github.com/Gepolter/particular/blob/main/docs/media/demo.gif)

**[Watch the captioned demo](https://github.com/Gepolter/particular/blob/main/docs/media/demo.gif)** · [Desktop & settings guide](docs/guide.md) · [How it works](docs/architecture.md)

## Try it

You need **Linux x86_64 (glibc), Node.js 20+, pnpm**, and a Wayland compositor with `wlr-layer-shell` such as Hyprland or Sway. Use a compute-capable graphics driver (Vulkan recommended). The wallpaper uses one compositor-selected output. The release includes the Rust renderer and shaders.

1. Download the `.tgz` **and its `.sha256` file** from the [latest GitHub Release](https://github.com/Gepolter/particular/releases/latest). Before the first release, [build from source](docs/guide.md#build-from-source).
2. In the download directory, verify and install the matching version (shown for 0.3.0):

   ```sh
   sha256sum --check particular-wallpaper-0.3.0.tgz.sha256
   pnpm add -g "$(realpath -e ./particular-wallpaper-0.3.0.tgz)"
   particular start
   ```

3. Leave that terminal running. In a second terminal:

   ```sh
   particular scene load chase           # each family pursues the next
   particular control --matrix red blue -0.75
   particular control --undo             # restore the previous rule
   particular stop                       # release the GPU and remove the layer
   ```

Prefer sliders? With **Eww for Wayland** installed, run `particular widget toggle`. Start the wallpaper from the panel, pick a family, and adjust its appearance or its attraction to another family. Set speed to zero to freeze it; settings edits still redraw the picture. No desktop config is edited by the installer.

## Under the hood

The renderer runs a Rust/wgpu simulation on a Wayland background layer. The panel and CLI share one settings model, one Unix socket, and one undo history. CI installs the packed tarball offline, starts it under headless Sway, waits for its first presented frame, and exercises controls and persistence across a restart.

- [Desktop guide](docs/guide.md): keybinds, Waybar, Arch, systemd, presets, troubleshooting and uninstall.
- [Architecture](docs/architecture.md): follow one edit from a slider to the GPU.
- [Contributing](CONTRIBUTING.md): build, test, add a scene, or cut a release.
- [MIT license](LICENSE).
