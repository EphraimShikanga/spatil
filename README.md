# Spatil

Spatil is a 3D spatial Wayland compositor built from the ground up in Rust using the Smithay toolkit.

Instead of treating the screen as a flat 2D plane for tiling or stacking windows, Spatil conceptualizes the user environment as an infinite 3D canvas with explicit $X$, $Y$, and $Z$ axes. By abandoning traditional desktop limitations, it maps application surfaces as textures onto 3D quads inside a global scene graph, so windows stand somewhere, in small groups, and you walk between them.

---

## Core Pillars & Architectural Vision

### 1. The Infinite 3D Scene Graph

Traditional compositors arrange surfaces using 2D trees or flat stacking orders. Spatil implements a rigorous **Scene Graph** architecture. Every window, group, and workspace is a geometric node possessing spatial properties:

* **Translation:** Position coordinates across $(X, Y, Z)$.
* **Scale:** Structural resizing across three dimensions.
* **Rotation:** Orientation modifications including pitch, roll, and yaw.

### 2. Standing in the World

You stand in the world, and each monitor shows what you see from there.

* **Looking & Walking:** Hold Super: the mouse looks around, and the wheel, two fingers or W A S D walk. In Strata you stay on the floor at eye height; in Aether you fly where you look.
* **Landing:** Let go of Super, or click, on a window and it comes up to your screen, flat, with one of its pixels to each screen pixel. The world shows in a thin gap round it.
* **Tiling:** Up to four windows share each monitor. Super+Shift+Space brings up the whole floor you're at; letting go of a window at the screen's edge adds it. Super+Space steps back until the whole floor is in view, and brings them up again.
* **Workspaces:** Bring two windows together and they become a workspace, one for each thing you're doing: three side by side in a gentle curve, up to three floors, and another building next door. Pull a window out, carry the whole workspace by its name as a small model, or bring two together to join them. A new window takes the next free place where you are, shows there first, and then comes up to your screen. Opening or closing a window never moves another.
* **Carrying:** Hold Super and pick a window up, then walk, turn or change floors with it. The place it would land on lights up. Let go and it settles there; throw it and it takes the next free place that way.
* **Switching:** A tap of Alt+Tab goes to the last window; held, you step back and choose, and nothing comes up until you let go. Super+Tab goes between workspaces, and Super with an arrow goes to the window beside or the floor above.
* **Minimizing:** A minimized window goes back to its place in the world, where you can see it still running.

### 3. Spatial Audio Mapping

Windows are treated as physical sound-emitting bodies in space. By interfacing directly with PipeWire, Spatil binds an application's spatial positions to the system's audio output:

* **Depth Attenuation:** Audio volume drops off naturally as a window's $Z$-coordinate moves further away from you.
* **Directional Panning:** Audio balances dynamically across left/right channels relative to the window's $X$ position on screen.

### 4. Non-Planar Configurations

Windows do not have to flatly face the viewport. Because surfaces are mapped onto 3D primitives, users can rotate surfaces along their vertical axis (Yaw) to orchestrate a virtual curved workspace or wrap-around monitor layout on a single flat display.

---

## Native UI & Interaction Layers

### 1. "Familiar" Core Shell Interface

Spatil replaces traditional 2D taskbars and status bars (e.g., Waybar) with **Familiar**, a native, contextual orb interface:

* **Placement:** The orb can be anchor-positioned dynamically into any screen corner — set in config, dragged with the mouse, or bound to a key, and remembered between sessions. While windows fill the screen it shrinks to a piece of its rim, or to a small clock.
* **System Tray:** Clicking the orb expands a compact, spatial interface revealing system tray status items, controls, and active applets.
* **Integrated Chronometer:** The orb body functions as the system clock. When the cursor is idle, the mouse cursor itself glides onto the orb and becomes the sweeping second hand, returning to your hand the moment you touch the mouse again.

**Familiar is the default, not a requirement.** Spatil implements
`zwlr_layer_shell_v1`, the same protocol bars and launchers use on sway, Hyprland
and niri, so **QuickShell, waybar, ags, eww, wofi, mako and friends run on Spatil
unmodified** — write against the standard protocol and your shell is portable off
Spatil as much as onto it. There is deliberately no Spatil-specific plugin API to
lock anyone in. Set `familiar_enabled = false` to hand the screen entirely to your
own shell, or leave Familiar on and run both: the orb keeps out of any exclusive
zone a panel reserves, and the tray specification permits many consumers, so a
third-party tray and Familiar's can show the same icons side by side. Anything a
Wayland protocol cannot express — where you stand, the scene mode, a window's place
in the world — is available over Spatil's JSON IPC socket instead.

### 2. Spatial Minimap & System Diagnostics

To navigate the infinite canvas efficiently, Spatil embeds a subtle, high-performance **Minimap** overlay:

* **Canvas Teleportation:** Positioned in a designated screen corner, the minimap renders a low-overhead orthographic representation of the $X/Y$ workspace coordinates. Clicking or dragging on the minimap takes you to those precise spatial coordinates.
* **Telemetry Overlay:** The background and layout structures of the minimap double as a real-time system resource monitor, translating hardware telemetry (CPU, memory, thermals) into visual density patterns or subtle color shifts within the map geometry itself.

### 3. Intelligent Workspace Automation (Gemini Engine)

Spatil incorporates a local orchestration engine powered by Gemini. By utilizing programmatic **Function Calling**, the compositor acts as an intelligent shell agent capable of interpreting natural language commands into direct compositor state manipulations:

* **Compositor Function Hooks:** The model maps user intents directly to execution signatures such as `open_application(app_id)`, `close_window(node_id)`, `translate_node(node_id, x, y, z)`, or `go_to(node_id)`.
* **Context-Aware Layout Management:** Users can issue high-level structural instructions (e.g., *"Group my active terminal and browser into a new background cluster, then take me to my main editor"*) and let the model execute the explicit scene graph updates.

---

## Features & Tech Stack

* **Smithay-Backed Infrastructure:** Leverages Rust's compile-time memory safety to guarantee stable state management, abstracting kernel-mode setting (KMS), hardware allocation, and core Wayland protocol parsing.
* **Places, not coordinates:** Every window in a workspace has an address (workspace, building, floor, place), and its position in the world is worked out from it. Both scenes share one arrangement, and unplugging a monitor moves nothing.
* **Depth of Field Rendering:** Integrated shaders dynamically manage blurring and focus algorithms based on a window’s proximity to the active camera viewport plane.
* **Raycast Input Resolution:** Mouse interactions map from 2D screen coordinate space into the 3D coordinate frame via ray-surface intersection algorithms to pinpoint target surfaces accurately.

---

## Technical Stack & Architecture

```
   +-------------------------------------------------------+
   |                        Spatil                         |
   |   [Scene Graph] -> [Camera Viewport] -> [Renderer]    |
   |   [Familiar UI]    [Spatial Minimap]   [Gemini Agent] |
   +-------------------------------------------------------+
                              |
                              v
   +-------------------------------------------------------+
   |                       Smithay                         |
   |   [Wayland Protocols]   [Event Loop]   [Backends]     |
   +-------------------------------------------------------+
          |                      |                   |
          v                      v                   v
   +--------------+      +---------------+    +------------+
   | Kernel / KMS |      |  libinput/UDev|    | PipeWire   |
   | (Graphics)   |      |  (I/O Input)  |    | (Audio)    |
   +--------------+      +---------------+    +------------+

```

* **Language:** Rust (Stable)
* **Foundational Layer:** Smithay
* **Async/Event Framework:** `calloop`
* **Audio Pipelines:** PipeWire integration
* **Automation Engine:** Gemini Core API / Function Calling

---

## Development & Testing Workflow

Spatil implements a **Nested Backend Architecture** for local debugging and risk-free iteration. This isolates the runtime environment from the physical hardware layer during heavy development cycles.

### Running a Nested Session

To run the compositor as a regular client window inside your current desktop environment:

```bash
cargo run

```

This instantiates a windowed backend instance running a dedicated local Wayland socket. You can launch test applications into Spatil's 3D environment by pointing their display environment variables directly to the freshly exposed socket.