# Vanta

<p align="center">
  <img src="assets/vanta-logo.png" alt="Vanta logo" width="360">
</p>

<h1 align="center">Vanta</h1>

<p align="center">
  <strong>A Linux desktop, engineered from the compositor up.</strong>
  <br>
  A native Rust desktop environment focused on responsive window management,
  coherent system controls, and a carefully crafted graphical experience.
</p>

<p align="center">
  <img alt="Development status: active prototype" src="https://img.shields.io/badge/status-active%20prototype-orange">
  <img alt="Language: Rust" src="https://img.shields.io/badge/language-Rust-b7410e">
  <img alt="Display protocol: Wayland" src="https://img.shields.io/badge/display-Wayland-4c7dff">
  <img alt="Compositor framework: Smithay" src="https://img.shields.io/badge/compositor-Smithay-5b21b6">
</p>

---

## What is Vanta?

Vanta is an independent Linux desktop environment being built in Rust. It combines a native Wayland compositor with a coordinated desktop shell and system components.

Vanta is not a desktop theme, a collection of window-manager scripts, or a reconfiguration of an existing desktop. Its compositor, window-management behavior, shell components, and system integration are developed as parts of one desktop system.

The project is guided by a straightforward idea: the desktop should feel like one responsive environment. Windows should be arranged deliberately, system controls should be easy to reach, and transitions should make changes understandable without getting in the user's way.

Vanta is under active development. The repository contains a working compositor and evolving shell components; it is not yet a production-ready desktop distribution.

## Design principles

### A desktop with its own engineering foundation

Vanta is written primarily in **Rust**. The compositor uses **Smithay**, a Rust framework for building Wayland compositors. This gives the project direct control over window surfaces, input, output handling, rendering, and desktop state while benefiting from Rust's ownership model and type system.

Rust is a deliberate architectural choice for core desktop infrastructure: the compositor is long-running, handles complex state, and sits on the critical path between user input and displayed frames.

### Window management that adapts

A desktop should use available screen space effectively as the set of open windows changes.

Vanta is developing an adaptive layout engine for arranging and resizing windows as applications open, close, and change focus. The goal is balanced, predictable layouts that reduce manual window management while preserving direct user control.

The compositor already contains window-management foundations for workspaces, floating windows, movement, resizing, snapping, minimizing, and restoration. More advanced automatic rearrangement and layout behavior remain active development areas.

### Motion with a purpose

Window movement, resizing, minimizing, and restoration should feel connected rather than abrupt. Vanta has a compositor-side motion system for animated position, scale, and opacity transitions.

Animation is treated as part of interaction design. It should communicate state changes, remain controlled, and never take priority over input responsiveness or rendering stability.

### One coherent desktop

The compositor and shell are developed together so that window behavior, the panel, dock, application access, quick settings, and system controls can share consistent interaction and visual rules.

The visual direction uses restrained translucency, depth, rounded surfaces, readable typography, and subtle motion. Effects should support hierarchy and clarity rather than obscure content.

### Performance is measurable

Performance is an engineering requirement, not a claim based on implementation language. Development pays attention to startup, time to first frame, input responsiveness, frame pacing, rendering overhead, idle resource use, and application launch behavior.

Changes should be evaluated with measurements on real hardware. Vanta does not claim performance advantages that have not been demonstrated.

## Current capabilities

The project is an evolving prototype. The following areas have working foundations in the repository:

- **Wayland compositor:** a Smithay-based compositor with nested and native backend paths.
- **Window management:** window tracking, focus, workspace state, floating behavior, movement, resizing, edge snapping, minimizing, and restoration.
- **Layout engine:** tiling and window-placement logic, with continued work on adaptive rearrangement as windows are added or removed.
- **Motion system:** compositor-managed transitions for window position, scale, and opacity.
- **Desktop shell:** panel, dock, application access, quick settings, and related desktop controls.
- **Application integration:** application discovery and launching through desktop application metadata and Linux services.
- **System integration:** components for interacting with desktop services such as networking, Bluetooth, power, and storage.
- **Settings:** an initial settings application and configuration infrastructure.
- **Local IPC:** typed messages for communication between desktop components.

These capabilities are under active development. Their presence in the repository does not imply that every feature is complete, polished, or ready for daily production use.

## Architecture

Vanta is organized as a Rust workspace of focused crates:

| Crate | Responsibility |
|---|---|
| `vanta-comp` | Wayland compositor, window state, input handling, layout, and rendering |
| `vanta-shell` | User-facing desktop shell, including panel, dock, and quick controls |
| `vanta-ipc` | Shared types and local communication between Vanta components |
| `vanta-system` | Linux system-service integration |
| `vanta-apps` | Application discovery, metadata, and process launching |
| `vanta-settings` | Desktop settings application and configuration interface |

The workspace is defined in the root `Cargo.toml`. Components have distinct responsibilities and communicate through explicit interfaces rather than relying on one monolithic desktop process.

### Graphics and platform foundation

| Layer | Technology | Role |
|---|---|---|
| Implementation language | Rust | Core desktop and system components |
| Display protocol | Wayland | Client/compositor communication |
| Compositor framework | Smithay | Wayland compositor building blocks |
| Native graphics | DRM and GBM | Linux device and buffer management |
| Rendering | EGL / OpenGL ES | Compositor graphics |
| Input | libinput | Keyboard, pointer, and other input devices |
| Session access | libseat | Seat and device access |
| Shell client integration | Smithay Client Toolkit, Wayland client | Desktop shell communication |
| System services | D-Bus | Integration with Linux desktop services |

The compositor supports a nested development backend as well as a native Linux graphics path. This allows development and testing inside an existing desktop session while work on native session integration continues.

## Repository structure

The main workspace is organized as follows:

```text
vanta/
├── Cargo.toml
├── Cargo.lock
├── README.md
├── assets/
│   └── wallpapers/
├── docs/
├── crates/
│   ├── vanta-comp/
│   ├── vanta-shell/
│   ├── vanta-ipc/
│   ├── vanta-system/
│   ├── vanta-apps/
│   └── vanta-settings/
└── ui/
    └── theme.json
```

## Development

Vanta is Linux software and is currently developed and tested on Fedora.

### Requirements

A development environment needs:

- A supported Linux distribution.
- Rust toolchain and Cargo.
- A Wayland session for nested compositor development.
- The system development packages required by Smithay and its enabled graphics, input, and session backends.
- A working graphics stack for the selected backend.

The exact native build dependencies depend on the distribution and the backend being built.

### Build

From the repository root:

```bash
cargo check --workspace
cargo test --workspace
```

The compositor package can be checked independently:

```bash
cargo check -p vanta-comp
```

**Local Smithay dependency:** the current `vanta-comp` manifest references a sibling Smithay checkout at `../../../smithay`. A fresh clone must provide a compatible checkout at that path or update the dependency to the intended Smithay source before building the compositor.

Backend selection and runtime configuration are still evolving. Running the compositor may require the development environment and session setup used by the project.

## Development direction

Current engineering priorities include:

1. Improving automatic window placement and proportional rearrangement as windows open and close.
2. Refining tiling, floating, resizing, snapping, and workspace behavior.
3. Improving compositor rendering, animation stability, and frame pacing.
4. Completing shell interactions across the panel, dock, application access, and quick settings.
5. Strengthening application discovery, launching, and system-service integration.
6. Expanding settings and configuration behavior.
7. Improving native session integration, startup, and resource usage.
8. Validating the desktop through repeatable functional and performance tests.

The roadmap is iterative. Priorities may change as implementation and testing expose new requirements.

## Project status

Vanta is an active engineering project with a working compositor prototype and an evolving desktop shell. Core window-management and rendering infrastructure is implemented, while broader integration, adaptive layout behavior, polish, and production readiness remain in progress.

The project does not currently provide a stable, general-purpose desktop release. Contributions, testing, and technical discussion should take the current development status into account.

## License

The project license has not yet been finalized. Until a license is published in this repository, all rights are reserved.

---

<p align="center">
  <strong>Vanta</strong><br>
  A different foundation for the Linux desktop.
</p>
