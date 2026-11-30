# Screenshot Sorter

A Windows app that sorts a screenshots folder into category folders by the text inside each
screenshot. Text is read offline with Windows' built-in OCR (English and Arabic). Screenshots
without text are matched by how they look, and Claude can optionally handle any leftovers.

A native Windows program written in Rust and drawn with Direct2D (no web view).

![The Library: sorted screenshots grouped by category](docs/screenshots/library.png)

## Install

Download `ScreenshotSorter-x.y.z-setup.exe` from the
[latest release](https://github.com/JustSad42/screenshot-sorter/releases/latest) and run it.
It installs for your user only, so no admin prompt.

The app checks this repo for new releases once a day. When there is one, it shows
**Update available**, and **Update now** installs it and reopens the app. In Settings → Updates
you can check by hand or turn the daily check off.

There is also a `-portable.exe` in each release. Put it in any folder and it keeps its data next
to itself. The portable copy tells you about updates but doesn't install them.

Needs Windows 10 (1809) or 11; nothing else to install. To open AVIF and
JPEG XL screenshots, install the free AV1 and JPEG XL extensions from the Microsoft Store.

## How it works

| | |
|---|---|
| ![The Sort page before a preview](docs/screenshots/start.png) | ![Each new screenshot with the category it would go to](docs/screenshots/sort-preview.png) |
| **1. Press Preview.** It reads the text in every new screenshot. Nothing moves yet. | **2. Check the plan.** Each card shows its category and the words that decided it. Drag a card onto a chip to change it, then **Sort now**. |
| ![The Activity page with recent moves and Undo](docs/screenshots/activity.png) | ![Search results for a word inside screenshots](docs/screenshots/sort-filter.png) |
| **3. Or let auto-sort do it.** Watched folders sort instantly or on a timer; Activity lists every move with Undo. | **4. Search** the text inside any screenshot, and save a search as an album. |
| ![Category editor with weighted keywords](docs/screenshots/categories.png) | ![Clean up: photos, duplicates and saving space](docs/screenshots/cleanup.png) |
| **5. Tune the categories:** each keyword has a weight, and a minimum score decides. | **6. Clean up** camera photos and duplicates, or shrink screenshots to save space. |

The screenshots in these pictures are made up.

## What it does

- **Sort:** preview where each screenshot would go, then move them. Drag a card onto another
  category to fix it, and "Teach it" turns that fix into new keywords.
- **Categories:** weighted keyword rules (`categories.json`) you can edit in the app.
  "Ideas from Other" suggests new categories from words that keep showing up in Other.
- **Photos:** camera photos (EXIF make/model) go to `Photos/YYYY-MM` instead of a screenshot
  category. Clean up can move the ones already filed as screenshots.
- **Library:** browse everything already sorted. You can re-file screenshots or give them
  readable names, and any move can be undone.
- **Search:** search the text inside every screenshot.
- **Clean up:** find duplicates across all watched folders, or shrink screenshots.
  - AVIF is about 80% smaller. The originals are kept in a backup folder.
  - Lossless WebP keeps every pixel the same.
- **Insights:** counts by category and month, plus an HTML report with extra League of Legends
  and YouTube Studio numbers.
- **Several folders:** watch as many folders as you like. Each one is sorted the moment a
  screenshot lands (using Windows change notifications) or every few hours.
- **Activity:** a live log of every move, whether by auto-sort or by you. It shows where each
  file went and why, has filters, and lets you undo any single move. A file you put back stays
  put.
- **One app:** the window, tray icon and auto-sort run as a single process. Opening it again
  brings the window forward, and closing the window keeps auto-sort running.
- **Fits any screen:** the window opens at a size that fits your screen and remembers its size
  and position. The layout adapts to narrow windows, and you can zoom with Ctrl + / Ctrl − / Ctrl 0.
- **Review:** screenshots that didn't clearly fit (Other, No Text, and close calls that were
  filed anyway) wait on one page. Press 1-9 to file one. Each choice can add a couple of
  telling words to that category, so the rules learn.
- **Confidence:** every move is marked strong or weak. Weak ones still move but show a
  "Check" badge and appear under Review > Worth a second look.
- **Clues from app names:** Game Bar style file names ("Discord 2026-...png") and PNG text
  chunks count as extra text.
- **Clearer reasons:** "no readable text", or "no category keywords matched · top words: ...".
- **Undo a whole sort:** Activity groups each sort into one row with "Undo all".
- **Problems with fixes:** errors explain what went wrong and offer a fix (Start OneDrive, Try again).
- **Library across folders, Timeline:** browse one folder or all of them, as a grid or by
  month and day with a month rail.
- **Drag out:** drag pictures from the app into Discord, a browser or Explorer.
- **Smart albums:** save a search in the sidebar. It updates itself.
- **Summary notification:** a daily or weekly evening summary (needs the tray icon).
- **Auto-shrink:** optionally shrink screenshots to AVIF after 7, 30 or 90 days (off by default).
- **League and YouTube trackers:** Insights reads match results, KDA and rank (League) or views,
  watch time and subscribers (YouTube Studio) from your screenshots and charts them.
- **First-run setup:** pick folders and see exactly what would move before anything does.
  Adding a folder later shows the same preview.
- **Local AI (optional):** a vision model in [Ollama](https://ollama.com) on your PC (for example
  `gemma3` or `gemma4`) suggests a folder for screenshots the rules couldn't place. Nothing leaves
  your computer. It only runs when you sort by hand (Sort page, Review page; press A to accept
  its pick), never during auto-sort. Turn it on in Settings > Local AI.
- **Explorer menu:** a "Sort with Screenshot Sorter" right-click menu on folders.

Auto-sort is off on a new install until you turn it on in Settings.

## Privacy

- Everything runs on your PC.
- The only network calls are:
  - the daily update check to the GitHub API
  - the optional Claude step, which sends only leftover screenshots, downscaled, to Anthropic's
    API, using your own API key

## Build

```powershell
cd rust
cargo build --release          # rust\target\release\screenshot-sorter.exe
```

The installer needs [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```powershell
.\release.ps1                  # builds the exe and dist\ScreenshotSorter-<version>-setup.exe
.\release.ps1 -Publish         # also creates the GitHub release v<version> (needs gh)
```

To ship an update:
1. Bump `version` in `rust/Cargo.toml`.
2. Run `.\release.ps1 -Publish -Notes "what changed"`.

Installed copies pick up the new release by themselves.

Tests: `cargo test` in `rust`. `cargo test walkthrough -- --ignored` with `SS_SNAP` set to a folder
walks through every page on made-up screenshots, really sorting them, and saves a picture of each
screen. Set `SS_TEST=1` to run a copy that never changes Windows' start-up entry or Explorer menu.

## Code

| File | What it does |
|---|---|
| `rust/src/main.rs` | Entry point: window, `--tray`, `--setup`, command line |
| `rust/src/app.rs` | The process: window, tray icon, single instance, drag-out |
| `rust/src/api.rs` | The commands the window runs (on worker threads) |
| `rust/src/state.rs`, `rust/src/pages/` | What the window knows, and each page |
| `rust/src/shell.rs`, `rust/src/ui.rs`, `rust/src/input.rs` | Sidebar and overlays, the widgets, mouse and keyboard |
| `rust/src/gfx.rs`, `rust/src/textbox.rs`, `rust/src/thumbs.rs` | Direct2D drawing, text fields, picture loading |
| `rust/src/sorter.rs` | Planning, moving, renaming, undo logs, search, insights |
| `rust/src/ocr.rs` | Windows OCR in parallel, and the text cache |
| `rust/src/rules.rs` | Weighted keyword rules and "teach it" suggestions |
| `rust/src/vision.rs` | Image fingerprints for look-based guesses and duplicates |
| `rust/src/photo.rs` | Camera photo detection (EXIF) and `Photos/YYYY-MM` paths |
| `rust/src/ideas.rs` | New-category ideas from words common in Other |
| `rust/src/imageio.rs` | Image decoding (with Windows codecs for AVIF/JXL/HEIC) and AVIF encoding |
| `rust/src/tools.rs` | Recycle Bin, AVIF/WebP conversion, thumbnails |
| `rust/src/reports.rs` | HTML report |
| `rust/src/claude.rs` | Optional Claude step for leftovers (off by default) |
| `rust/src/background.rs` | Background auto-sort for several folders (change notifications + interval sweeps) |
| `rust/src/activity.rs` | Activity log (`logs/activity.jsonl`) |
| `rust/src/integration.rs` | Start at login and the Explorer menu (per-user registry) |
| `rust/src/updater.rs` | Update check and install from GitHub releases |
| `installer/setup.iss` | Inno Setup installer |

Command line: `--apply [--folder PATH]`, `--undo`, `--search TEXT`, `--compress avif|webp`,
`--check-update`, `--update`, `--version`. Without `--apply`, a sort is a dry run.

## License

MIT
