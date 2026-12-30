# Stutter Watchdog

A small Windows app that sits in the tray and works out why Flight Simulator 2024 stutters. It also keeps a list of everything you've changed, so you don't have to.

**[Getting started, with a demo you can try](https://andrewf13.github.io/msfs-stutter-watchdog/)**

![A flight, with its cause and every stutter marked](docs/flight.png)

*Made-up flights, drawn by the real app.*

## What it does

**After each flight, it tells you what went wrong.** The page leads with the main cause, says whether the processor or the graphics card was setting your frame rate, and suggests one thing to try. Hover over a stutter to see what the PC was doing at that moment.

It can tell these apart:

- graphics memory full
- PC memory full
- loading from the drive
- another program getting busy, by name
- device drivers
- the processor slowing itself down
- the graphics card
- the sim overloading the processor
- frames waiting for the screen

**It remembers your changes.** It notices these by itself:

- Flight Simulator's graphics settings
- add-ons in the Community folder
- Windows updates, Game Mode, power plan, GPU scheduling, screens and refresh rates
- graphics driver versions, and AMD Adrenalin's main settings
- BIOS version and memory speed
- programs you install, and programs that start with Windows

For anything it can't see, type a note. If a setting keeps changing by itself, press **Ignore** beside it.

**It says whether a change helped.** Each change shows the stutter rate before and after, in the same aircraft where it can. It needs 20 minutes of flying on each side first, and says "No clear difference" when the gap could be luck. If several things changed at once, it tells you it can't say which one did it.

![The list of changes, each marked better, worse or no clear difference](docs/changes.png)

## Install

1. Download and run [`stutter-watchdog-setup.exe`](https://github.com/andrewf13/msfs-stutter-watchdog/releases/latest/download/stutter-watchdog-setup.exe). Windows may warn that it doesn't know the publisher: choose **More info**, then **Run anyway**.
2. Press **Allow frame timing** and accept the Windows prompt.
3. Sign out of Windows and back in, once.
4. Fly.

It starts with Windows. You can turn that off on the Settings page.

The permission adds your account to a Windows group called Performance Log Users. It means the app never has to run as administrator. To undo it, open Terminal as administrator and run `net localgroup "Performance Log Users" your-name /delete`.

## Good to know

- It only reads settings. It never changes one.
- Everything stays on your PC, in a folder you can open from the Settings page.
- Adrenalin settings for a single game can't be read, so note those yourself. For NVIDIA it can only tell you that something changed, not what.
- The cause is its best reading of what the PC was doing in that second. Treat it as a strong hint, not proof.
