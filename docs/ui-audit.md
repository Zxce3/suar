# UI audit

Baseline screenshots are in `docs/ui/before/`, taken from `scripts/ui/run.sh shots docs/ui/before`
(8 demo servers, one offline, one over a limit; 5 monitors, one down). Screenshots after the
work are in `docs/ui/after/`: every page at 1440 and 390 px, light and dark.

To repeat the checks: `scripts/ui/run.sh shots docs/ui/after` (screenshots, console and CSP errors)
and `scripts/ui/run.sh node scripts/ui/check.mjs` (behaviour and accessibility; `COUNT=50` adds the
50-server checks). Both need Node and Chrome on the developer machine; the build does not.

## Listed problems, confirmed on the baseline

| # | Problem | Seen | Now |
| --- | --- | --- | --- |
| 1 | No summary naming what is down or over limit; problems are not first | dashboard: db-primary (disk over limit) is third, offline mail-nyc is last. status: "2 services have problems" names neither | Fixed on the dashboard. Status page: fixed for offline and down, not for limits (see "Partly met") |
| 2 | Offline servers look like live ones | dashboard, server-offline, status: live-looking meters, speeds and load from 3 hours ago | Fixed: "Offline", last seen, "Last known values", striped grey meters, no speeds |
| 3 | Meter colors fixed at 75/90 | disk 96 red, memory 87 amber regardless of the configured 95/90 | Fixed on signed-in pages: red at the configured limit, amber within 10 points, tick at the limit. Public meters are neutral (see "Partly met") |
| 4 | Stat tiles wrap values and leave orphans | "Total traffic" wraps; server page wraps used/total and leaves 2 orphan tiles (1 at 390); Disk chart sits alone | Fixed: stat strips of 6 and 8, charts two-up with the odd one full width; checked at 13 widths from 320 to 1440 px |
| 5 | Monitor button noise, Delete exposed, ticks only have a `title` | monitors: 4 buttons per card | Fixed: "Response chart" and "More" (Edit, Pause, Delete with confirmation). Ticks read time, result and latency on hover, arrow keys and tap |
| 6 | First run sends you to Settings; no copy button, no live confirmation | dashboard-empty | Fixed: add from the empty dashboard, Copy, and a live "is online" in the same dialog |
| 7 | Mobile: tall cards, two-line navigation, small targets | every page at 390 | Fixed: two-line server rows, one-line navigation, 44 px targets |
| 8 | Status by color alone | dots, meters, ticks | Fixed: each state has a shape and a word; offline meters are striped |
| 9 | No stale-data state; loading is an unlabelled shimmer | code: failed polls are swallowed | Fixed: a "Live updates stopped" bar with the age of the data and Retry; labelled loading, empty and error states |
| 10 | No way to reset the admin password | README | Fixed: `suar passwd`, hidden prompt, signs out every session |

## Other problems found

| # | Problem | Seen | Now |
| --- | --- | --- | --- |
| 11 | Settings at 390: server row buttons and alert text are cut off | settings-390 | Fixed: lists that wrap instead of tables |
| 12 | A down monitor shows "0 ms" latency, which reads as healthy | monitors, status | Fixed: shows failed checks in a row (admin) or "–" (public) |
| 13 | Offline server history says "No data yet" although older data exists | server-offline | Fixed: the page opens on a range that has data, and an empty range says when the last report was |
| 14 | Charts draw ordinary series in the good, warn and bad colors | server | Fixed: accent solid line, grey dashed second series |
| 15 | Network chart y labels are clipped and oddly spaced | server | Fixed: padding from the widest label, round steps in KB and MB |
| 16 | Re-rendering every 5 s drops keyboard focus | code: `innerHTML` replaced on each poll | Fixed: the page is patched in place, so focus, open menus and the chosen check survive |
| 17 | Table rows are clickable but not reachable by keyboard | code | Fixed: server names are links |
| 18 | No favicon: every first visit logs a 404 | console | Fixed: inline SVG favicon |
| 19 | No identity: a blue dot and a generic palette | every page | Fixed: beacon mark, favicon, tagline, violet accent apart from the status colors, one token set |
| 20 | Monitors are ordered by name, so the down one is not first | monitors | Fixed: down first |
| 21 | The 15 s refresh on Settings re-renders the forms and would wipe what is being typed (the old code only skipped this while a dialog was open) | code | Fixed: forms are built once; only the lists refresh |

## The goal's other items

| Item | Now |
| --- | --- |
| Identity: tagline, logo and favicon as inline SVG, one set of tokens | Fixed |
| No SIMPEDA, PocketBase or PHP wording in the UI | Fixed, and a test checks the pages. The README keeps its "Coming from SIMPEDA" section: it is migration help, and it names the `SIMPEDA_*` variables old agents use |
| Dense, calm, readable at a glance | Cards show meters, speeds, load and uptime. Per-server traffic totals moved to the server page; the dashboard strip keeps the sums |
| WCAG AA contrast | Fixed: measured on rendered text in both themes |
| Full keyboard use, visible focus | Fixed: skip link, focus ring on every stop, sliders for ticks and charts, Escape closes menus and returns focus |
| Reduced motion | Fixed: transitions off |
| Dashboard usable with 50 servers | Fixed: search and filter, problems first, list of problems folds after 6, about 4,600 px tall on a phone |
| Strict CSP, no CDN or external fonts, everything embedded, no Node build | Unchanged; system fonts |
| API routes, payloads, agent contract | Unchanged |

## Partly met

**The public status page does not say that a server is over a limit, and its meters are not
colored by thresholds.** It lists offline servers and down monitors. The public payload carries
the values but not the alert thresholds. Judging "over limit" there needs either the thresholds
(something new for a visitor to learn) or a new field saying which values are over (a payload
change). Both were ruled out. If you want it, the smallest option is an additive `level` field
(`warn` or `bad`) per metric in `/api/public`, which tells visitors a limit was crossed without
telling them its value.

## Limits of the checks

Chrome only; Firefox and Safari were not run. No screen reader was used: the checks cover
accessible names, roles and keyboard behaviour, not how they sound.
