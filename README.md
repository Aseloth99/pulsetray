<h1 align="center">PulseTray</h1>

<p align="center"><strong>A light system monitor that waits in the Windows notification area: click the icon, see your PC.</strong></p>

<p align="center"><b>English</b> | <a href="README.tr.md">Türkçe</a></p>

<p align="center">
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue">
  <img alt="Platform: Windows 10 and 11" src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4">
  <img alt="Tauri 2" src="https://img.shields.io/badge/Tauri-2-24C8DB">
  <img alt="Backend: Rust" src="https://img.shields.io/badge/backend-Rust-DEA584">
  <img alt="Svelte 5" src="https://img.shields.io/badge/Svelte-5-FF3E00">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/pulsetray-dark.webp">
    <img alt="The PulseTray panel in Advanced mode with sample data" src="docs/images/pulsetray-light.webp" width="720">
  </picture>
  <br>
  <sub>The panel in Advanced mode, with sample data and the Turkish interface (the app also speaks English).</sub>
</p>

PulseTray sits in the tray and costs next to nothing until you open it. A click on the icon (or **Ctrl+Alt+P**) opens a small panel with CPU, memory, GPU, network, disk, battery, latency, Wi-Fi, top apps and system details. It is a Tauri 2 app: a Rust backend measures, a Svelte 5 interface draws.

## Highlights

- **Ten tiles** (CPU, Memory, GPU, Network, Disk, Battery, Latency, Wi-Fi, Top Apps, System; plus an NPU tile on PCs that have one) in a Classic view and a more detailed Advanced view. Tiles that make no sense on your PC (a battery on a desktop, Wi-Fi without an adapter, a GPU without counters) do not appear, and Settings says why.
- **No administrator rights for the sensors by default.** Everything comes from interfaces Windows already offers (performance counters, the graphics kernel's performance interface, NVIDIA's NVML when the driver ships it, the WLAN API, battery and storage IOCTLs). The exceptions, and the optional Sensor Support for values Windows does not provide, are in [Sensors](#sensors-what-is-there-what-is-not).
- **Charts that also cover the time the panel was closed**, up to one hour, plus "who caused that peak?" (hover a CPU, memory, disk or GPU chart).
- **Mini Gauge:** a small always-on-top card on the desktop with FPS (and its 1% low), CPU, GPU, RAM, network and disk. One click makes it small (rings with the percentages only; you choose which), another opens it again towards the side with room. It never takes focus and hides during full-screen apps.
- **All Apps** (Ctrl+F): every running app in one list with search, sorting and details: what it is, version, folder, start time, charts, and each process with its command line.
- **Connections:** which app is connected to which site or address, which ports are open on your PC, and whether others on the network can reach them.
- **Who is using this file?** (All Apps > Files): a file that cannot be deleted, moved or renamed: paste it, choose it or drop it on the window, and PulseTray names the programs that have it open, for whole folders too. No administrator rights needed.
- **History** (Ctrl+H): the last 6 hours, 24 hours, 7 and 30 days of CPU, memory, GPU, temperature, network, disk, power and battery. Click any moment to see which apps used the processor, memory, graphics card and disk then. It survives restarts and stays on your PC.
- **Data usage:** download and upload per day for the last 31 days, this month and the last 30 days, and which apps used the network in the last hour, today or the last 30 days, from Windows' own records (no administrator rights).
- **Opt-in alerts** as Windows notifications (disk nearly full, memory near its limit, high temperature, worsening drive health, an app hogging the CPU).
- **Tray extras:** a live CPU, GPU or RAM percentage, or the CPU or GPU temperature, as the tray icon, a tooltip with live values, and a themed right-click menu.
- **CSV log** (optional): the readings written to a CSV file a day, every 2, 5 or 30 seconds, for a spreadsheet or a look back.
- **Per-tile customization:** hide, reorder, and choose rows, header badge and chart for each tile in Advanced view.
- **Two visual styles** (Neumorphic and Glassmorphic), light, dark or system theme, English and Turkish.
- **Self-updating:** a check every 4 hours, download with progress, SHA-256 verification, quiet restart, automatic roll-back when a new version keeps failing at start-up.

<p align="center">
  <img alt="The PulseTray panel in the Glassmorphic style with the dark theme, Advanced mode, sample data" src="docs/images/pulsetray-dark-cam.webp" width="720">
  <br>
  <sub>The Glassmorphic style with the dark theme (Settings > Appearance > Style).</sub>
</p>

## What it shows

| Tile | Classic view | Advanced view adds |
|---|---|---|
| CPU | load, clock | model, cores and threads, base clock, cache, temperature, per-core bars (hover for load and clock), what limits it (power, current, temperature) when that is measured |
| Memory | RAM and virtual memory (page file) rings | available, cached, committed memory, memory type, speed, modules, maker |
| GPU | load, memory | core and memory clock, temperature, fan, power (NVIDIA), what limits it as the NVIDIA, AMD or Intel driver reports it, one tab per GPU |
| NPU | load, shared memory | model, the apps using the NPU, load and memory charts; only on PCs that have an NPU |
| Network | speed, today's total | adapter, IP address, link speed, today / session / since-boot table; the clock icon in the header opens the data usage page |
| Disk | space used (red above 90 %), read and write speed | active time, all drives, activity, read and write of every physical disk (tabs, or a list when there are many), physical disk models, drive health |
| Battery | charge, power, time to full or empty | health, remaining energy (Wh), voltage, cycle count, power and charge charts; the clock icon in the header opens the battery history |
| Latency | a 3-minute or unlimited test | per-target average, minimum, maximum, jitter, loss, charts, continuous measurement |
| Wi-Fi | signal, link speed (when not connected: state and nearby networks) | network name, standard (Wi-Fi 5, 6, 7); when not connected: adapter, number of networks, strongest network |
| Top Apps | top apps by CPU, RAM, disk or GPU, with their icons | process count, up to 10 apps when the column has room; right-click: open file location, end task (asks once more) |
| System | uptime, operating system | motherboard, build number, thread and handle counts |

### More to know

- **Battery history** comes from Windows' own battery report (`powercfg /batteryreport /xml`, no administrator needed): how the battery's health developed since the first record, screen-on time on battery and on AC for up to the last 14 days (Windows keeps older days per week, so there can be fewer days; the header says how many), and the charge level of the last days.
- **Data usage page** (the clock icon on the Network tile): today, this month and the last 30 days, a bar per day for the last 31 days, and the apps that used the network in the last hour, today or the last 30 days. Days are PulseTray's own count (the Network tile's "Today"); days before PulseTray counted, and a day it counted only part of (the day it was set up, a late start) when Windows saw clearly more, come from Windows' data usage records (Settings > Network & internet > Data usage), which Windows keeps per network whether PulseTray runs or not. The app list is Windows' own record, up to a minute behind; traffic Windows cannot tie to an app (most often a virtual machine such as WSL) is shown as such. Read only while the page is open.
- **What limits the CPU and the GPU:** the CPU's limiters (power, current, temperature) when a source measures them (Windows, a running HWiNFO, or Sensor Support's helper on Ryzen 9000); the GPU's reasons from the driver: NVIDIA (NVML), separate AMD cards (ADL; for AMD graphics built into a processor that report can't be relied on, so it is not shown) or Intel (Level Zero). Without a measured source the row is not shown: it is never estimated.
- **All Apps** (Ctrl+F, or the link under the Top Apps tile): rows hold still while the pointer is over the list; the search also finds folders and process IDs. The list is measured only while the page is open.
- **Connections** (second tab of All Apps) reads Windows' connection table, never the traffic itself. Site names come from Windows' own DNS cache, so nothing is asked over the network; apps that do their own lookups (browsers with secure DNS) show plain addresses. Connections inside the PC are hidden until you ask for them.
- **Files** (third tab of All Apps) asks Windows itself which programs have a file or a folder open, only when you ask. For a folder it looks at everything inside (up to 60,000 files and folders, some nine seconds at most) and says so when it could not look at all of it. Links are not followed, files that are only in the cloud are left alone, and nothing is changed. "Go to Its Window" brings the program to the front; ending it asks once more.
- **History** (Ctrl+H, or the clock in the header): one line a minute in the app's data folder, and one with the first five apps of that minute: about 30 MB for 30 days if the PC is never off. A click on a chart (or the arrow keys and Enter) lists the apps of that moment; for longer slots their average and, in the tooltip, their busiest minute. Days recorded before version 1.3 know only the first app. Times when the PC was off or asleep are hatched, never drawn as zero. Settings > General > **Keep History** turns it off or deletes it.
- **CSV log** (Settings > General, off by default): one row every 2, 5 or 30 seconds in `Documents\PulseTray Logs\PulseTray YYYY-MM-DD.csv` (UTF-8, comma-separated, header in the app's language): CPU load, clock, temperature, power and what limits it, RAM, committed memory, every GPU's load, temperature, power, clock, memory and limits, disk and network rates, battery, FPS and its 1% low. A value that is not measured is an empty cell. While Excel has the day's file open, rows go to the next one (`PulseTray YYYY-MM-DD (2).csv`). Logs older than 30 days are deleted (only PulseTray's own, never one dated after today).
- **Quick switch:** in Advanced view, click a tile's header badge or the chart's name (with the small arrow) to pick another value or chart right there, e.g. CPU temperature or clock instead of usage. "Add chart" under a tile's charts puts another one below (CPU, Memory, GPU and Disk can show all of theirs at once), and the × next to a chart (or its menu) takes it away again. It is the same choice as below. Every chart's header shows the average and the peak of the time it covers.
- **Customize** (Settings > Modules, slider icon): in Advanced view, choose each tile's rows, header badge and charts (as many as you like, in the order you choose; the preview on the left is live, so you can add, switch and remove charts right there). Top Apps also has a start tab, list length, tabs, icons and the ×n counter; Latency has chart, summary values and the IP row. Options your PC cannot measure are greyed out with the reason underneath; a tile that was set to one falls back to the first measurable option.
- **Pin the panel:** it stays open, can be dragged and resized, and remembers its size separately for Classic and Advanced.
- **Wi-Fi and location (Windows 11 24H2 and later):** Windows gives the network name, the signal and the networks around only while desktop apps may use the location, and asking for them without that permission makes Windows show its location prompt. PulseTray never asks: without the permission the Wi-Fi tile shows the adapter, its state (connected, not connected, off) and the link speed, with a one-line note and a **Location Settings** button that opens Windows' location page. The switch is only read, never changed.
- **Tiles** can be hidden and reordered, separately for each view. On a fresh start Latency and Wi-Fi are off and System is on. PulseTray registers itself to start at login on the first run; Settings > General > **Start at Login** turns that off, and it is not switched on again afterwards.
- **Charts:** Advanced view looks back 3 minutes, 15 minutes or 1 hour; history is recorded while the panel is closed. The axis label says what a chart shows; hovering shows the value at that moment.
- **Top-app history:** "Who caused that peak?" lists the top 3 apps at that moment for the CPU, memory, disk and GPU charts. The app list is sampled every 6 seconds while the panel is closed and kept for the last hour. GPU history only exists for moments when the GPU counters were running (GPU tile, tray icon or gauge showing GPU).
- **Alerts** (Settings > Alerts, everything off until you switch it on): drive nearly full (85 / 90 / 95 %), committed memory above 90 % of its limit for 30 s, GPU above 80 / 85 / 90 °C for 30 s (drives at their own warning temperature), drive health got worse (reported once, not again after a restart), one app using 30 / 50 / 80 % of the CPU for 5 minutes. They are held back while a game or full-screen video is in front, and clicking a notification opens the panel. An enabled alert keeps reading what it needs while the panel is closed.
- **Drive health:** for NVMe drives, health state (Good / Caution / Bad), temperature, wear, data written and power-on hours without administrator rights; for SATA drives, temperature where the drive supports it. The Disk tile's header can show the hottest drive.
- **Tray icon** (Settings > Appearance): the logo, the live CPU, GPU or RAM percentage, or the CPU or GPU temperature (°C; the square turns amber within 10 °C of the temperature alert's threshold and red at it). Without a measured temperature the logo stays. **Tray menu** (right-click): **Update · vX** at the top when an update is waiting, **Show** (or **Hide** while a pinned panel is open), **Settings**, **Theme** (System, Dark, Light; it changes the panel, the gauge and the menu at once), **Mini Gauge** (checked when on), **Exit**. A single click on the icon toggles the panel.
- **Styles** (Settings > Appearance): *Neumorphic* (default, soft embossed surfaces) or *Glassmorphic* (frosted panels over a gentle gradient). The window is transparent, so the blur only blurs what the page itself draws, not your desktop; therefore the glass background is a static gradient inside the page, and the gauge and the tray menu use an opaque glass-look fill. Unknown stored values fall back to Neumorphic.
- **Language:** Auto (follows the system language), TR · Türkçe or US · English.

### Why Is It Slow?

In the tray menu and at the top of the panel. It measures for 5 seconds and names what most likely holds the PC back: memory running out, a processor at full load or slowed down by heat, a lagging disk, a drive that is nearly full, a busy graphics card and so on, with the apps behind each cause, which can be ended right there. An alert (Settings > Alerts) also reports an app without a window that has kept the processor busy for 10 minutes.

### Mini Gauge and FPS

A small card that stays on top of the desktop. Drag it anywhere (the position is remembered); it does not take focus and does not show in Alt+Tab; it can let clicks through (Settings > Mini Gauge > Click-Through) and hides while a full-screen game or video is in front (switchable). Opacity runs from 50 to 100 % in steps of 10 (90 % by default): at the low end, content moving behind the card (chat, video) shows through, which can look like flicker, and the labels get harder to read. FPS is shown large on top: 60 and above green, 30-59 orange, below 30 red. Next to it, the **1% low**: the average frame rate of the slowest 1% of frames over the last 20 seconds (in the same colours), which shows stutters the average hides. The Disk row also has the free space of the Windows drive. Arrows, units and rows keep their places while the numbers change. Theme and language follow the panel at once. Switch it on in Settings > Mini Gauge or from the tray menu.

**FPS** (selected in the gauge settings) counts the frames of the app in front. Nothing is injected into the game: PulseTray listens to the ETW events Windows writes for every presented frame (the same events PresentMon and the Xbox Game Bar use), DXGI for DirectX 10/11/12 and D3D9 for DirectX 9. For Vulkan and OpenGL the graphics kernel's present history is listened to only for a few seconds when the app in front does not use DirectX, because that source produces tens of thousands of events per second while a game runs. Measuring runs only while FPS is selected in the gauge. It needs an administrator or an account in the "Performance Log Users" group: where Windows refuses, there are two buttons under the warning. "Give Permission for Good" adds your account to that group after Windows has asked for your consent once; it counts from the next sign-in on and does not make you an administrator (to undo it: `net localgroup "Performance Log Users" <account> /delete` as administrator). "Restart as Administrator" is for right now: it lasts until PulseTray is closed or updated, and the web pages and folders it opens, and an update, still run with your ordinary account. Browsers do not show up, because they draw frames in a separate process.

### Latency test

Nothing is pinged in the background. The test runs only when you start it (3 minutes or unlimited), or in Advanced view while **Continuous** is on and the panel is open (then there is no timed test and the card says "Measuring continuously"). When a full-screen app such as a game or a video is in front, measuring stops by itself. Targets (default: gateway, Cloudflare 1.1.1.1, Google 8.8.8.8, up to 6) are edited in Settings; while the Latency module is off that section is hidden. It uses Windows' `IcmpSendEcho`, so no administrator is needed.

## Sensors: what is there, what is not

All of it works without administrator rights and with what Windows itself provides, with one exception: FPS (see above). Values Windows does not provide on a given PC can come from the optional Sensor Support (below).

- **CPU load** is the share of time the cores were busy (total, per core and for apps, the same measure). Task Manager multiplies it by current-over-base clock, so in turbo it can show 100 % while some cores idle; PulseTray does not.
- **CPU temperature** is the hottest ACPI thermal zone. On most machines that is the processor, but the motherboard decides, so treat it as approximate. On most AMD Ryzen desktops Windows exposes none at all. While MSI Afterburner or HWiNFO is running, PulseTray reads the real die temperature from the shared memory those tools publish instead (no driver and no administrator rights on PulseTray's side; in HWiNFO switch on *Shared Memory Support*), and the tooltip names the source. Otherwise Sensor Support, when switched on, supplies it.
- **CPU power** comes from Windows' "Energy Meter", which exists on Intel only. On AMD Ryzen there are no watts without a kernel driver, which PulseTray never installs on its own; a running Afterburner or HWiNFO supplies them the same way as the temperature, or the optional Sensor Support does.
- **GPU load and temperature** come from Windows' performance interface (like Task Manager).
- **GPU power and fan** come from the driver on NVIDIA; on other cards Sensor Support can fill them in. A sleeping GPU is not woken up just to read it.
- **Per-app network usage** live, second by second, needs administrator rights, so it is not in the Top Apps tile; the data usage page shows it per app from Windows' own records instead (up to a minute behind).
- Top Apps is a quick ranking, not an accounting tool; values can differ from Task Manager. Work done inside WSL 2 or another virtual machine (for example a CUDA job on the graphics card) is not visible per program: its CPU, memory and GPU load are counted on the `vmmem` row. "End task" leaves PulseTray's own processes and Windows' critical processes alone.

### Optional Sensor Support

Off by default; PulseTray works fully without it. When a tile has a value it cannot read on this PC (for example CPU temperature and power on AMD Ryzen, GPU power and fan on non-NVIDIA cards, a drive's temperature), it shows a small **Install Sensor Support** offer that can be dismissed for good; the switch is also in Settings > General. After a confirmation it:

- downloads LibreHardwareMonitor 0.9.6 (MPL-2.0) from its official GitHub release, pinned and checked by SHA-256;
- installs it into `Program Files\PulseTray Sensors` (readable by SYSTEM and administrators only) with one administrator prompt; if the PawnIO driver (2.0 or newer) that LibreHardwareMonitor needs is missing, its own installer opens once;
- starts it with PulseTray and stops it when PulseTray quits, through a scheduled task that runs as SYSTEM: no window, no tray icon, no further prompt, and nothing left running; a second graphics card that Windows has put to sleep is left asleep;
- protects its sensor page (port 8085 by default) with a random password only PulseTray knows, kept encrypted for the Windows user; the firewall is not changed.

Windows' own values always come first; LibreHardwareMonitor only fills the gaps, and the values appear in the tiles they belong to. Switching Sensor Support off offers to remove everything it installed (the task, the folder, and PawnIO if it installed it). A LibreHardwareMonitor you installed yourself is never touched; if its web server is on, it is only read.

## Install

### Official build

Installer and portable executable: **https://macik.com.tr**

Each [GitHub release](https://github.com/Aseloth99/pulsetray/releases/latest) also carries an exe built from this repository's source at that version's tag. It takes its updates from the same channel as the official build.

**Unattended install:** the same exe saved as `PulseTray-Katılımsız.exe` (any file name containing "Katılımsız" or "Katilimsiz" works) installs PulseTray for the current user when opened, without questions or administrator rights: it goes to `%LOCALAPPDATA%\Programs\PulseTray`, gets Start menu and desktop shortcuts and an entry in Settings > Apps, where it can be removed (or `PulseTray.exe --kaldir`, with `--sessiz` for a silent removal). Under any other name the exe runs as a portable app.

Windows 10 or 11 and the WebView2 runtime are required. The installer sets PulseTray up per user (no administrator rights) and fetches the WebView2 runtime if it is missing.

### From source

Prerequisites:

- Windows 10 or 11, the [Tauri prerequisites for Windows](https://v2.tauri.app/start/prerequisites/#windows) (Microsoft C++ Build Tools, WebView2)
- [Rust](https://rustup.rs) (the toolchain is pinned in `rust-toolchain.toml`; rustup installs it by itself)
- Node.js 22.18 or newer (the tests rely on Node's built-in TypeScript type stripping, which is on by default from 22.18)

```powershell
git clone https://github.com/Aseloth99/pulsetray.git
cd pulsetray
npm install
npm run tauri dev
```

`npm run tauri dev` starts the Vite dev server and the app.

> **Good to know for builds you run yourself.**
> - On its first run with fresh settings, PulseTray registers itself for **Start at Login**: an entry named `PulseTray` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, pointing at the running exe. That also holds for `npm run tauri dev` (the web view's settings storage differs between dev and release builds, so a dev run counts as a first run), and it takes over the entry of an installed official copy. For experiments, set another `identifier` in `src-tauri/tauri.conf.json`: the entry is then named `PulseTray (<identifier>)` and the settings storage is separate too. Settings > General > Start at Login switches it off.
> - A release build you compile uses the same update channel as the official build, and **Install Updates Automatically** is on by default: once the server offers a newer version than yours, it replaces your own exe. Switch both update options off in Settings > General if you do not want that. A development build never checks for updates and never replaces itself.

## Usage

| Do this | To get |
|---|---|
| Click the tray icon, or press **Ctrl+Alt+P** | open or close the panel (the shortcut can be switched off in Settings > General; Settings tells you if another app already owns the combination) |
| Right-click the tray icon | the tray menu |
| **Esc** | go back from Settings / battery history / the update screen, then close the panel (unless pinned) |
| Header: **Advanced** switch | Classic or Advanced view |
| Header: fit icon, or a double click on an edge | resize the panel to what its tiles need (the icon appears when the panel is not that size) |
| Header: pin icon | keep the panel open; drag and resize it |
| Header (Advanced view): sun / moon icon | quick light / dark switch (the "System" choice stays in Settings) |
| Header: gear icon | Settings |
| Header: clock icon, or **Ctrl+H** | History |
| **Ctrl+F**, or the link under Top Apps | All Apps with search; its second tab is Connections |
| Hover a chart | value at that moment, and the top apps at a peak |
| Right-click an app in Top Apps | open file location, end task |

Settings sections: **Appearance** (theme, style, language, tray icon), **Modules** (show, hide and reorder tiles, Customize; Latency targets when the module is on), **Mini Gauge**, **Alerts**, **General** (shortcut, Start at Login, update options, version, **Check Now**, link to macik.com.tr, Exit).

## Updates and announcements

Every 4 hours PulseTray asks `https://macik.com.tr/api/updates/check` (with the app name and the installed version) whether a newer version exists. The check only asks; it downloads nothing. It can be switched off in Settings > About > **Check for Updates Automatically**; the manual **Check Now** always works.

- When a newer version exists, the panel and the tray menu show **Update · vX**. It opens the update screen (version, download size, release notes as plain text). **Update** downloads the package (progress bar, **Cancel**), verifies it, restarts quietly into the new version and shows an "updated" notification. Errors appear on the same screen with **Retry**; the old version keeps running.
- **Install Updates Automatically** (needs the automatic check; on by default) does the download and install in the background, when the panel is closed and no latency test is running. Without a server-provided SHA-256 checksum nothing is installed automatically; the update is only offered.
- The download must come from `macik.com.tr` over https (redirects are checked hop by hop) and match the server's SHA-256; it is checked to be a complete `.exe` before it is used.
- If a new version dies at start-up twice, the previous version is restored automatically and that version is not offered again.
- The server can send a one-line **announcement**. It appears above the panel and is dismissed with the cross. The link in an announcement is only opened if it is an https address on macik.com.tr.

## Command line (for scripts and AI)

`PulseTray.exe --cli <command> [options]` gives the numbers PulseTray measures as JSON, without opening a window: no tray icon, no notifications, no update check. It also works while PulseTray is open, and it does not contact the open app. From source: `cargo run -- --cli <command>` in `src-tauri`.

Every line on stdout is one JSON object: progress lines `{"event":"progress",...}` and, last, exactly one result, `{"ok":true,...}` or `{"ok":false,"error":{"code":"...","message":"..."}}`. Keys are English. Exit codes: `0` success, `1` the job failed or was stopped, `2` wrong command, option or value. `--result FILE` also writes the result to a JSON file.

| Command | What it does |
| --- | --- |
| `snapshot` | Everything at once: CPU (load per logical processor, clock, temperature, power), GPUs and NPUs (load, memory, temperature, clocks, fan, power), memory and commit, disks (activity, volumes, and per drive its model, temperature and NVMe health), network (speed, adapter, Wi-Fi), battery, system counts and the busiest apps. `--interval SECONDS` is the time loads and speeds are measured over (default 0.5), `--top N` the length of each top list (default 5) |
| `watch` | The same fields again and again, one JSON line per sample, then a summary with minimum, average and maximum. `--interval SECONDS` (default 1), `--count N` (default 10; `0` runs until stopped), `--top N` (default 3) |
| `processes` | The busiest apps, grouped by program name like the Top Apps tile, with their process ids. `--sort` takes `cpu`, `ram`, `disk` or `gpu` (default `cpu`); `--top N` (default 10; `0` lists all) |
| `diagnose` | Why is this PC slow? Measures for a few seconds (`--seconds`) and lists what holds it back, worst first, with the apps behind it |
| `help [command]` | Every command, option and example, as JSON |
| `version` | The app version |

```powershell
PS> $s = .\PulseTray.exe --cli snapshot | ConvertFrom-Json
PS> $s.cpu.usage_percent, $s.memory.usage_percent, $s.disks.drives[0].temperature_c
7.4
48.2
41
PS> (.\PulseTray.exe --cli processes --sort ram --top 3 | ConvertFrom-Json).processes.name
chrome.exe
Code.exe
explorer.exe
```

The command line only reads: it changes nothing, writes no settings, starts no other program and sends nothing over the network. Loads and speeds are rates, so each command reads twice, `--interval` seconds apart; a snapshot takes about a second. Percentages run from 0 to 100. An app's `cpu_percent` is its share of the whole CPU, as in Task Manager, and `ram_bytes` is its private working set. Temperatures and power come from Windows, the drives, the GPU driver, and MSI Afterburner or HWiNFO when one of them runs (`temperature_source` and `power_source` say which). The optional Sensor Support is not used by the command line and never started, so a value only it can read is `null`, as is anything this PC doesn't report. Non-ASCII characters on stdout are written as `\uXXXX` escapes, so Windows PowerShell 5.1 reads them correctly. The exe has no console of its own: pipe or capture the output as above, or use `start /wait` in `cmd.exe`, so the shell waits for the result. To stop a `watch`, press `Ctrl+C` in the terminal or end the process; the result then reports `cancelled`, with the samples and the summary so far.

## Architecture

```mermaid
flowchart LR
  subgraph rust ["Rust backend (src-tauri/src)"]
    sampler["Sampler thread<br/>metrics.rs"] --> sources["sysinfo, pdh, procs, gpusensors,<br/>battery, diskhealth, wifi"]
    sampler --> history["history.rs<br/>chart history"]
    sampler --> alerts["alerts.rs + toast.rs<br/>notifications"]
    lib["lib.rs<br/>windows, tray, commands, events"] --> probes["ping.rs, fps.rs"]
    updater["crates/app-kit + app-shell<br/>update check, download, install"]
  end
  subgraph ui ["Svelte UI (src)"]
    panel["panel: routes/+page.svelte"]
    menu["tray menu: routes/menu"]
    hud["mini gauge: routes/hud"]
  end
  sampler -- "metrics event, 1 s / 2 s" --> panel
  lib <-- "invoke / events" --> panel
  lib <--> menu
  lib <--> hud
  updater --> lib
```

The sampler thread measures every second while the panel (or the gauge) is visible and every 2 seconds otherwise, keeps the chart history on the Rust side, and pushes each sample to the windows as an event. The panel, the right-click menu and the gauge are three web views with their own pages; the main window owns the settings and hands the gauge and the tray menu what they need through the backend and the saved settings. The web views are created only after the app state exists (`"create": false` in `tauri.conf.json`), and a hidden panel's web view is asked to give memory back after a minute.

```
pulsetray/
├── package.json  package-lock.json  vite.config.js  tsconfig.json
├── assets/icon.svg                 source of the app icon
├── scripts/collect-release.ps1     collects the build output into release/ and writes SHA256SUMS.txt
├── src/                            SvelteKit UI (static adapter, single-page mode)
│   ├── routes/
│   │   ├── +page.svelte            panel: header, tiles, Settings, battery history, update screen
│   │   ├── menu/+page.svelte       right-click tray menu (a small window of its own)
│   │   └── hud/+page.svelte        desktop mini gauge (a window of its own)
│   ├── lib/
│   │   ├── tiles/*.svelte          one component per tile
│   │   ├── metrics.svelte.ts       store: live metrics, chart history, latency state
│   │   ├── settings.svelte.ts      persisted settings (theme, style, tiles, details, gauge, alerts)
│   │   ├── prefs.ts  tiledetail.ts  traymenu.ts  format.ts  notes.ts   pure logic (unit-tested)
│   │   ├── i18n.ts  tr.ts          English and Turkish strings
│   │   └── update.svelte.ts  caps.svelte.ts  ...
│   └── app.css  glass.css          the two visual styles
├── tests/                          node --test: settings rules, strings, tray menu
├── crates/
│   ├── app-kit/                    self-update, unattended install, the command line's JSON Lines, announcements
│   └── app-shell/                  its Tauri side: the update flow, the start and the end of the process, the tray icon without waiting for the taskbar
└── src-tauri/                      Rust backend and Tauri configuration
    ├── Cargo.toml  Cargo.lock  tauri.conf.json  capabilities/default.json  icons/
    └── src/
```

| Module (`src-tauri/src`) | Job |
|---|---|
| `lib.rs`, `main.rs` | application state, windows, tray, global shortcut, all Tauri commands and events |
| `metrics.rs` | the sampler: CPU, memory, disks, network, battery, GPU, Wi-Fi, processes into one `Metrics` snapshot |
| `connections.rs`, `dnsnames.rs` | the Connections tab: TCP and UDP tables with their processes, site names from the DNS cache |
| `appdetail.rs` | an app's details on the All Apps page |
| `longhist.rs` | the History page: a line a minute on disk, 30 days |
| `pdh.rs`, `procs.rs` | performance counters (GPU, disk activity) and per-process CPU, memory, disk from one system call |
| `gpusensors.rs`, `battery.rs`, `diskhealth.rs`, `wifi.rs` | GPU clocks, temperature, fan, power; battery capacity and power; drive health; Wi-Fi |
| `extsensors.rs` | CPU temperature and power from a running MSI Afterburner / HWiNFO (their shared memory) |
| `lhm.rs`, `lhmsetup.rs` | optional Sensor Support: reading LibreHardwareMonitor, and its download, invisible install and removal |
| `hardware.rs` | static hardware facts, read once on a separate thread |
| `history.rs` | chart history kept on the Rust side, also while the panel is closed |
| `ping.rs`, `pingstate.rs` | ICMP latency probes and the test state machine (pure logic, unit-tested) |
| `fps.rs`, `fpsaccess.rs`, `hud.rs`, `fullscreen.rs` | FPS from ETW, the permission it needs, the mini gauge window, full-screen detection |
| `alerts.rs`, `toast.rs` | alert rules and Windows notifications |
| `apps.rs`, `trayicon.rs`, `batteryreport.rs`, `usage.rs`, `autostart.rs` | app icons and actions, the live tray icon, battery history from `powercfg`, per-day network totals, start at login |
| `shell.rs` | when an update may go in, and what the interface hears about it (check, download, SHA-256 check, install and roll-back are in `crates/app-kit`) |
| `quick.rs`, `opening.rs` | the panel opens at once on a busy PC too: priority of the own processes, and a line in the log when an opening took long |
| `settle.rs` | an older download's versioned file name becomes `PulseTray.exe` |
| `cli.rs` | the command line (`--cli`): `snapshot`, `watch`, `processes` on the same sampler (JSON Lines output, options, help and Ctrl+C: `cli_io.rs` in `crates/app-kit`) |

## Build

```powershell
npm install
npm run tauri build
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\collect-release.ps1
```

`tauri build` produces the NSIS installer (`src-tauri\target\release\bundle\nsis\`) and `pulsetray.exe`. `collect-release.ps1` gathers them into `release\` as `PulseTray-Setup-<version>.exe`, `PulseTray-<version>-portable.exe` and `SHA256SUMS.txt`.

To keep your user name out of the compiled executable (cargo registry paths would otherwise end up in it), set path remapping before building (`RUSTFLAGS` is split at spaces, so for paths with spaces use `CARGO_ENCODED_RUSTFLAGS` instead):

```powershell
$env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE\.cargo=C:\cargo --remap-path-prefix=$env:USERPROFILE\.rustup=C:\rustup --remap-path-prefix=$PWD=."
npm run tauri build
```

## Tests

```powershell
npm test                 # node --test: settings rules, strings, tray menu
npm run check            # svelte-check (types in the Svelte and TypeScript code)
cd src-tauri
cargo test               # Rust unit tests
```

A few Rust tests are marked `#[ignore]` because they read the real hardware, show notifications or need a network; run them on purpose with `cargo test -- --ignored --nocapture`.

The command line also has end-to-end tests that run a built release `pulsetray.exe` (pipes, exit codes, terminal output, Ctrl+C, no window, no WebView2, nothing installed by a "Katılımsız" copy). They are skipped unless `PT_CLI_EXE` points at the exe:

```powershell
$env:PT_CLI_EXE = "$PWD\target\release\pulsetray.exe"
cargo test cli_exe -- --test-threads=1
```

## Platform notes

PulseTray is a Windows application. Some modules contain branches for macOS and Linux (start at login, notifications) that are covered by unit tests of their text output but have never been run on those systems; treat them as experimental. The project is not expected to build on other platforms as it stands.

## Dependencies and licenses

The source code is MIT-licensed (see [LICENSE](LICENSE)). The dependencies keep their own licenses. According to `cargo metadata` the Rust crates in the Windows build are under permissive licenses: mostly MIT and/or Apache-2.0, plus BSD-3-Clause, ISC, Zlib, Unicode-3.0, CDLA-Permissive-2.0 (webpki-roots) and five MPL-2.0 crates (`cssparser`, `cssparser-macros`, `selectors`, `dtoa-short`, `option-ext`, pulled in by Tauri); no GPL or LGPL crate was found. The interface uses Svelte and `@tauri-apps/api` (MIT, Apache-2.0 or MIT). The build tooling includes `lightningcss` (MPL-2.0), which is not part of the shipped app. The Microsoft WebView2 runtime is a separate redistributable under Microsoft's own terms. This is an overview, not a legal audit: check `Cargo.lock` and `package-lock.json` for the full list before you redistribute binaries.

## License

[MIT](LICENSE) © 2026 Mustafa Açık. The official site is https://macik.com.tr.
