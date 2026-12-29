# Macro Center

A Crossplatform Visual Programming/Scripting App for keyboard and mouse macros

## Features

- Visual programming interface for creating macros
- Support for multiple platforms: Windows, macOS, Linux (x11 and wayland as soon as [162](https://github.com/tauri-apps/global-hotkey/pull/162) gets merged)
- Submacro support for reusable code blocks
- Data nodes for storing and manipulating variables and control flow
- Record and playback functionality for easy macro creation

## Download

You can download the latest release from the [releases page](https://github.com/lucascompython/macro-center/releases).

## Running macros

Click **Run** to register the project’s shortcuts. Use **Stop** or **Ctrl+Shift+F12** to disarm all bindings and release held inputs. If a shortcut cannot be registered, the project stays disarmed.

A Key Bind runs **Once** by default. **Hold** repeats until release. **Toggle** repeats until the next press. The interval measures time between starts. A slow run skips missed ticks. For a four-click-per-second target, connect a Toggle binding at 250 ms to a Mouse Click node.

The editor sends the graph to Rust when you start the project. Restart execution to apply edits. One native worker schedules the bindings and owns the input simulator. Delays and shell waits let other bindings run. The editor displays variable snapshots and saves persistent values in the existing local storage.

### Choosing keyboard input

| Action                   | Example          | Playback                                                        |
| ------------------------ | ---------------- | --------------------------------------------------------------- |
| Key Press · Physical key | `physical:KeyQ`  | Press the same position, even when the keyboard layout changes. |
| Key Press · Named key    | `Enter`, `Shift` | Use a logical key without specifying its location.              |
| Key Press · Character    | `é`              | Send a single Unicode character as a key event.                 |
| Type Text                | `café`           | Enter a string without individual press and release actions.    |

Recordings use physical positions for letters, sided modifiers and keypad keys. For example, `physical:AltRight` is AltGr on layouts that use it. The active layout and Num Lock determine what the target application receives. Use Type Text for exact wording. Existing single characters and named keys keep their previous meaning.

## How to build

You need the nightly toolchain of Rust installed.  
For development builds, you also need to install the cranelift backend for better compile times.

```bash
git clone https://github.com/lucascompython/macro-center
cd macro-center
# install deps
cd src && bun install

# build
cd ..
cargo xtask dev
# or
cargo xtask release
```

## Demo

![macro-center-demo](demo/demo.png)
