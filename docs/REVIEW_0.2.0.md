# Review of MyClicker 0.2.0

1 January 2027. Written after the work on 0.2.0 by the same AI assistant (Claude) that did the work, so it isn't an independent review. Everything was checked on one Windows 11 laptop (i5-9300H, 16 GB RAM, one 1080p display at 100%) with a local GNU build. The MSVC build from GitHub Actions, the one to publish, was then started and measured on the same laptop, and tested with real clicks and key presses on GitHub's machine.

## Verdict: conditional go for a public beta

It is ready for supervised sessions now ([BETA_TEST.md](BETA_TEST.md)). CI passes, including an installer test that upgrades from a running 0.1.0, and so does every ClickLab scenario with real input.

Conditions before publishing:

1. Someone tries *Hold to click* by hand, including with an administrator window in front. Do this before the first session with a tester.
2. At least three people complete a supervised session, one of them on Windows 10 and one with scaling above 100%, without anything from the plan's "stop the session" list.
3. The release workflow passes and the files come from it. It runs only for a version tag, so it hasn't run for 0.2.0. The local `-dev` files lack two protections of the release build and must not be published.

Not ready for a stable label. Several displays, scaling above 100%, Windows 10, a real sleep or lock while clicking and a real screen-reader session are all untested, the files are unsigned, and nobody outside the project is known to have used it for a week.

## What the audit found

P0 is critical, P1 important, P2 useful, P3 cosmetic. The 0.1.0 code was already in good shape: no P0 or P1 problems turned up.

| | Finding | Outcome |
|---|---|---|
| P2 | No way to click only while a key is held, which many auto clickers offer | Added, off by default |
| P2 | Icon-only buttons had names for screen readers but nothing for sighted users | Names appear on hover and keyboard focus |
| P2 | No way to restore default settings without losing profiles or deleting a file | *Reset settings* added, with confirmation |
| P2 | No help inside the app, and no user guide | Short Help section and [USER_GUIDE.md](USER_GUIDE.md) added |
| P2 | The CPU measurement was too coarse to compare two versions | `clicklab active` counts CPU cycles |
| P3 | Startup is above 100 ms in about one launch in ten | Open, unchanged from 0.1.0. Median 84 ms from a hard disk |
| P3 | Idle memory is close to its 15 MB target | Open. 13.1 to 14.7 MB in 24 launches |

Left out on purpose: randomised intervals (their main use is hiding automation) and recorded click sequences.

## Before and after

The measurements are in [BENCHMARKS.md](BENCHMARKS.md#020-against-010-1-january-2027). In short: startup, idle memory and CPU work while clicking are unchanged, and the published executable grew by 18 KB.

| Target | 0.2.0 | |
|---|---|---|
| Idle memory under 15 MB | 13.1 to 14.7 MB private | Met, narrowly |
| Active memory under 20 MB | 14.6 to 15.6 MB private | Met |
| Startup under 100 ms | median 84 ms, P95 112 ms in 60 launches from a hard disk, the same as 0.1.0. One launch after a pause took 619 ms | Met at the median only |
| Stop P99 under 3 ms | emergency key 1.96 ms, key release 2.18 ms (30 trials each) | Met |
| Executable under 10 MB | 1.64 MB (published build) | Met |
| No idle CPU | 0.000% | Met |
| No clicks after stopping | none in any run | Met |
| Long sessions | 10 minutes at 100 per second with a recording sink: 60,006 of 60,006 clicks, 0.5 ms drift, no memory growth. The same on GitHub's machine: 60,005 of 60,005, 0.3 ms | Met |

Tests: 137 pass, plus 3 that press real keys, run separately (129 and 2 in 0.1.0). None were removed or weakened.

## Simulated users

These are walkthroughs by the reviewer, using scripts that read the window as a screen reader would, screenshots and the source. **No real people were involved**, so they can find obstacles but can't show that people like the app. Use the *Tester feedback* issue form for that.

| User | What works | What gets in the way |
|---|---|---|
| Complete beginner | The first screen says what F6 and Esc do, and the defaults work | "CPS", "Precise timing" and "Press duration" mean little without the guide |
| Casual user | Interval, button and Start are all on one screen | Has to find *Hold to click* in Settings |
| Power user | Profiles, import and export, 1 ms intervals, hold mode | No sequences or several points |
| Low-end PC | 14 MB, no idle CPU, small download | Slower disks lengthen startup; not tested on weak hardware |
| Keyboard only | Every control is reachable; Enter starts; focus is visible | Tab order is long with Advanced open |
| Non-technical | Refused shortcuts are explained in plain words | SmartScreen's warning about an unknown publisher |
| Accessibility needs | Names, roles and states are exposed; high contrast is supported; contrast is tested | Real speech and high contrast were not tried for this version |

## Scores

| Area | Score | Why points were taken off |
|---|---:|---|
| Performance | 90 | Startup close to the target, idle memory within 1 MB of it |
| Reliability | 85 | Sleep and lock only simulated, one test machine, no field use |
| Design | 82 | Clear and consistent, but plain. Text fields lack undo |
| Ease of use | 85 | Some technical terms; hold mode is tucked away |
| Functionality | 72 | One click pattern at a time |
| Accessibility | 72 | Not tried with real screen-reader speech |
| Security and privacy | 87 | Unsigned. No network code, no hooks, no administrator rights |
| Code quality | 85 | Hand-written interface code that one person has to maintain |
| Testing quality | 87 | Strong on the engine, but one display and one Windows version |
| Release readiness | 72 | Unsigned; the installer has only run on GitHub's machines; no outside testers yet |
| Competitive potential | 55 | A crowded field of free tools that most people find good enough |

## Straight answers

**Is it useful?** Yes, for a narrow job, and it does that job carefully.

**Why choose it over others?** For the stopping behaviour, the absence of ads and network code, and accurate timing. Those matter to careful users. Many people will simply take the first search result.

**Would it still be used after a week?** By people with a recurring need. Most auto clickers are opened for one task and forgotten.

**Biggest weaknesses:** unsigned files, no sequences, and testing on a single machine.

**What to remove?** The `--hardware` drawing option. It's untested on the release build and adds a second path to maintain.

**What would improve it most?** Code signing, then a few weeks of feedback from real testers. Several click points in order would be the next feature worth weighing up.
