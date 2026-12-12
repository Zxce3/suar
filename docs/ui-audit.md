# UI audit

Baseline screenshots are in `docs/ui/before/`, taken from `scripts/ui/run.sh shots docs/ui/before`
(8 demo servers, one offline, one over a limit; 5 monitors, one down).

## Listed problems, confirmed on the baseline

| # | Problem | Seen |
| --- | --- | --- |
| 1 | No summary naming what is down or over limit; problems are not first | dashboard: db-primary (disk over limit) is third, offline mail-nyc is last. status: "2 services have problems" names neither |
| 2 | Offline servers look like live ones | dashboard, server-offline, status: live-looking meters, speeds and load from 3 hours ago |
| 3 | Meter colors fixed at 75/90 | disk 96 red, memory 87 amber regardless of the configured 95/90 |
| 4 | Stat tiles wrap values and leave orphans | "Total traffic" wraps; server page wraps used/total and leaves 2 orphan tiles (1 at 390); Disk chart sits alone |
| 5 | Monitor button noise, Delete exposed, ticks only have a `title` | monitors: 4 buttons per card |
| 6 | First run sends you to Settings; no copy button, no live confirmation | dashboard-empty |
| 7 | Mobile: tall cards, two-line navigation, small targets | every page at 390 |
| 8 | Status by color alone | dots, meters, ticks |
| 9 | No stale-data state; loading is an unlabelled shimmer | code: failed polls are swallowed |
| 10 | No way to reset the admin password | README |

## Other problems found

| # | Problem | Seen |
| --- | --- | --- |
| 11 | Settings at 390: server row buttons and alert text are cut off | settings-390 |
| 12 | A down monitor shows "0 ms" latency, which reads as healthy | monitors, status |
| 13 | Offline server history says "No data yet" although older data exists | server-offline |
| 14 | Charts draw ordinary series in the good, warn and bad colors | server |
| 15 | Network chart y labels are clipped and oddly spaced | server |
| 16 | Re-rendering every 5 s drops keyboard focus | code: `innerHTML` replaced on each poll |
| 17 | Table rows are clickable but not reachable by keyboard | code |
| 18 | No favicon: every first visit logs a 404 | console |
| 19 | No identity: a blue dot and a generic palette | every page |
| 20 | Monitors are ordered by name, so the down one is not first | monitors |
