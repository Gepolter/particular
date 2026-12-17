# From slider to particle

Suppose you make the red family repel the blue family. That changes **red’s response to blue**; the reverse direction has its own rule.

1. The optional Eww panel sends a short edit to its FIFO. `bin/desktop.mjs` coalesces slider events and groups a drag into one undo step. The CLI equivalent is `particular control --matrix red blue -0.75`.
2. `bin/particular.mjs` sends a JSON request over `$XDG_RUNTIME_DIR/particular.sock`. The renderer in `src/control.rs` validates it, persists the accepted settings, keeps the previous settings for undo, and wakes the render loop. The UI gets the accepted state back, rather than assuming a write succeeded.
3. `src/main.rs` packs the 36 directional rules into nine four-component GPU vectors. The next simulation step reads the updated uniform. `src/compute.wgsl` calculates wrapped distances and advances each particle into a second buffer so all interactions see the same starting positions.
4. `src/draw.wgsl` draws an instanced quad per particle. Wayland frame callbacks pace presentation; elapsed time determines how many fixed physics steps are needed. Catch-up is bounded to four steps so waking after a long pause doesn’t create a backlog.

At speed zero the last picture stays on screen without requesting new frames. A settings edit or resize wakes the renderer and redraws that picture. A transient surface acquisition failure retries on a timer because there may be no presented frame to trigger another callback.

**Scope:** the renderer creates one compositor-selected background surface. The widget’s `--monitor` selects the *panel*, not a second wallpaper. The all-pairs simulation favors a simple, editable interaction model at a fixed 2,000 particles; changing that budget would warrant measuring GPU cost first.

## Measuring idle rendering

On an unobstructed 1280×720 headless Sway 1.12 output, the `chase` scene submitted **125 buffers in two seconds while moving, and zero in two seconds while frozen**. Editing the frozen scene submitted a new buffer; resuming restarted the animation. This measures client rendering activity, not GPU power consumption.

To repeat with a freshly packed archive in a layer-shell session:

```sh
PARTICULAR_FRAME_PROBE=1 bash tests/packed.sh ./particular-wallpaper-0.3.0.tgz
```
