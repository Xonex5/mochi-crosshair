# Mochi crosshair

A crosshair in the middle of the screen, above games, for [Mochi](https://github.com/Xonex5/mochi). Clicks and keys go through it.

Created by [Xonex5](https://github.com/Xonex5).

## Features

- Five shapes: cross, T, X, circle and dot, each with an optional center dot.
- Length, thickness, gap, outline, opacity and color, changed live.
- A control center tile to show or hide it, and a page with every option and an enlarged preview of its exact pixels.
- Offset from the center, on the focused screen, on all of them, or on one by name.
- Everything is kept in `~/.local/state/mochi/crosshair.json`; Reset brings back the default green cross in the center.

It draws on the compositor's overlay layer with `wlr-layer-shell`, which Hyprland, Sway and niri have, so it shows over fullscreen games.

On Hyprland, a surface on the overlay layer can block direct scanout, where the compositor sends a fullscreen game's frames straight to the screen instead of compositing them, which costs some latency and GPU time. To check, run `hyprctl monitors -j` while the game is fullscreen and read the screen's `solitaryBlockedBy`: direct scanout needs the game to be the screen's only visible surface, and this field lists what stops that. If a reason there goes away after `mochi ipc crosshair hide`, the crosshair is the cause. `directScanoutBlockedBy` lists the remaining reasons. A game's own crosshair doesn't block it.

## Installation

It needs Mochi 0.5.0 or newer. The last version for Mochi 0.4.8 is commit `1506d48`.

Clone into your Mochi plugins directory:

```sh
git clone https://github.com/Xonex5/mochi-crosshair.git ~/.config/mochi/plugins/crosshair
```

In `~/.config/mochi/plugins.toml`:

```toml
[plugins.crosshair]
source = "path:plugins/crosshair"
```

Add `"crosshair"` to `modules` in `~/.config/mochi/config.toml`, then:

```sh
mochi plugins install crosshair
```

## Actions

```sh
mochi ipc crosshair toggle            # show or hide it
mochi ipc crosshair show
mochi ipc crosshair hide
mochi ipc crosshair style circle      # cross, t, x, circle or dot
mochi ipc crosshair next              # the next shape
mochi ipc crosshair size +2           # length or radius: 8, +2 or -2
mochi ipc crosshair thickness 3
mochi ipc crosshair gap 0
mochi ipc crosshair dot toggle        # on, off or toggle
mochi ipc crosshair color '#ff0000'
mochi ipc crosshair outline 0
mochi ipc crosshair opacity 70
mochi ipc crosshair move 0 -5         # 5 pixels up
mochi ipc crosshair position 0 20     # 20 pixels below the center
mochi ipc crosshair center
mochi ipc crosshair screen all        # focused, all, or a screen like DP-2
mochi ipc crosshair reset
mochi ipc crosshair status
```

On Hyprland, in `hyprland.conf`:

```ini
bind = SUPER SHIFT, C, exec, mochi ipc crosshair toggle
bind = SUPER SHIFT, X, exec, mochi ipc crosshair next
```

Or in a Lua config:

```lua
hl.bind("SUPER + SHIFT + C", hl.dsp.exec_cmd("mochi ipc crosshair toggle"))
hl.bind("SUPER + SHIFT + X", hl.dsp.exec_cmd("mochi ipc crosshair next"))
```

## Editing the card or page

An installed Mochi reads each view once. After changing `views/`, run `systemctl --user restart mochid` to see the change.
