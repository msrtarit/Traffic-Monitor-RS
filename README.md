# traffic-monitor-rs

Shows upload speed, download speed, CPU use and memory use inside the Windows 11
taskbar. It is a small Rust program modelled on
[TrafficMonitor](https://github.com/zhongyang219/TrafficMonitor) 1.90.

## Build

You need [Rust](https://rustup.rs). Nothing else: the project uses Rust's GNU
toolchain, which brings its own linker, so Visual Studio and the Windows SDK are
not required. `rust-toolchain.toml` selects it automatically.

```powershell
cargo build --release
```

If PowerShell cannot find `cargo`, use its full path:
`& "$env:USERPROFILE\.cargo\bin\cargo.exe" build --release`

## Run

```powershell
.\target\release\traffic-monitor-rs.exe
```

The program is that one file; it can be copied anywhere. Copy it to its permanent
place (for example a `bin` folder here, which Git ignores) *before* turning on
"Start with Windows", because that setting remembers where the file is. Do not
leave it in `target`: `cargo clean` empties that folder, and a running program
there blocks the next build.

- **Right-click** the readings (or the notification area icon) for the menu:
  choose items, choose the network adapter, open the settings, see who made it, exit.
  It is drawn in the style of Material Design 3 and follows the light or dark
  taskbar.
- **Double-click** the readings to open Task Manager.
- **Hover** over them for details.
- Starting the program a second time opens the settings of the running copy.

It does not need administrator rights. It can run next to the original
TrafficMonitor: it moves aside instead of covering it.

Settings are kept in `%APPDATA%\traffic-monitor-rs\config.ini`. To keep them
elsewhere, start the program with `--config-dir <folder>`. To uninstall, turn off
"Start with Windows", exit, and delete the program and that folder.

## What is measured

| Reading | Source |
| --- | --- |
| Speeds | Byte counters of the network adapter, divided by the time actually passed. "Automatic" follows the adapter Windows uses for the internet; "All adapters" adds up the physical ones. 1 KB is 1024 bytes. |
| CPU | The `% Processor Utility` performance counter, as in Task Manager. If it is unavailable, the time the processors were not idle. |
| Memory | Physical memory in use, as Windows reports it. |

## Not included

These features of the original are left out of this version:

- the floating main window and its skins
- temperatures, GPU use, disk use and CPU frequency
- traffic history and today's total
- the connection details window
- warnings for high traffic, memory use or temperature
- plug-ins
- usage graphs and bars behind the numbers
- custom labels, a different colour per item, colour presets and a custom item order
- speeds in bits, and hiding the speed unit
- showing the readings on a second monitor's taskbar
- placement right next to the Start button, and vertical or item spacing settings
- other languages, and the update check

Known limits:

- With left-aligned taskbar icons the readings are always placed by the clock,
  because the left corner is taken. Very many open windows can then run into them.
- Windows has no official way to put anything in the Windows 11 taskbar. Like the
  original, this adds a window to it, which a future Windows update could break.

## Tests

```powershell
cargo test
cargo clippy --all-targets
```

One test simulates Explorer crashing, on an invisible desktop. Exit the program
first, then:

```powershell
cargo test --test explorer_restart -- --ignored
```

To compare the readings with other tools, print them to the console:

```powershell
cargo run --release --example readings -- 30
```

## Relation to the original

TrafficMonitor is published under the
["Anti 996" License 1.0](https://github.com/zhongyang219/TrafficMonitor/blob/master/LICENSE).
Its source was read to understand its behaviour. No code, icons, skins or
translations were copied; everything here, including the icon, was written anew.
