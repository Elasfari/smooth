# Smooth on Linux

Smooth runs on Linux as a pure-Rust binary with no C system-library build dependencies (`tiny-skia`, `cosmic-text`, `wayland-client`, `x11rb`, `zbus`, `image`, `sha2`).

## Quick start (pre-built static x86_64 binary)

```bash
chmod +x smooth
./smooth --try        # run without modifying panel space
./smooth              # normal run (or focus settings if already running)
./smooth --install    # install to ~/.local/bin/smooth + desktop entry
./smooth --uninstall  # remove ~/.local/bin/smooth, desktop & autostart files
./smooth --quit       # cleanly shut down the running instance
./smooth --render home out.png  # headless render preview (no compositor needed)
```

## Building from source on Linux

No `pkg-config`, `-dev` C headers, or C compiler are needed — standard Rust is sufficient on Ubuntu, Debian, Fedora, Arch, etc.:

```bash
cargo build --release
./target/release/smooth --try
```

### Optional runtime CLI tools

Smooth integrates with external Linux desktop tools if present on `PATH`:

- `xdg-open` — open URLs, apps, and files
- `wl-copy` / `xclip` — clipboard text/image copy helpers (alongside built-in Wayland/X11 clipboard history watching)
- `grim` + `slurp` (Wayland) or `import` / `maim` / `scrot` (X11) — screenshot / capture actions
- `wpctl` / `pactl` — audio volume & mute state/controls
- `playerctl` — MPRIS fallback if needed (native D-Bus MPRIS runs via `zbus`)
- `nmcli` / `bluetoothctl` — Wi-Fi & Bluetooth toggles
- `notify-send` / `wtype` / `xdotool` — desktop notifications & paste automation

## Display backends

Smooth (`v0.7.1`) automatically picks a display backend at startup (override with `SMOOTH_BACKEND=wayland|x11|xdg`):

1. **Wayland (`zwlr_layer_shell_v1`)** — Hyprland, Sway, Niri, River, KDE Plasma, COSMIC. Creates click-through overlay surfaces with `wlr-layer-shell` anchor/exclusive-zone support (all four screen edges).
2. **X11 / XWayland (`x11rb`)** — Ubuntu GNOME (via XWayland), Xorg (XFCE, Linux Mint Cinnamon, i3, bspwm, Openbox). Uses ARGB32 visuals with `_NET_WM_WINDOW_TYPE_DOCK`, `_NET_WM_STATE_ABOVE`, `_MOTIF_WM_HINTS` borderless hints, `_NET_WM_STRUT_PARTIAL` for all four screen edges, and `XShape` (`SK::INPUT`) click-through regions.
3. **Wayland `xdg-shell` fallback** — standard Wayland toplevel surface when neither `wlr-layer-shell` nor XWayland `DISPLAY` is available.

### Layout, typography & RTL support

Smooth renders full bi-directional text shaping (`unicode-bidi` + Arabic contextual shaping fallback for headless fonts alongside system font fallback via `fontdb`) across top/bottom/left/right bar edges.

## Global keyboard shortcuts (`smooth --key`)

Because Wayland compositors isolate global keybindings from clients, Smooth exposes a Unix socket command (`smooth --key <action>`). Bind any of the following actions in your compositor or desktop environment:

Supported actions: `start` (`win`), `search`, `quick`, `notes` (`notifications`), `clips` (`clipboard`), `sound` (`volume`), `switch` (`switcher`), `tray`.

### Hyprland (`~/.config/hypr/hyprland.conf`)

```ini
bind = SUPER, Space, exec, smooth --key search
bind = SUPER, Return, exec, smooth --key start
bind = SUPER, V, exec, smooth --key clips
bind = SUPER, A, exec, smooth --key quick
bind = SUPER, N, exec, smooth --key notes
bind = ALT, Tab, exec, smooth --key switch
```

### Sway (`~/.config/sway/config`)

```ini
bindsym $mod+space exec smooth --key search
bindsym $mod+d exec smooth --key start
bindsym $mod+v exec smooth --key clips
bindsym $mod+a exec smooth --key quick
bindsym $mod+n exec smooth --key notes
```

### Niri (`~/.config/niri/config.kdl`)

```kdl
binds {
    Mod+Space { spawn "smooth" "--key" "search"; }
    Mod+D { spawn "smooth" "--key" "start"; }
    Mod+V { spawn "smooth" "--key" "clips"; }
    Mod+A { spawn "smooth" "--key" "quick"; }
    Mod+N { spawn "smooth" "--key" "notes"; }
}
```

### KDE Plasma

System Settings -> Shortcuts -> Add New -> Command or Script -> set command to `~/.local/bin/smooth --key search` (repeat for `start`, `clips`, `quick`, `notes`, `switch`).

### Ubuntu GNOME

Settings -> Keyboard -> Keyboard Shortcuts -> View and Customize Shortcuts -> Custom Shortcuts -> Add:

- Name: `Smooth Search`, Command: `/home/<you>/.local/bin/smooth --key search`, Shortcut: `Super+Space` (and repeat for `start`, `clips`, `quick`, `notes`).

## Known Linux limitations vs Windows

- **Global shortcuts & window capture**: On Wayland, apps cannot steal focus or intercept global `Super` / `Alt+Tab` combos on their own — configure compositor bindings to call `smooth --key <action>`.
- **GNOME / XWayland panel chrome**: Under Ubuntu GNOME, `--try` keeps GNOME's top bar and dock visible as expected; GNOME Shell extensions control hiding Ubuntu's own panels if you want Smooth solo.
- **Backdrop blur**: Linux uses software translucent glass layers rather than sampling live underlying compositor windows (Windows uses DirectComposition backdrop blur).
- **Deferred integrations**: AT-SPI screen-reader tree publishing (`uia`), outbound drag-and-drop file export (`take`), and Windows-only Explorer/Start integration are stubbed safely on Linux; clipboard copy/paste (`Ctrl+C` / `Ctrl+Enter`) works normally.
