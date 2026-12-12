# DCS Tablet Kneeboard

Your DCS World kneeboard on a real tablet: the mission briefing, flight plan and radio presets, the mission's own kneeboard pages, your own kneeboard images and the map's charts, all in a browser on the tablet on your knee.

It runs as one small program on the PC (about 1.7 MB). **It only reads files.** Nothing is installed into DCS, no `Export.lua` line, no screen capture, no extra monitor or resolution change, so it can't break DCS or the multiplayer integrity check. If the tablet isn't in use, it costs nothing: it waits for files to change and does no polling.

## What the tablet shows

**Mission**, read from the mission file DCS just loaded:

- **Briefing**: mission name, map, date and time, your flight, callsign and flight frequency, wingmen, fuel and countermeasures, weather (wind *from* at the surface, 6,500 ft and 26,000 ft, QNH in inHg and hPa, temperature, visibility, clouds), situation and task.
- **Flight plan**: each waypoint with altitude (AGL marked), speed in knots, true heading, leg distance, time (`*` = time locked) and bullseye bearing/range.
- **Coordinates**: each waypoint and the bullseye in latitude/longitude, ready to type into the jet (DD°MM.mmm′, DD°MM.mmmm′ for precise entry, or DD°MM′SS.s″) and in MGRS.
- **Route map**: the route drawn to scale with the nearby airfields, the bullseye and a scale bar in nautical miles.
- **Radios**: your radio presets, named as in your cockpit (F/A-18C and AV-8B *COMM 1/2*, F-16C *COM 1 (UHF)* and *COM 2 (VHF)*, F-14 *UHF (ARC-159)* and *V/UHF (ARC-182)*, otherwise *Radio 1/2*), each channel labelled with what it's for (own flight, tanker, carrier, AWACS, strike frequency, tower, Guard); the support list with tankers, AWACS, carriers (TACAN, ICLS, Link 4, ACLS and base recovery course) and radio relays; and the departure and arrival airfields with tower frequencies, TACAN and ILS.
- **Airfields**: every airfield on the map with its tower frequencies, TACAN and ILS, for diverts.
- The mission's **briefing pictures** and its **kneeboard pages** (for your aircraft, plus the common ones).
- **Mission notes**: a blank page to write on, kept with that mission.

It works with any aircraft you fly; the mission tells it which one.

**Kneeboard**: the images in `Saved Games\DCS\Kneeboard\<aircraft>` (`FA-18C_hornet`, `F-16C_50`, `F-14B`, `F-14A-135-GR`, `F-15C`, `F-15ESE`…) and in `Saved Games\DCS\Kneeboard`. During a mission only your aircraft's folder is shown; with no mission, every aircraft's. Each sub-folder of the aircraft folder gets its own tab. DCS's own kneeboard ignores sub-folders, so that's a good place for pages you only want on the tablet. Page titles come from the file names (`04 RWR threats and HARM codes.png` → *RWR threats and HARM codes*), so name pages for what's on them.

**Charts**: the airfield charts of the mission's map, from the DCS install (`Mods\terrains\<map>\Kneeboard`). ☰ can show another installed map's charts instead.

**Notes**: four blank pages to write on.

### On the tablet

- Swipe left and right, or use ‹ ›, to turn pages. Pinch to zoom.
- ⌕ finds a page by its title across every tab: type `harm`, `case iii` or `radios` and tap the result.
- ☆ bookmarks a page; bookmarks are listed at the top of ⌕. A bookmarked mission page (say *Radios*) stays bookmarked for every mission.
- ✎ draws on any page with a stylus or a finger. Drawings stay on the tablet, page by page. Once a stylus has been used, finger touches don't draw, so your palm can rest on the screen.
- ☀ switches between day, night (inverted) and red (night vision) modes.
- ☰ opens **pre-brief**: read the briefing of any campaign mission or of your own missions before you fly. It also has full screen, text size, fit to width or to page, and the choice of slot in multiplayer missions.
- When DCS loads a new mission, the tablet jumps to its briefing by itself.

## Set up

1. Download `dcs-tablet-kneeboard.exe` from [Releases](../../releases), or build it (below). Put it anywhere, for example `C:\Tools\DCS-Tablet-Kneeboard\`.
2. Run it. The first time, Windows asks whether to let it on the network: allow **Private networks**. Your home network must be set to *Private* in Windows.
3. On the tablet, connected to the same Wi-Fi, open the address it prints, or scan the QR code in its window.
4. In the tablet's browser menu, choose **Add to Home screen** so it opens full screen like an app.

It finds `Saved Games\DCS` (or `DCS.openbeta`) and the DCS install folder on its own: from DCS's log, else from Steam's library list. Options:

```
dcs-tablet-kneeboard.exe [--port 8320] [--saved-games <dir>] [--dcs <dir>] [--read <file.miz>]
```

`--read` prints what the tablet would show for a mission file, as JSON, and exits.

To start it with Windows, put a shortcut to the exe in the Startup folder (`Win+R`, `shell:startup`).

### Keeping the tablet's screen on

Browsers only allow a page to keep the screen on when it's served over HTTPS. Either set a long screen timeout on the tablet, or, in Chrome on Android, open `chrome://flags`, enable **Insecure origins treated as secure** and add the address the program printed (for example `http://192.168.1.20:8320`).

## How it works

- DCS writes `loadMission <file>` in `Saved Games\DCS\Logs\dcs.log` each time a mission loads, including campaign and multiplayer missions. The program watches that log and reads the mission file it names.
- A `.miz` is a zip file. Its `mission` file is a Lua table, which is read as data and never run. Text comes from `l10n/DEFAULT/dictionary`, pictures from `l10n/DEFAULT`, and kneeboard pages from `KNEEBOARD/`.
- Airfield names, tower frequencies, TACAN and ILS come from the map's `Radio.lua` and `Beacons.lua` in the DCS install.
- Latitude/longitude: every DCS map is a transverse Mercator projection, whose settings are encrypted. But each beacon in `Beacons.lua` gives both its map position and its latitude/longitude, so the program fits the projection to them (within 0.1 m on every map tried). Nothing is hard-coded per map, so new maps work as they come. Maps without beacons (the WWII Marianas) get no coordinates.
- The tablet asks the PC for changes and gets an answer as soon as a mission loads or a kneeboard file changes.

## Limits

- Headings are **true**, as DCS stores them, not magnetic.
- Airfield names and charts need the map installed. Without it they show as `Airfield 12`, and ☰ says the mission's map isn't installed.
- There's no live cockpit data (fuel state, current frequencies). That would need a script inside DCS, which this program avoids on purpose.
- Browsers can't show DDS, TGA or PDF pages. Convert them to PNG or JPG.

## Build

```
cargo build --release
```

Needs Rust 1.85 or later. The icon is drawn in `web/icon.svg`; after changing it, run `cargo run --example make_icons` to regenerate the PNG and `.ico` files. The web app (`web/`) is plain HTML, CSS and JavaScript, built into the exe. There's no build step and nothing is fetched from the internet.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).

DCS World is a trademark of Eagle Dynamics. This project is not affiliated with Eagle Dynamics.
