# Rust 0.3 — multiple radars and sensor admission

Direct Navigation & Guidance — by Jeffrey.

## Multiple antennas and views

The Master connects concurrently to up to **eight radar IDs exposed by its configured Mayara-compatible Signal K radar API**. Embedded Mayara starts once, rather than once per antenna. Leave the default radar ID blank to use the first discovered radar for the legacy top-level state and default output. An explicit default ID does not restrict discovery of the other radars. Discovery refreshes every five seconds. Radar compatibility and available physical controls depend on the upstream Mayara driver; this release does not add proprietary drivers for otherwise unsupported antennas.

Every view has a radar selector. You can select:

- The **same antenna** in A and B, with independent zoom, chart visibility, orientation, pan and follow.
- **Different antennas** in A and B, with independent display settings and their own video, controls and tracks.

Use **Controls** in a pane to select the antenna controlled by the left physical-control panel and listed in the right contacts panel. Its antenna name/ID is shown above the controls. The left chart/display controls remain labelled **View A Display**; B has its own pane controls and pointer zoom/pan. Physical range/power/gain/sea/rain changes affect only the selected antenna, and the resulting upstream report is shared with every authorised client. Display zoom remains local and independent of physical antenna range.

Circular display masking remains removed. Full display/F11, optional rings, independent head-up/north-up and chart toggles are retained. The two panes share one chart source/cache; this is not a multiple-chart catalogue. View selections/layout are per-session in this milestone.

ARPA IDs, associations, markers and video buffers are scoped to an antenna. Two radars can both have a track named `r1` without either replacing the other. AIS observations and own navigation are shared, with AIS/ARPA association computed separately for each radar. In Settings → Contacts, the antenna is the one selected using **Controls**. A missing selected radar is shown unavailable; it does not silently borrow another antenna's tracks or video. Video loss/staleness is labelled on its view. A physical antenna reconnect resets its video/association epoch.

The JSON metadata includes all antennas under `radars`, plus shared own ship/AIS, sensors, quality state and alerts. Each contact includes `antenna_id`. The existing CAT-240 multicast channel transmits **one selected antenna**, configured by **Settings → Outputs → Raw output radar ID** (blank = default). It never interleaves different antennas under the same SAC/SIC. Multiple independent CAT-240 output channels are subsequent work. The 60 kB complete JSON snapshot limit remains: oversize snapshots are skipped and logged; the authenticated state/WebSocket interface carries larger state.

## Echo markers and measurements (0.3.2)

Click a visible radar echo to mark it; Shift-click an echo to share it. Empty space and chart or contact symbols without a radar return do not create markers. Existing markers remain selectable, and dragging pans. Echo selection follows each pane’s antenna, orientation, zoom and pan. Geographic marking still needs own position and orientation. Selecting a marker no longer adds VRM/EBL. Use the sidebar Set VRM / Set EBL buttons, choose a pane in dual view, then left-click that pane to place the independent measurement. Each has a Clear button; Esc cancels placement. Right-click captures and selects the marker before opening its menu. The menu retains that target while the pointer moves.

Each pane also shows estimated RPM from video timing and a sweep line synchronized to its antenna. The line ends at physical radar range, and zoom scales it with the map. Stale video suppresses the line and RPM. Measurements are local per-view session tools.

## Failed readings are excluded

Admission checks run **before** recognised sensor data enters navigation, measurements, AIS positions or upstream ARPA tracks. Rejected data is retained only as diagnostic content. It does not change the last accepted value, refresh the accepted timestamp, become a reference, or become the baseline for the next plausibility check.

NMEA sentences are admitted atomically: if one recognised field fails, the whole sentence is withheld. Signal K navigation values are checked individually, and each ARPA target object is checked as a transaction. AIS position/motion transactions are checked per source and MMSI. Static AIS names are not treated as fresh position fixes. Unsupported measurements/protocols are not automatically interpreted just because a checksum is valid.

Last accepted data ages normally. A fresh configured backup can take over; GPS enters the existing ground-vector DR mode after three seconds, with warnings and the 120-second cap. A bad measurement never becomes a new verified fix. An instrument's invalid-fix flag can trigger invalidity/fallback immediately. Depth and threshold alerts retain their active condition if no accepted fresh measurement can confirm recovery.

## Configure validation

Unlock Settings with **DNG**, then open **Validation** on the Master. Rules apply centrally to every client. Existing COM, UDP, SEU and Mayara navigation sources are covered.

The default configurable speed cap is **120 knots**, position-derived speed cap **120 knots**, position noise allowance **50 m**, maximum source timestamp age **30 seconds**, and future-clock tolerance **2 seconds**. These are editable development defaults, not vessel-specific validated settings. Choose limits for the real vessel and sensors. Limits are inclusive; a value exceeding a limit fails. Custom range rules narrow the global/physical limits; raise the global cap as well if a higher per-source maximum is needed.

Add a rule with a source ID or `*` (all), a recognised property, optional minimum/maximum, maximum change rate, freeze period and/or trusted-reference difference. Source IDs are shown in Sensors and Heartbeat. Local AIS uses `input-id/ais/MMSI` internally, and a rule for its input ID also applies to those AIS messages. Upstream targets use `radar:<antenna-id>/track/<track-id>` internally; their heartbeat is aggregated under `radar:<antenna-id>`.

| Admission property | Units / interpretation |
|---|---|
| `position` | Latitude/longitude pair; jump and reference distances in metres; custom rate in m/s; no scalar min/max |
| `speed.knots` | Own-ship, AIS or ARPA ground speed in knots |
| `speed.water_knots`, `wind.speed_knots` | Water/wind speed in knots |
| `heading.degrees`, `course.degrees`, `bearing.degrees` | True degrees; change/disagreement uses shortest angular difference |
| `distance.meters` | Reported radar target distance in metres |
| `depth.transducer_m`, `depth.offset_m` | Metres; signed offset retained |
| `temperature.water_c`, `temperature.c` | Celsius |
| `voltage.volts`, `pressure.bar` | Volts / bar |
| `turn.rate_deg_s` | Degrees per second |

Admission units can differ from metadata units: for example speed limits use knots while own ship/AIS ground speed in the operational state uses m/s. The SEU NMEA input units are converted before checking.

Position jumps are compared with the **same source's last accepted position**, using elapsed measurement time, the configured speed and noise allowance. A first fix cannot be judged against a previous position that does not exist. A trusted independent reference is needed to detect a plausible but incorrect first fix. Rates compare accepted baselines; rejected points cannot drag the baseline toward bad data.

Frozen-value checks are optional. Enable them only where unchanged data is genuinely invalid; a stationary GPS, heading or constant depth can legitimately repeat. A disagreement check rejects data while its explicitly selected reference is missing or older than the configured maximum timestamp age. Configure one trusted reference first; two mutually dependent uninitialised sources would both fail. Reference checks compare values directly and do not compensate for sensor mounting offsets or asynchronously sampled motion.

Checksums, finite values, physical coordinate/heading/depth bounds, and timestamp ordering/age are mandatory. NMEA uses PC receipt time; embedded RMC UTC is not used as a replay clock in this stage. Signal K uses its source timestamp when provided. Synchronise clocks when using a remote server. Invalid configuration/unknown properties are rejected when saving.

## Logging and heartbeat

Open **Settings → Logs**, then select:

- **Heartbeat**: receipt age, approximate message rate over ten seconds, accepted/rejected counters, last accepted age and last rejection. Receiving traffic and receiving accepted data are distinct states. Sensor-specific accepted-data freshness also appears under Sensors.
- **Validation**: format/checksum, field, numeric and range checks.
- **Plausibility**: position jumps and configured change-rate checks.
- **Integrity**: source time ordering/age, frozen readings and trusted-reference discrepancies.
- **Failed checks**: only rejected transactions, with source, UTC time, value/units, reason/expected limits and a bounded raw-data excerpt.

Pass summaries and failures have separate retention priority. The engine retains a bounded session log, and the shared display shows the latest 60 failures and 20 pass summaries. Heartbeats are bounded to 256 aggregate sources and admission baselines to 65,536 source/property pairs. If baseline capacity is exhausted, new identities are rejected rather than accepted without temporal checks. Logs/baselines are not persisted across restarts. These diagnostics detect violations of configured checks; they do not prove jamming, detect all spoofing, or authenticate an untrusted sensor LAN.

## Upgrade and verification

Extract the updated **DNG_Rust_Windows.zip** and run **DNG.exe**. Use Rust **0.3 on the Master and every Client**. The network state protocol is `DNG-RUST/3`; older displays are rejected so they cannot silently mix antenna video or show raw duplicate tracks. Settings password remains `DNG`, separate from the generated client connection key. Older configuration loads defaults for the new fields.

The development checks include two simulated antennas, two real Rust client processes, independent range/power control, identical track IDs, scoped markers and tagged video. Sensor tests inject 360,000-knot speed, excessive depth and GPS jumps and verify rejection without refreshing accepted values. This build still needs physical Windows/HALO24/multiple-antenna/SEU/depth trials. Existing grounding advisories remain development features. See `VALIDATION.md`, `SYSTEMS_EVIDENCE.json` and `MULTI_RADAR_EVIDENCE.json`.
