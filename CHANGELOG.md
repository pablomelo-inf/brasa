# Changelog

## Unreleased

### Added

- brasa: **Loose terminal** (the button next to "+ New", or `t`): your shell in the window, without tmux. It is listed with the sessions but is not one: it is not saved, `tm ls` does not show it, and it ends when the window closes (which asks first if a program is running in it). It has no history to scroll or search yet.

### Changed

- brasa: **Browse…** in the new-session dialog opens the system's folder dialog (the desktop portal, the same window other programs use). The window's own list of folders is only used where the desktop has no such dialog. On X11 the dialog stays on top of the window. While it is open, **Create** waits for it.

## 3.5.2

### Fixed

- A full disk no longer loses the saved sessions: tmux-resurrect wrote an empty (or cut off) save and made it the last one anyway, so a restore brought nothing back. The save hook now keeps the last good save and says so in the tmux status line. It does not cover the text that was on the screen of each pane (`pane_contents.tar.gz`), which resurrect still overwrites: sessions, windows and folders come back, that text may not.
- `tm doctor` warns when the disk of the saves has under 1 GB or 5% free, and fails on a last save that is empty or cut off, with the command that goes back to the newest good one.
- brasa: a session you open in the window stays "in use" when you open another one, until you detach it (the button, or `Ctrl+b d`) or close the window. The window had a single tmux client that moved from session to session, and left it out of the count, so everything showed as free. The window now keeps one client per opened session and hears their bells itself (tmux keeps no bell flag for a session that has a client).

## 3.5.1

### Fixed

- Installed from the package, the save hook now runs: `tmux.conf` called only `~/.local/bin/tm`, which that installation does not have, so a restored claude pane did not resume its own conversation and the "last save" time was not renewed. A tmux server that is already running keeps the old line: reload the configuration (`Ctrl+b r`) or restart tmux after upgrading.
- `tm doctor` warns when Brasa is installed both by the package and by hand: the copy in `~/.local/bin` wins and `apt upgrade` seems to do nothing.

## 3.5.0

### Added

- brasa: the new-session dialog has a **Browse…** button next to the folder: it opens the folders one at a time (a click goes in, Up goes back, Home goes to the home folder) and **Use this folder** writes the path in the field, so nobody has to remember or type it. It lists only folders, leaves out the ones that start with a dot, and needs nothing but the window itself.

### Changed

- brasa: the name is written Brasa, with a capital, wherever it is shown to the person: the window title and header, the assistant, the About box, the menu entry (`Name=` of the desktop file) and the notifications. The command, the package, the icon, the window class and the folders stay `brasa`.

- brasa: a session that waits for you shows a round badge in the list instead of a word in small orange text (which got lost on the selected row and was cut off in a narrow window): a question mark when it asks, a bell, a tick when it finished, three dots when it went quiet. The word is the badge's name for screen readers and shows when the pointer rests on it. The number of windows is no longer on each row (the details on the right still say it).

## 3.4.2

- Fix: "last save" in the window (and the date of the save `tm` reports) now says when a save last ran. tmux-resurrect drops a save equal to the previous one and leaves `last` alone, so after saving unchanged sessions it kept saying "3 h ago"; the save hook now renews the date of the file `last` points to. Update `~/.local/bin/tm` (`tm update` or reinstall) for the tmux hook to pick it up.

## 3.4.1

- Release: the APT signing subkey's end is checked on every release: it stops if the subkey has expired and warns (`::warning::`) when fewer than 90 days are left, because the key users hold stops verifying that day and a renewed one only reaches them with a release. `docs/apt-key.md` explains how to renew and how to replace the subkey, and why the new key has to be published before the old one is dropped.

- Release: one workflow does the whole release. Run it from Actions on `main` (the version menu starts on `auto`: an Unreleased item that starts with `BREAKING` is a major, an `### Added` section a minor, anything else a patch): it checks that CI passed on `main`, bumps the versions and the changelog, builds and tests x86_64 and aarch64, signs the APT repository after your approval, and then publishes the release, puts the release commit and the pin of the window on `main`, keeps the repository on the `apt` branch and publishes the site from `main`. It replaces the tag-triggered release, `make release-prep`, `make release-tag`, the separate pin PR and the site job called from the tag (after 3.3.2 and 3.4.0 that deploy finished green and the page kept the old repository). A dry run builds and tests without publishing. Only a GitHub App of this repository bypasses the ruleset of `main` (its key is a secret of the `apt-release` environment, so only the approved job can push there), and the ruleset of the `v*` tags no longer forbids creating them (nothing starts from a tag any more), only changing and deleting them.

## 3.4.0

- brasa: the counts in the top bar ("12 in use", "8 free", "5 need attention") are buttons: a click lists only the sessions in that state, together with the text filter, and a second click on the same count lists them all again. When nothing waits any more the list goes back to all.

## 3.3.2

- The README and the landing page (PT, EN, ES) explain how to install from the APT repository, with the key's fingerprint to check; the address and the fingerprint are read from `packaging/apt/`, where the package takes them too, and tests check that the pages show the key that is in the package. The release also publishes `brasa.sources` next to the key.

## 3.3.1

- brasa tests: three tests waited for the text "200" after typing `seq 1 200`, which the shell already echoes with the command, so on a slow runner they went on before anything was printed (`the_history_comes_from_tmux` failed once on the v3.3.1 tag run, which stopped that release); they now wait for the line `200`.

- README: the opening paragraph names the window, and the site's address is there in its three languages (a test keeps it in step with the address the site is built for).
- Release: the check that installs brasa from the new APT repository before it is published kept no distribution sources, so the package's dependencies (tmux, libc6) could not be found, and it stopped on the sources file's conffile question; it now keeps the distribution's sources and answers that question, and the tests use packages that depend on tmux and cover a sources file identical to the package's (what the README has users create). 3.3.0 was published without the repository because of this.

## 3.3.0

- The release workflow publishes the APT repository: after the release, a job that you approve (the `apt-release` environment, which holds the signing subkey; the key that can certify or revoke stays offline) builds and signs it with `packaging/apt-release.sh`, refuses it unless the key shipped in the package verifies it and `apt` installs brasa from it in clean Ubuntu 22.04 and 24.04, keeps it on the `apt` branch (one commit, so the binaries do not pile up) and calls the site workflow, which serves it at `/apt/`. The site workflow now always builds from `main`.
- The `.deb` can carry brasa's APT repository: `packaging/apt-stage.sh` puts the repository's public key in `/usr/share/keyrings` and `/etc/apt/sources.list.d/brasa.sources` (a conffile, so a change or a deletion by the user is kept and purge removes it) in the package, with the key trusted for this repository only (`Signed-By`). It refuses a keyring that holds a secret key or more than one key, and adds nothing when there is no key file in `packaging/apt/`, so a package never carries a key nobody chose. No key is in the tree yet.
- `packaging/apt.sh` builds the signed APT repository of the releases (`dists/stable` with `InRelease` and `Release.gpg`, a `pool` with the 3 newest versions per architecture, the public key) with `apt-ftparchive` and `gpg` only, and `make apt-test` checks it with a throwaway key: layout, signatures, and `apt update`, `install`, `upgrade` and `remove` in clean Ubuntu 22.04 and 24.04, plus the refusal of a tampered index and of a key that did not sign it. Nothing is published yet: the signing key and the release workflow come next.
- Landing page: the window in the page is now a real picture of it, in each language (taken by `make site-shots` on a virtual display with made-up sessions), the pages carry a preview image (`og:image`, Twitter large card) and a `screenshot` in the structured data, and the text lists what 3.2.0 adds to the terminal. The test refuses any PNG with metadata chunks.
- brasa: the terminal answers the color questions of programs (OSC 4, 10, 11: vim, bat and others pick a light or dark theme from the background, and tmux asks for them) with the window's own colors, and honors a program that changes a color of the palette, the foreground or the background. The search in the window was already marked on screen by tmux; a test now keeps it that way.

## 3.2.0

- brasa: the bell of a program (`printf '\a'`, a finished build) flashes the terminal's screen briefly (no sound), and an input method (IBus, Fcitx: Chinese, Japanese, Korean, dead keys) works in the terminal: what it is composing is shown at the cursor, its candidate window opens there, and the committed text is typed.
- brasa: the terminal tells the program when the window gains or loses focus (`CSI I` / `CSI O`) if it asked for it (vim, tmux with `focus-events on`), and the window counts as unfocused while the desktop's focus is elsewhere; the cursor draws the shape the program asks for (block, bar, underline, outline).
- brasa: the terminal font is picked in View > Terminal font, from the monospace fonts the system lists (`fc-list`; plain `.ttf`/`.otf` files only), applied at once and kept in `~/.config/brasa/font`; Default goes back to the built-in. When a Nerd Font or a Symbols font is installed it is used for the prompt icons and powerline glyphs. Without `fc-list` the menu entry is not shown.
- brasa: the terminal keeps the combining marks and the joiners of a cell: accents written as letter plus mark ("é" as e and an accent), emoji sequences (a family, a skin tone) and variation selectors no longer lose their second half. A wide character or one with marks is drawn alone at its column, so a glyph that is not exactly as wide as its cells cannot push the rest of the line. The window now carries egui's monochrome emoji fonts (a heart, a family, a check mark were empty boxes before); with Noto Color Emoji on the machine (the `fonts-noto-color-emoji` package, which the `.deb` recommends and Ubuntu desktops have) they are the colored ones, found at run time and without it the black-and-white ones stay; a family is drawn as its people side by side (the font cannot join them), with the invisible joiners left out of the drawing but kept when you copy.
- brasa: Alt+drag in the terminal selects a block of columns (a rectangle) instead of whole lines.
- brasa: three clicks in the terminal select the whole line (two still pick a word), and the middle button pastes the clipboard (the window has the clipboard, not X's primary selection).
- Landing page (`site/`): three static pages, Portuguese at the root, English in `en/` and Spanish in `es/`, built by `make site` from one template and `site/texts.json`, with the SEO a search engine reads (title, description, canonical, hreflang, Open Graph, `sitemap.xml`, `robots.txt`), structured data (`SoftwareApplication` and `FAQPage`) and an `llms.txt`. No scripts, no external fonts or images. `make site-test` (also in CI) checks all of it and that nothing personal ends up in the site. The `Site` workflow publishes it to GitHub Pages, only when the repository's owner runs it or merges a change to `site/`, and only what the build writes.
- brasa: zoom in the terminal: Ctrl+`+` (or `=`), Ctrl+`-` and Ctrl+`0` (back to 13) while it has focus, and Ctrl+wheel over it, from 8 to 32 points; the size is shared by every session of the window and the shortcuts do not reach the program. The window fits the screen to the new cell size.
- brasa: Ctrl+click opens a web address (`http` or `https`) shown in the terminal, in the browser (`xdg-open`); with Ctrl held the address under the pointer is underlined and the pointer becomes a hand. It finds addresses written in the text, without the punctuation around them and across a line that tmux wrapped, and the explicit hyperlinks (OSC 8) of the program's output. Only those two schemes are ever opened: the text of a terminal is not trusted. Explicit hyperlinks are handled by the window, but tmux does not pass them on to it yet, so for now it is the written addresses that open.
- brasa: the terminal draws the text styles programs ask for: bold, italic, dim, strike-through and the underlines (single, double, curly, dotted and dashed), as `ls --color`, `git diff`, `man`, compiler errors and editors use them. The built-in font has no bold, so bold is drawn with a slightly thicker stroke.
- brasa: when the program in the terminal asks for the mouse (tmux with `set -g mouse on`, vim, htop, less, fzf...), the presses, releases and drags go to it as xterm reports them (SGR), so you can click a tmux window in the status bar, switch and resize panes, and use the mouse in those programs. Holding Shift keeps the window's own selection, as in other terminals; without a program asking for the mouse nothing changes.
- brasa: a right click on a session in the list opens its menu (open in a terminal window, rename, detach, kill), the same actions as the Session menu, which now shares the code; the click also selects the row, and the action is on that row. And a file dragged onto the terminal types its path, as a terminal does (a screenshot dragged into Claude is attached): a path with spaces or anything a shell reads is put in single quotes, so no file name can run a command, and it is sent as a paste (marked when the program asks).
- brasa: the terminal sends the modified keys the way xterm does, so Ctrl+arrows, Shift+arrows, Alt+arrows, Ctrl+Home/End, Ctrl+Delete, Shift+F-keys and the like reach tmux, bash, vim and readline (word jumps, selections, window moves) instead of plain arrows; Ctrl with `[ \\ ] ^ _ / @` and Ctrl+Backspace now work, and Alt+Backspace deletes a word.
- Tests and demo scripts end their own throwaway tmux server only through its socket (`tmux -S`), never with a bare `tmux kill-server`: `TMUX_TMPDIR` alone does not isolate it, an inherited `$TMUX` wins and the kill would reach the real server and all its sessions. `make lint` now refuses a `kill-server` without `-S` or `-L` in the test, demo and packaging scripts; `ui/try-assistant.sh` also clears `$TMUX` for itself.
- The terminal in the brasa window shows a scroll bar on its right edge when the session has history above the screen: the thumb is as long as the screen is of the whole text, sits at the bottom on the live screen and moves up as the wheel scrolls tmux's history. It asks tmux where the screen is (twice a second, and soon after the wheel), so it follows copy mode and the search too. Like the one in VS Code, it is a wider bar that lights up under the pointer: drag the thumb, or click the track to jump there; the wheel works over it too, and the text no longer runs under it.
- brasa tells which sessions wait for you. A session that printed and then went quiet for 10 seconds, rang the bell, ended the program that was running in it, or shows a question at the end of its screen (`[Y/n]`, `(y/n)`, `[sudo] password`, "Do you want to...") gets an ember edge and a word saying why (quiet, bell, finished, asking), goes to the top of the list (the most urgent first, then the one waiting longest), and is counted in the header and in the window title, `(2) brasa`. It stops waiting when you select it (the one on screen in the focused window never waits), or when it prints again by itself. Sessions that were already quiet when the window opened are not flagged, only what shows activity while it is open. When the window is behind another one the desktop gets a notification (`notify-send`, or the desktop's D-Bus service through `gdbus`), once per wait, grouped when several come together; it is on by default and File → Notifications turns it off (kept in `~/.config/brasa/notifications`). The list does not move while the mouse is over it. `~/.config/brasa/attention` can set `quiet=SECONDS` and add `ask=TEXT` lines to the questions it looks for. The `.deb` recommends `libnotify-bin`. Nothing changes for those who only use the terminal.

## 3.1.1

- Two saves in the same second no longer leave `last` pointing to nothing. resurrect names a save by the second, compares a second save in that second with itself, finds it "unchanged" and deletes it, so the next boot restored nothing (and the window said "no save yet"). `tm save` now waits out the second of the previous save, and the boot service stops through `tm save` instead of calling resurrect directly (the unit changes: `tm update`, or `tm boot`, installs it). Covered by a test that saves back to back.
- Tests no longer see the real `~/.tmux/plugins` when run inside a tmux (`TMUX_PLUGIN_MANAGER_PATH` leaked in), and the `~/.tmux.local.conf` test, which failed about 1 run in 300, has its own tmux socket.

## 3.1.0

- The release also ships a `.deb` for amd64 and arm64 (`make deb`, tested by `make deb-test`). It holds everything: `brasa` and `tm` in `/usr/bin`, the config, the completions, the menu entry, man pages, and the three plugins on their pinned commits, so `tm setup` downloads nothing. It depends only on `tmux (>= 3.2)` (git is recommended, for TPM's own use): the plugins come as plain folders with a `.brasa-commit` file, so `tm plugins` copies them, checks them and never runs git. `tm update` points to APT. CI builds it and installs it in clean Ubuntu 22.04 and 24.04 containers (setup, plugins from the package, a save, removal), and it passes `lintian --pedantic`.

- brasa has a menu bar (File, Edit, Session, View, Help) with the same actions as the buttons and keys, their keys shown beside them, plus Copy and Paste for the terminal and an About box. The logo of the icon (a prompt and an ember) now sits in the header and in the assistant, in place of a plain dot.
- `ui/try-assistant.sh` opens the window as on a machine not set up yet, in a throwaway HOME and tmux server, to see the setup assistant without touching your own.

- `tm` from a package (`/usr/share/brasa`, marked by a `package-mode` file): `tm plugins` copies TPM, resurrect and continuum from the package's own folders at the same audited commits, with no network and no git; `tm update` says updates come through APT; `tm link` and `tm ui-install` have nothing to do (tm, its completions and brasa come with the package); `tm doctor` does not ask for `~/.local/bin/tm`. Nothing changes when `tm` runs from a clone.

- The screen on the right of the brasa window is now a real terminal: `tmux attach` to the selected session (one client that follows the selection), with colors, the cursor, the mouse wheel and the keyboard once clicked (`Ctrl+b` included). The window's own client does not count as "in use". The search uses tmux's copy mode, over the whole history. Copy and paste as in VS Code's terminal: drag selects (double click: a word), Ctrl+C copies a selection and interrupts without one, Ctrl+Shift+C copies, Ctrl+V, Ctrl+Shift+V and Shift+Insert paste (marked as a paste, so it cannot run hidden commands); copies made inside tmux reach the clipboard (OSC 52). The window now has clipboard access at all (it was built without it). Built on alacritty_terminal; the binary still links only the C library.
- A setup assistant opens on a machine not set up yet: language, what to set up, then `tm conf`, `tm plugins`, `tm link` and `tm boot`, with each step's progress and "Try again". `tm _configured` tells the window whether setup ran.

## 3.0.1

- `tm ui-install` (and so `tm setup` and `tm update`) now downloads the brasa window from the v3.0.0 release: its version and SHA256 for x86_64 and aarch64 are pinned in `bin/tm`. It also replaces the 2.2 terminal screen (brasa-ui) and adds brasa to the applications menu.

## 3.0.0

- `tm ui` now opens **brasa, a window** instead of the terminal screen of 2.2: the sessions with state, folder and a filter, a live preview of the selected one, and a button (and a key) for each action: open in a terminal, new, rename, detach, kill (asks first), save. It speaks Portuguese, English and Spanish, asks on the first run, and keeps the choice in `~/.config/brasa/language`.
- `tm ui-install` downloads the window (`brasa-ARCH-linux`, SHA256 pinned), adds it to the applications menu with its icon and removes the old terminal screen (`brasa-ui`). The window is self-contained (egui): one file linking only the C library, nothing else to install. Over SSH, `tm ui` explains that it needs a desktop.
- Security: no web view and no network; every action runs `tm` with the name as one argument, never through a shell. The release build is refused if it links anything beyond the C library or needs a glibc newer than Ubuntu 22.04's.
- Tests: the window's logic and its interface (driven through egui_kittest with a fake tm: buttons, keys, dialogs, language), and the real window opened headless (Xvfb) against a throwaway tmux, in CI and before each release.
- The pins are empty until the 3.0.0 release is published and pinned.

## 2.2.1

- `tm ui-install` (and so `tm setup`) now downloads brasa-ui from the v2.2.0 release: its version and SHA256 for x86_64 and aarch64 are pinned in `bin/tm`.
- Tests: two races in the save/restore tests fixed (a wait that passed too early, two saves in the same second).

## 2.2.0

- License: Apache 2.0 (was MIT), with a `NOTICE` file. Versions up to 2.1 stay available under MIT.
- The repository is now `pablomelo-inf/brasa` (was `tmux-guia`). An old clone needs its remote changed once (see README, Setup); `tm ui-install` downloads from the new address.
- New: `tm ui`, a screen to manage sessions (brasa-ui, preview). The sessions with their state and folder, a live preview of the selected one, and one key per action (attach, new, rename, detach, kill with confirmation, open in a tab, save, filter). Written in Rust (ratatui) in `ui/`; every action runs through `tm`, so the commands keep being the single source of truth. `tm doctor` reports it. Nothing changes for those who use only the commands.
- New: `tm ui-install` downloads brasa-ui from the GitHub releases: a static binary (musl) for x86_64 or aarch64 that runs on any distro. Its version and SHA256 are pinned in `bin/tm` like the plugins, and a download that does not match is refused, leaving nothing behind. `tm setup` runs it (and goes on without it when it fails), `tm update` follows a new pin, `tm uninstall` removes it. Until a release is pinned it says so; `make ui` builds brasa-ui from source, in docker.
- Release workflow: a tag `vX.Y.Z` first runs the whole CI on the tagged commit (tests, lint, audit with trivy) and stops if it fails; then it checks that the tag matches `bin/tm`, `ui/Cargo.toml` and the changelog, builds brasa-ui natively on x86_64 and aarch64 runners, checks it runs (also on Alpine, which has no glibc) and publishes it with `SHA256SUMS`. `make ui-pin VERSION=X.Y.Z` then pins that release in `bin/tm`. No third-party actions.
- New for contributors: `make hooks` enables a pre-push hook that refuses to publish personal data from the machine (home path, hostname, git email, running session names, claude.ai links) or secrets. Tested in the suite.
- Tests: `tm ui-install` against a fake local release (download, already installed, changed file refused, failed download, unknown CPU, doctor, uninstall); `tm ui` (terminal check, how it starts brasa-ui, the message when it is missing) and, when brasa-ui is built, its real screen in the throwaway tmux server. `make ui-test` runs its fmt check, clippy and unit tests; CI runs both, and `make audit` also lints `ui/Dockerfile` and scans `ui/Cargo.lock` for known vulnerabilities. Dependabot follows the Rust dependencies and the toolchain image.

## 2.1.5

- Fixed: `tm restore` with no server still failed at times (seen in CI on Ubuntu 24.04). continuum's restore script starts some time after the server, so the 2.1.4 wait could miss it and both restored at once. `tm restore` now keeps continuum out with its halt file (`~/tmux_no_auto_restore`, removed when `tm` exits; one the user made stays) and restores by itself.
- Fixed: `tm restore` run outside tmux killed the server. tmux-resurrect takes the socket from `$TMUX`; with it unset it made the sessions on another socket and then killed the starting session, the last one on the server. `tm` now passes the server's socket.

## 2.1.4

- Fixed: `tm restore` with no server at times restored nothing. tmux-continuum skips its restore when it counts another tmux process at the server start, and the `tmux` commands `tm restore` ran while waiting for it were that process. It now waits without running tmux, and restores by itself if continuum skipped.

## 2.1.3

- Fixed: a claude pane came back as a bare shell after a reboot when claude died before the shutdown save. tmux-resurrect saved its command as `[claude] <defunct>`, which the save hook did not take for claude. The hook now gives such a pane the previous save's command (with its `--resume ID`), or `claude --continue` when there is none.

## 2.1.2

- Fixed: when the tmux server died by itself (crash, OOM, `tmux kill-server`), systemd ran the boot service's stop save with no server; tmux-resurrect wrote an empty save and pointed `last` at it, so the next boot restored nothing. The save now runs only while a server is up. Run `tm boot` (or `tm update`) to install the new unit.

## 2.1.1

- Fixed: a pane with an empty title (claude leaves it so at times) came back in `~` with a bare shell after a reboot. tmux-resurrect reads its save with `IFS=tab`, bash merges runs of tabs, and the empty field shifted the rest of the line (folder saved as `1`, command lost). The save hook puts the fields back, gets the command from the pane's PID and gives the pane a title, since the restore reads the file the same way.

## 2.1.0

- Fixed: after a reboot, `claude` panes could open another session's conversation (`--continue` picks the newest one in the folder, the same for every session in it, often `~`). Each save now records `claude --resume ID` per pane (`tm _save-hook`, a tmux-resurrect hook).
- Fixed: a pane whose folder was missing at boot (disk not mounted yet) fell back to `~`, and the next save lost the real folder. The hook keeps it.
- `tm ls` shows each session's folder; `tm attach`/`create` without a DIR warn when the session would start in `~`.

## 2.0.0

- `tm` is now a script (`bin/tm`) linked into `~/.local/bin`; the Makefile only keeps dev tasks. Run `make setup` once to migrate from the alias.
- Fixed: `clean`/`open` mishandled names with spaces; targets matched by prefix (`tm kill pro` could kill `projeto`); `attach` inside tmux nested a client.
- Fixed: without a UTF-8 locale tmux-resurrect wrote empty saves.
- New commands: `pick`, `save`, `restore`, `update`, `doctor`, `uninstall`, `link`, `completion`; `open` takes names, `--all` and more terminals; `attach`/`create` take a DIR.
- tmux.conf: windows from 1, splits in the current folder, `Ctrl+b r`, escape-time, true color, OSC 52, local overrides.
- Boot unit gets this machine's tmux path.
- Tests in Ubuntu 22.04/24.04 containers; security audit in CI; shellcheck on all code.
