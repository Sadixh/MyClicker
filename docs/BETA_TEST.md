# Supervised beta test: MyClicker 0.2.0

For whoever runs the test. Plan about 45 minutes with each tester, then a week in which they use MyClicker on their own. Everything here was written before any real person tried 0.2.0, so the point is to find out what the automated tests can't tell: whether people understand it, and whether it stops when they want it to on PCs other than one laptop with one display.

## Before the session

1. Take the files from the *CI* workflow (Actions, *CI*, latest run on `quality-0.2`, artifact `myclicker-windows-x64`). Don't use files whose name contains `-dev`: they lack two protections. Give every tester the same files, and keep a copy: GitHub deletes them after 14 days.
2. Check them against `SHA256SUMS.txt`:

   ```powershell
   Get-FileHash .\MyClicker-0.2.0-windows-x64-setup.exe
   ```

3. Save all open work and close everything except an empty Paint or Notepad window. An auto clicker clicks whatever is under the pointer.
4. Tell the tester that:
   - this is a test version, the program is being tested and not them, and they can stop at any time;
   - <kbd>Esc</kbd> stops the clicking at once. Let them try it before task 2. If that ever fails, <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Del</kbd> should also stop it, because Windows blocks clicks on that screen;
   - Windows may warn about an unknown publisher, because the files aren't signed. Leave SmartScreen and the antivirus on. If either blocks MyClicker, note what it said and use another PC.
5. If they already use MyClicker, copy `%APPDATA%\MyClicker` somewhere safe first.

**Stop the session and report it** if a click arrives after MyClicker says it has stopped, if clicking starts when nobody asked for it, if <kbd>Esc</kbd> fails even once, if a mouse button stays down, or if profiles disappear. Nobody else should test that version until it's explained. Going back to 0.1.0 is described in the [user guide](USER_GUIDE.md#going-back-to-an-older-version).

Only test where automated clicking is allowed: not in online games, exams, adverts or other people's systems.

## Part 1: watch, don't help (20 minutes)

Read each task out, then stay quiet. Ask "What are you looking for?" if they go silent. Give a hint only after a minute without progress, and note that you did.

| | Task | Alone / hint / no | Seconds | What they said or tried |
|---|---|---|---|---|
| 1 | Install MyClicker and start it. What do you think it does? | | | |
| 2 | Make it click five times a second in Paint, then stop it | | | |
| 3 | Make it click exactly 20 times and stop by itself | | | |
| 4 | Make it click one spot while you move the mouse elsewhere | | | |
| 5 | Start it again. Pretend it's going wrong: stop it as fast as you can | | | |
| 6 | Make it click only while you hold a key | | | |
| 7 | Save these settings under the name "Test", then go back to the first profile | | | |
| 8 | Put all settings back to how they were at the start | | | |
| 9 | Close MyClicker completely | | | |

For tasks 2 and 5, write down which way of stopping they chose first. Then ask, without suggesting answers: How did you know whether it was clicking? Was there a moment you felt you weren't in control?

## Part 2: manual checklist (20 minutes)

These are the checks that matter most and need a real person or other hardware. **None has been verified by hand for 0.2.0.** Do the ones the PC allows. Mark the rest "not possible", not "passed". The full list is in [TESTING.md](TESTING.md#manual-checklist).

| | Check | Expected | Result |
|---|---|---|---|
| | **Stopping** | | |
| 1 | <kbd>F6</kbd> and <kbd>Esc</kbd> with the window in front, minimised and hidden next to the clock | Stops every time | |
| 2 | *Hold to click* on: hold <kbd>F6</kbd>, let go. Repeat 20 times | Never clicks after you let go | |
| 3 | The same with an administrator window in front (for example Task Manager run as administrator) | May stop early, never runs on | |
| 4 | <kbd>Win</kbd>+<kbd>L</kbd> while clicking, then unlock | Stopped, and the window says why | |
| 5 | Put the PC to sleep while clicking, then wake it | Stopped | |
| 6 | Close the window, and quit from the notification-area menu, while clicking | Stops; no button stays down | |
| | **Clicking** | | |
| 7 | 20 clicks at 100 ms into Paint | 20 dots; the counter says 20 | |
| 8 | 30 minutes at 10 per second with a fixed point in Paint, while the PC is otherwise idle | Steady; memory in Task Manager doesn't grow | |
| | **Displays** | | |
| 9 | Two displays with different scaling: a fixed point on each | Lands on the picked spot on both | |
| 10 | A fixed point on a display you then unplug | Stops, with a reason | |
| 11 | Drag the window between the displays | Sharp, right size | |
| | **Windows** | | |
| 12 | *Start with Windows* on, restart the PC | Next to the clock and **not** clicking | |
| 13 | Shortcut already used by another program | A notice says so; another key can be chosen | |
| 14 | Install over 0.1.0 | Profiles and settings are kept | |
| 15 | Uninstall, once keeping and once deleting the settings | Does what was chosen | |
| 16 | Any of this on Windows 10, version 1809 or later | The same as on Windows 11 | |
| | **Accessibility** | | |
| 17 | Narrator (<kbd>Win</kbd>+<kbd>Ctrl</kbd>+<kbd>Enter</kbd>): move through the window, start, stop | Controls have sensible names; start and stop are announced | |
| 18 | A high-contrast theme (<kbd>Left Alt</kbd>+<kbd>Left Shift</kbd>+<kbd>Print Screen</kbd>) | Everything readable; the focus is visible | |
| 19 | Keyboard only | Every control can be reached and used | |

## Part 3: a week of normal use

Leave MyClicker installed. Ask for one short message when something annoys them, and for the [feedback form](BETA_FEEDBACK.md) after a week. People with a GitHub account can use the *Tester feedback* issue form instead.

## When is it good enough?

Suggested bar for opening the beta to everyone, with at least five testers on at least three different PCs:

- nobody hit a reason to stop the session. One unexplained click after stopping is enough to hold the release;
- everyone did tasks 1, 2 and 5 without help;
- checks 1, 2, 4, 5, 6, 7, 12 and 14 passed on every PC;
- checks 3, 9, 16, 17 and 18 were each done at least once, and any failure is fixed or listed under known issues.

Five people show the big obstacles. They don't prove that most people will like it.

## Record per tester

| Tester | Windows version | Displays and scaling | File used | Tasks done alone | Checks failed | Still used after a week |
|---|---|---|---|---|---|---|
| 1 | | | | | | |
| 2 | | | | | | |
| 3 | | | | | | |
| 4 | | | | | | |
| 5 | | | | | | |
