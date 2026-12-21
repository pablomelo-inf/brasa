# brasa (formerly tmux-guia)

My tmux config plus `tm`, a small command for sessions, and **brasa**, a window to manage them (`tm ui`). Keeps terminals alive across SSH drops and reboots, and lets you attach to the same session from any machine. Needs tmux 3.2+.

**Site:** <https://pablomelo-inf.github.io/brasa/> (Português, [English](https://pablomelo-inf.github.io/brasa/en/), [Español](https://pablomelo-inf.github.io/brasa/es/)).

## Setup (Ubuntu)

```sh
sudo apt install -y git make
git clone git@github.com:pablomelo-inf/brasa.git
cd brasa
make setup     # tmux if missing, config link, tm in ~/.local/bin, plugins, boot service
```

Clone anywhere: `tm` is a link to wherever you cloned. Without an SSH key on GitHub, clone via `https://github.com/pablomelo-inf/brasa.git`. Open a new terminal afterwards. Check everything with `tm doctor`.

**A clone of the old `tmux-guia` repository:** it moved to `brasa`, so `tm update` fails there until you point the clone to the new address, once: `git remote set-url origin git@github.com:pablomelo-inf/brasa.git && git fetch origin && git reset --hard origin/main` (in the clone's folder; it drops local commits that were never pushed). The folder may keep its old name.

**Upgrading from the make-based `tm` (1.x):** run `make setup` once; it replaces the old alias in `~/.bashrc` (backup kept).

### From the APT repository (recommended)

Add the repository once and brasa updates with `apt upgrade`, like any package. The third command prints the key's fingerprint: check it is `384F 5C50 D120 D17B 3EAF  F433 1CB8 C50F 5AD4 4F09` before you go on.

```sh
sudo install -d -m 755 /usr/share/keyrings
curl -fsSLO https://pablomelo-inf.github.io/brasa/apt/brasa-archive-keyring.gpg
gpg --show-keys --fingerprint brasa-archive-keyring.gpg
sudo install -m 644 brasa-archive-keyring.gpg /usr/share/keyrings/
curl -fsSL https://pablomelo-inf.github.io/brasa/apt/brasa.sources | sudo tee /etc/apt/sources.list.d/brasa.sources >/dev/null
sudo apt update && sudo apt install brasa
tm setup       # config link, plugins (they come in the package), boot service
```

The key is trusted for this repository only (`Signed-By`, no `apt-key`); how it is renewed and replaced is in [docs/apt-key.md](docs/apt-key.md). To stop receiving updates, delete `/etc/apt/sources.list.d/brasa.sources`. The repository is signed by a subkey that expires in 2028; the key that can certify or revoke it is kept offline.

### Or from the .deb

No clone, no `make`, no Rust: download `brasa_X.Y.Z_amd64.deb` (or `_arm64`) and `SHA256SUMS` from the [latest release](https://github.com/pablomelo-inf/brasa/releases/latest), then in that folder:

```sh
sha256sum --ignore-missing -c SHA256SUMS
sudo apt install ./brasa_X.Y.Z_amd64.deb
tm setup       # config link, plugins (they come in the package, nothing is downloaded), boot service
```

It needs only `tmux` (git is recommended, not required) and puts `tm` and `brasa` in `/usr/bin`, with the menu entry, the man pages (`man tm`) and the completions. The package also registers the repository above (a file you can delete), so later versions arrive with `apt upgrade`. From the package, `tm update` says updates come through APT.

## Updating

`tm update` pulls the repo (fast-forward only), re-links, re-pins plugins and the boot unit if they changed, and reloads the config in running sessions. Installed from the APT repository or the `.deb`, update with `sudo apt update && sudo apt upgrade` instead.

## Commands

| Command | Does |
|---|---|
| `tm` | Pick a session with fzf (or show the help) |
| `tm ls` | List sessions (in use / free) and their folders |
| `tm ui` | Open the brasa window: sessions with preview, one click per action (see below) |
| `tm ui-install` | Download the brasa window for this machine, checked against its pinned SHA256 |
| `tm attach NAME [DIR]` | Attach, creating the session (in DIR) if missing; inside tmux it switches |
| `tm create NAME [DIR]` | Create detached |
| `tm open [--all] [NAME...]` | One terminal tab per session (default: free ones); `TM_TERMINAL=...` forces a terminal |
| `tm detach NAME` | Detach clients, keep session running |
| `tm rename OLD NEW` | Rename |
| `tm kill NAME` | Kill session |
| `tm clean` / `tm kill-all` | Kill free sessions / everything (asks first) |
| `tm save` / `tm restore` | Save now / restore the last save |
| `tm doctor` | Check the installation |
| `tm update` | Pull and apply changes |
| `tm setup` | `install`, `conf`, `link`, `plugins`, `boot` in one go (each also runs alone) |
| `tm uninstall` | Undo setup (keeps plugins and saved sessions) |

Names are plain data: a session may be called `clean`, `a b` or `-x`. Targets are exact (`tm kill pro` never hits `projeto`). `tm open` supports GNOME Terminal, Konsole, Xfce, kitty and WezTerm; any other terminal gets one window per session. Completion for bash, zsh and fish is installed by `tm link` (zsh: add `~/.local/share/zsh/site-functions` to `fpath`).

Machine-specific tmux settings go in `~/.tmux.local.conf` (loaded at the end, not in the repo). `Ctrl+b r` reloads the config.

## The brasa window

`tm ui`, or **brasa** in the applications menu, opens a window: the sessions on the left (in use / free, folder, filter), the selected one on the right in a real terminal (click it to type: it is `tmux attach`, so `Ctrl+b` and everything else work; every session you open there stays "in use" (as in `tm ls`) until you detach it or close the window), and buttons for each action: open in a terminal, new, rename, detach, kill (asks first), save. Keys too: `Enter` open, `n` new, `r` rename, `d` detach, `Delete` kill, `s` save, `/` filter, `f` searches the session's history (tmux's own search: `Enter` next match, `Shift+Enter` previous). As in VS Code, the icon in the thin bar on the left (or `Ctrl+B`) folds the list away so the screen takes the whole window, and opens it again. It speaks Portuguese, English and Spanish: it asks on the first run, and the menu at the top changes it (kept in `~/.config/brasa/language`). Every action runs through `tm`, so the window and the commands never disagree. On a machine not set up yet (brasa installed without `make setup`), it opens on a setup assistant: language, what to set up (tmux settings, the `tm` command, sessions back after a restart), then the same steps as `tm setup`. It is optional: every command above works without it, and over SSH (no desktop) `tm ui` says so and points to them.

**Sessions that wait for you.** The window watches every session and puts the ones that need you at the top of the list, with an ember edge and the reason: *asking* (the end of the screen is a question: `[Y/n]`, `(y/n)`, a password prompt, "Do you want to..."), *bell*, *finished* (the program that was running ended), or *quiet* (it printed and stopped for 10 seconds). It works for any program (Claude, an installer, ssh), because it only reads what tmux knows. They are counted in the header and in the window title, and selecting one ends its wait. With the window behind another one, the desktop gets a notification (needs `notify-send` from `libnotify-bin`, or `gdbus`); **File → Notifications** turns it off. To tune it, `~/.config/brasa/attention` takes `quiet=SECONDS` and `ask=TEXT` lines (plain text, added to the questions it knows). A quiet gap in a long silent job is a guess, which is why *quiet* is the weakest reason.

Right-click a session for its menu (open in a terminal window, rename, detach, kill: the same as the **Session** menu). Drag a file onto the terminal and its path is typed in, as in any terminal (a screenshot dragged into Claude is attached); a name with spaces is put in quotes.

`tm setup` installs it with `tm ui-install`: a binary from this repo's GitHub releases, for x86_64 or aarch64, plus its menu entry and icon. Like the plugins, its version and SHA256 are pinned in `bin/tm`, and a download that does not match is refused. It is built on Ubuntu 22.04 and runs there and on newer distros. It is self-contained: one file that draws itself (with [egui](https://github.com/emilk/egui)), linking only the C library; it uses the desktop's own X11 or Wayland and OpenGL, so there is nothing else to install. If it cannot be installed (offline, another CPU), setup goes on without it. `tm update` follows a new pin only when `tm ui-install` put it there; `tm uninstall` removes it. To build it yourself instead, in docker with nothing else to install: `make ui`. `tm doctor` says which one `tm ui` uses.

**Security:** the window has no web view, no network access and loads nothing at run time. It reads tmux directly and runs every action as `tm` with the session name as one argument, never through a shell; text from tmux is only drawn as text. The only file it writes is its language choice, atomically.

**Contributing:** this repo is public. Run `make hooks` once per clone: the pre-push hook then refuses a push whose new lines or messages carry this machine's home path, hostname or git email, the names of the tmux sessions running here, claude.ai links or a secret (private keys, common token formats). The patterns are read from your machine at push time; nothing personal is stored in the hook.

**Landing page (maintainers):** `site/` holds it (a build script, `texts.json` with the three languages, the stylesheet). `make site` builds it into `_site/` (`SITE_URL=https://example.org make site` for another address), `make site-test` checks it. The window pictures on it (`site/brasa-window-*.png`, and the `brasa-og-*.png` crops that social networks show) are real: `make site-shots` retakes them after a visible change (needs `Xvfb` and ImageMagick, and `make ui`), on a virtual display, with a throwaway tmux and HOME and made-up sessions, and refuses a file whose metadata holds this machine's name, user or home. The `Site` workflow publishes it to GitHub Pages; once, in the repository settings, Pages must be set to deploy from GitHub Actions.

**Releasing (maintainers):** Actions > Release > Run workflow, on `main`: the menu starts on `auto`, which reads `## Unreleased` in `CHANGELOG.md` (an item that starts with `BREAKING` is a major, an `### Added` section a minor, anything else a patch; the run's summary says which); `patch`, `minor`, `major` or a typed version override it. The run checks that CI passed on `main`, bumps `TM_VERSION` in `bin/tm`, `version` in `ui/Cargo.toml` (and its lock) and turns `## Unreleased` in `CHANGELOG.md` into the new version, builds the window and the `.deb` on an x86_64 and an aarch64 runner, opens each build headless against a throwaway tmux and installs the `.deb` in clean Ubuntu containers. Then it waits for you to approve the `apt-release` environment, signs the APT repository and checks that `apt` installs brasa from it, and publishes: the release with `SHA256SUMS` (this creates the tag), the release commit and the pin of the window in `bin/tm` on `main`, the repository on the `apt` branch, and the site. Nothing is published before that last step, so a run that fails earlier is just run again; "dry run" stops after the builds. One-time setup in the repository settings: a GitHub App of this repository (contents: write) that is the only bypass actor of the ruleset of `main`, its client id as the variable `RELEASE_APP_CLIENT_ID` and its private key as the secret `RELEASE_APP_PRIVATE_KEY` of the `apt-release` environment (which accepts only `main`, and holds the APT signing key too); the ruleset of the `v*` tags keeps forbidding to change and to delete them, but not to create them.

## Copy & paste

- **Copy:** select with the mouse; on release the text is copied. In copy mode (`Ctrl+b [`) use `Space` to start selecting and `Enter` to copy.
- **Scroll:** mouse wheel or `PageUp` (no need for `Ctrl+b [`); scrolling back to the bottom leaves copy mode.
- **Paste:** middle click, or `Ctrl+b ]`.
- Mouse copy goes to the tmux buffer, so middle click / `Ctrl+b ]` paste it inside tmux. It reaches the system clipboard only if `wl-copy`/`xclip`/`xsel` is installed. Without one of them (e.g. GNOME Terminal), to copy to other apps, use `Shift`+drag and `Ctrl+Shift+C` (below).
- `Shift`+drag skips tmux and uses the terminal's own selection; then `Ctrl+Shift+C` copies and `Ctrl+Shift+V` pastes (those two keys belong to the terminal, tmux never sees them).

## Terminal tab title

`set-titles` in `tmux.conf` sends the tmux session name to the terminal, so each tab/window is titled with its session (e.g. `myproject`) instead of `user@host: ~`. To also show the window, change `set-titles-string` to `'#S:#W'`. If the title doesn't change in GNOME Terminal, set the profile's *Title and Command* → initial title option to *Replace initial title*, and open a new tab.

## Surviving reboots

tmux itself dies on shutdown, so this repo saves and rebuilds the environment instead:

- **tmux-continuum** saves every 5 min; **tmux-resurrect** restores sessions, named windows, panes, directories and pane contents.
- `tm boot` installs a systemd user service: tmux starts at login (restoring the last save) and saves again on a clean shutdown. The unit is a *copy* in `~/.config/systemd/user/` with this machine's tmux path filled in; `tm update` refreshes it when it changes.
- **Locale:** without a UTF-8 locale tmux prints tabs as `_` and tmux-resurrect writes empty saves silently. The unit and `tm save`/`tm restore` force `C.UTF-8` for that, and the tests cover it.
- **SSH drops / last logout:** without lingering, systemd stops your services when your last session ends, which also stops tmux. Run `loginctl enable-linger` once to avoid that (`tm boot` reminds you).
- `@continuum-boot 'on'` in `tmux.conf` is required: otherwise continuum runs `systemctl --user disable tmux.service` on every start and the service hangs until its 90 s timeout.
- `claude` panes come back with **their own conversation**: on each save, `tm _save-hook` (`@resurrect-hook-post-save-layout`) writes `claude --resume ID`, reading the ID from the file claude keeps per process (`~/.claude/sessions/PID.json`). Plain `--continue` reopened the newest conversation of the folder, so sessions sharing a folder (often `~`) got each other's. Without that file it falls back to `claude --continue`. Covered by the tests. Of what claude was started with, only its options come back (model, permission mode, extra folders and the like, read one by one from the running process and quoted; values with a quote, a backslash or a line break are left out): a prompt typed on the command line is never typed again.
- **Folders on other disks:** if a pane's folder is missing at boot (a disk not mounted yet), tmux opens it in `~`; the hook keeps the old folder in the next saves, so it comes back once the disk is there. For the session to open in the right folder at boot, mount that disk in `/etc/fstab` (with `nofail`) instead of from the desktop.
- **One folder per session:** `tm ls` shows each session's folder, and `tm attach NAME` without a DIR warns when the session would start in `~`.
- **Not restored:** running processes (`npm run dev`, `docker compose logs`, ...). You get the pane in the right directory; restart the command, or add it to `@resurrect-processes`.
- **Privacy:** `@resurrect-capture-pane-contents` saves pane text (anything shown on screen, secrets included) in plain text under `~/.local/share/tmux/resurrect`. `tm plugins` makes that folder owner-only (`700`). Remove that line from `tmux.conf` if you don't want it.
- **Plugins are pinned** to audited commits in `bin/tm` (they run code on every tmux start). To update: review the diff upstream, then change the `*_SHA` lines in `bin/tm`.
- Manual save/restore: `Ctrl+b` `Ctrl+s` / `Ctrl+b` `Ctrl+r`.
- Name windows with `Ctrl+b` `,` — the names survive the restore.

## Using tmux

- **Leave without killing:** `Ctrl+b`, release, `d`. Never `exit` or `Ctrl+d`: that closes the shell and ends the session.
- **Prefix is two steps:** press `Ctrl+b`, release everything, then press the next key. Nested tmux (e.g. SSH inside tmux): press `Ctrl+b` twice.
- tmux is per user and per machine.

Common keys (after the prefix):

| Key | Action |
|---|---|
| `d` | Detach |
| `c` / `,` | New / rename window |
| `n` / `p` / `0-9` | Next / previous / go to window |
| `%` / `"` | Split vertical / horizontal |
| arrows | Move between panes |
| `z` | Zoom pane (toggle) |
| `x` | Close pane |
| `[` | Scroll mode (`q` to exit) |
| `?` | List all keys |

## Troubleshooting

| Symptom | Cause |
|---|---|
| `tm boot` then `systemctl --user start tmux` hangs 90 s | `@continuum-boot` is not `'on'` in `tmux.conf` (see above), or the unit is stale: re-run `tm boot` |
| `tm: command not found` after `tm setup` | `~/.local/bin` is not in PATH yet: open a new terminal or log in again |
| `make attach work` says "now a command of bin/tm" | The old alias is still active: run `tm link` once |
| `Ctrl+b` does nothing | Not inside tmux (no green status bar), or `d` pressed together with it |
| `no server running` | No session: other user/machine, or it died after `exit` |
| `sessions should be nested with care` | Plain `tmux attach` inside tmux; use `tm attach NAME`, which switches instead |
| Scroll doesn't work | Run `tm conf` (enables mouse) or use `PageUp` |

## Development

```sh
make test         # offline tests, in a throwaway HOME and tmux socket
make docker-test  # same suite in clean Ubuntu 22.04 (tmux 3.2a) and 24.04 (3.4) containers
make lint         # shellcheck, markdownlint, systemd unit
make audit        # security checks (needs Docker)
RUN_NETWORK=1 make test   # also installs plugins, checks pins, save/restore and claude --resume
```

The suite is also the regression suite: every fixed bug keeps a test that fails on the old code. Containers mount the repo read-only and run as non-root.

### Security audit

| Tool | Checks |
|---|---|
| gitleaks | Secrets in the whole git history |
| zizmor | GitHub Actions and Dependabot config |
| hadolint | `tests/Dockerfile` |
| trivy | Secrets and misconfigurations in the repo; fixable HIGH/CRITICAL CVEs in both test images |

Scanners, base images, actions and plugins are pinned by digest/SHA; Dependabot proposes updates after a 7-day cooldown. Accepted findings are listed with a reason (`.trivyignore`, `# hadolint ignore=`).

CI (`.github/workflows/ci.yml`) runs lint, the audit and the tests on both Ubuntu versions on every push and PR, and the audit weekly so new CVEs are caught without a push.

To update a plugin: review the upstream diff, change its `*_SHA` in `bin/tm`, run `tm plugins`.

## License

Apache 2.0, see [LICENSE](LICENSE) and [NOTICE](NOTICE). Versions up to 2.1 were released under MIT; copies obtained under those terms keep them.
