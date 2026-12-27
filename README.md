# tray-reveal

Keeps **every** Windows 11 system tray icon visible on the taskbar.

Windows 11 removed the "Always show all icons" option, and hides every new tray
icon in the overflow menu by default. That lets background programs sit there
unnoticed, and you have to switch icons back on after updates.
`tray-reveal` runs quietly in the background and shows each new icon as soon as
it appears. It also logs which program added it, so you can spot anything you
didn't expect.

## How it works

Windows keeps one registry key per tray icon under
`HKEY_CURRENT_USER\Control Panel\NotifyIconSettings`. The DWORD value
`IsPromoted = 1` means "show on the taskbar". tray-reveal sets it on every icon,
then asks Windows to wake it (`RegNotifyChangeKeyValue`) the next time that key
changes. It uses no CPU while waiting and needs no admin rights.

## Use

```powershell
cargo build --release
.\target\release\tray-reveal.exe --install    # copy, start at login, start now
```

| Command | What it does |
|---|---|
| `tray-reveal` | Watch and show new icons as they appear |
| `tray-reveal --once` | Show all current icons, then exit |
| `tray-reveal --install` | Copy to `%LOCALAPPDATA%\tray-reveal`, start at login, start now |
| `tray-reveal --uninstall` | Stop starting at login |

The log is at `%LOCALAPPDATA%\tray-reveal\tray-reveal.log`.

To remove it completely: run `--uninstall`, end `tray-reveal.exe` in Task
Manager, and delete `%LOCALAPPDATA%\tray-reveal`.

## Develop

`cargo run` runs the watcher with a console window so you can see its output;
release builds have no window. `cargo test` runs the tests.

## License

MIT
