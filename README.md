# nightwatch-dimmer

A tiny native Windows utility that displays a dimmable, burn-in-safe night clock while keeping your PC awake—and puts it to sleep when a watched process exits.

> **Download:** Grab the latest Windows executable from the [Releases](https://github.com/Shibly6/nightwatch-dimmer/releases) page.

## Key Features

- **Keep-Awake Mode:** Uses Windows power management (`SetThreadExecutionState`) to prevent the system from sleeping while still allowing displays to turn off.
- **Process Watch & Auto-Sleep:** Pass `--pid <number>` to monitor a running process (`OpenProcess` + `WaitForSingleObject`). When that process exits, `nightwatch-dimmer` releases the awake lock, calls `SetSuspendState` to suspend the PC, and exits.
- **Dim Night Clock & Burn-In Protection:** Renders the time, date, and status message in dark muted tones (base `#181C14` in `Consolas`) on a pure black background, shifting the text slightly every minute to reduce OLED/screen burn-in.
- **Multi-Monitor & Per-Monitor DPI Aware:** Uses `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` to cover all monitors or a specific monitor (ordered left to right), and automatically repositions windows on display changes (`WM_DISPLAYCHANGE`).
- **Auto-Hiding Controls:** Moving the mouse reveals on-screen buttons and the cursor for 4 seconds:
  - `DIM -` / `DIM +` — Adjust text brightness (40%–400% in 20% steps)
  - `SCREEN` — Cycle between all monitors and individual displays
  - `TASKBAR` — Toggle covering or revealing the Windows taskbar
  - `MONITOR OFF` — Turn off the display after a short delay (1.5s) via `SC_MONITORPOWER`
  - `EXIT` — Close the application
- **Keyboard Shortcuts:**
  - `Up` / `Down` — Increase / decrease brightness
  - `0`–`9` — Select monitor (`0` = all monitors)
  - `T` — Toggle taskbar visibility
  - `M` — Turn off monitor
  - `Esc` — Exit
- **Activity Logging:** Appends timestamped lifecycle events (`started`, PID exit, sleep errors, `stopped`) to `nightwatch.log` next to the executable.

## Tech Stack & Dependencies

- **Language:** Rust (2021 edition), Windows GUI subsystem (`#![windows_subsystem = "windows"]`)
- **Runtime Dependency:**
  - [`windows-sys`](https://crates.io/crates/windows-sys) `0.59` — Direct Win32 API bindings (`Foundation`, `Gdi`, `LibraryLoader`, `Power`, `SystemInformation`, `Threading`, `HiDpi`, `KeyboardAndMouse`, `WindowsAndMessaging`)
- **Build Dependencies:**
  - [`image`](https://crates.io/crates/image) `0.25` (`png`, `ico`, no default features) — Resizes `src/icon.png` into a multi-size ICO (`16`, `24`, `32`, `48`, `64`, `128`, `256` px)
  - [`winresource`](https://crates.io/crates/winresource) `0.1` — Embeds the generated `icon.ico` into the Windows executable
- **Release Profile:** Optimized for minimal binary size (`opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`).

## How to Run Locally

Ensure you have the Rust toolchain installed on Windows, then run:

```powershell
cargo run
```

You can pass CLI options after `--`:

```powershell
cargo run -- --monitor 1 --taskbar --pid 1234
```

### CLI Options

| Flag | Description |
| --- | --- |
| `--monitor <number>` | Show the overlay only on the specified monitor (1-indexed from left to right). Defaults to all monitors. |
| `--taskbar` | Keep the Windows taskbar visible instead of covering it. |
| `--pid <number>` | Watch the given process ID and suspend the system when it exits. |

## License

This project is licensed under the [MIT License](LICENSE).
