# MyClicker user guide

## Your first run

1. Leave the interval at 100 ms, or type your own.
2. Put the pointer where you want the clicks.
3. Press <kbd>F6</kbd>. Press it again to stop.

<kbd>Esc</kbd> also stops clicking at once, whichever window is in front. If you remember one key, make it that one.

Everything saves by itself. The large text at the top always tells you what will happen when you press Start, or what is happening now.

## Settings on the main screen

| Setting | What it does |
|---|---|
| Click interval | Time between clicks, in milliseconds to hours, or a rate in clicks per second (CPS). From 1 ms to 24 hours. |
| Mouse button, click type | Left, right or middle; single or double. |
| Repeat | Until you stop it, a number of times, or for a length of time. |
| Click location | Wherever the pointer is, or one fixed point. Choose *Pick* and click the point on screen; the arrow keys move it by a pixel, with <kbd>Shift</kbd> by ten. |
| Advanced: Start delay | Waits before the first click, up to 10 minutes. |
| Advanced: Press duration | How long the button stays down for each click, up to 10 seconds. |
| Advanced: Precise timing | Lands clicks within a fraction of a millisecond, for a little more CPU. |

## Hold to click

With *Settings › Hold to click* on, MyClicker clicks for as long as you hold <kbd>F6</kbd> and stops when you let go. Repeat limits and the start delay still apply, and the Start button works as before.

It needs a function key on its own (<kbd>F1</kbd> to <kbd>F11</kbd>, or <kbd>F13</kbd> to <kbd>F24</kbd>). A held <kbd>Ctrl</kbd>, <kbd>Alt</kbd> or <kbd>Shift</kbd> would turn every click into a modified click. If you change the shortcut to one that can't be held, the option switches itself off and says so.

While you hold the key, MyClicker checks it a thousand times a second to notice the release. Apart from that it only checks whether <kbd>Ctrl</kbd>, <kbd>Alt</kbd>, <kbd>Shift</kbd> and the Windows key are up before the first click.

## Profiles

The button at the top right holds your profiles. Each one remembers its own interval, button, repeat, location and advanced settings. You can add, duplicate, rename, delete, reset, import and export them. Shortcuts, theme and window options are shared by all profiles.

## Keyboard shortcuts

These work from anywhere:

| Keys | Action |
|---|---|
| <kbd>F6</kbd> | Start and stop, or click while held. Can be changed or removed. |
| <kbd>Esc</kbd> | Emergency stop. Active only while clicking. Can be changed, never removed. |

Inside the window:

| Keys | Action |
|---|---|
| <kbd>Tab</kbd>, <kbd>Shift</kbd>+<kbd>Tab</kbd> | Next or previous control. Resting on an icon button shows its name. |
| <kbd>Space</kbd>, <kbd>Enter</kbd> | Press the button or switch. <kbd>Enter</kbd> in a number field starts clicking. |
| Arrow keys | Change the choice in a row of options, or step a number up and down. |
| <kbd>Esc</kbd> | Close the menu, cancel, or leave Settings. |

## Troubleshooting

**Nothing happens when I press F6.** If another program owns the shortcut, MyClicker shows a notice in its window, and *Settings › Shortcuts* says which one failed. Choose another key there. Laptops often need <kbd>Fn</kbd>+<kbd>F6</kbd>.

**The counter goes up but a program ignores the clicks.** That program probably runs as administrator. Windows blocks input from normal programs into such windows, and doesn't tell MyClicker. This is a protection, and MyClicker doesn't work around it.

**With Hold to click, clicking stops while I'm still holding the key.** The same protection can hide the key's state while an administrator window is in front. MyClicker then treats the key as released. Remapping tools that send a key as a quick tap also have this effect.

**It says "Didn't start".** <kbd>Ctrl</kbd>, <kbd>Alt</kbd>, <kbd>Shift</kbd> or the Windows key stayed down. Release it and start again.

**It stopped by itself.** Clicking stops when you lock the PC, switch user or put it to sleep, and when displays change while a fixed point is set. The status panel gives the reason.

**Clicks land in the wrong place.** Pick the point again after changing resolution, scaling or the arrangement of your displays.

**My settings are gone.** If the settings file was damaged, MyClicker started with defaults and kept the old file as `settings.invalid-<date>.json` in the same folder (*Settings › Open folder*). If the file couldn't be read, for example because another program had it open, MyClicker leaves it alone and saves nothing until you restart it.

**I want to start over.** *Settings › Reset settings* restores the theme, shortcuts and window options and keeps your profiles. To reset a profile, use *Reset to defaults* in the profile menu.

For anything else, choose *Settings › Copy diagnostics* and paste the text into an issue. It contains your Windows version, displays, settings folder and the timing of the last run.

## Known issues

- The files are not code-signed, so SmartScreen may warn about an unknown publisher. Compare the SHA-256 checksum before running them.
- Tested on Windows 11 with one display at 100% scaling. Windows 10, mixed scaling, several displays and real screen-reader speech are implemented but not tested by hand. [RELEASE_READINESS.md](RELEASE_READINESS.md#not-verified) has the full list.
- Clicks can't reach administrator windows, User Account Control prompts or the lock screen.
- English only.

## Privacy

MyClicker has no networking code, accounts or telemetry. Settings stay in `%APPDATA%\MyClicker`, or next to the program in portable mode. It installs no keyboard hook and doesn't record what you type.

## Going back to an older version

Close MyClicker, copy `settings.json` somewhere safe, then run the older installer or replace the portable files. Version 0.1.0 reads the settings of 0.2.0 and ignores *Hold to click*, so your profiles carry over.

To remove MyClicker, use *Settings › Apps › Installed apps* in Windows. It asks whether to delete your settings too. For the portable version, delete the folder.
