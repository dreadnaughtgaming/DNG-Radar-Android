# Rust 0.2 — rectangular display, sensors and advisories

Direct Navigation & Guidance — by Jeffrey.

## Display

Radar/chart content uses the full rectangular viewport, with no circular display mask. **Fill / follow** centres own ship and adjusts the geographic scale so the antenna's circular sample footprint covers the viewport corners. Returns retain their aspect ratio and geographic alignment. This crops the outer coverage on a wide screen; **Overview** or zooming out shows more of the antenna range. The instrument cannot supply returns beyond its physical range. **Range rings** is optional.

**Full display** hides side panels. **F11** also toggles OS full screen; Escape restores the panels and exits full screen. Settings, alert status and view controls remain accessible.

Enable **Dual view** for A/B panes. Each pane has its own chart toggle, North up / Head up buttons, zoom, pan and follow state. The same chart source, tile cache, worker pool, radar feed and contacts serve both panes. View B initially has its underlay hidden. Use each pane's buttons or pointer wheel/drag; the left display controls apply to view A. Antenna range, gain, power and other physical controls remain shared across both views and all clients. These are two scales of one radar video feed, not HALO hardware dual-range operation or two chart catalogues.

## AIS and ARPA together

Manual echo acquisition continues through Mayara. Once the upstream radar track and AIS observation refer to the same vessel, automatic association checks distance, ground speed/course, freshness, and sustained observations. It needs at least three distinct radar updates and a confirmation interval. When motion is unknown, the distance gate is tighter and confirmation longer. Ambiguous close contacts remain separate.

A confirmed pair draws one **ARPA + AIS** symbol and produces one canonical contact. Raw observations remain available separately in metadata. The display uses fresh ARPA position in preference to AIS, with labelled coasting/divergence and receipt ages. Fresh measured GPS is required for automatic association; estimated own motion is not treated as measured GPS.

In **Settings → Contacts**, select the ARPA and AIS IDs to **Link selected pair**, **Split / block pair**, or **Restore auto for ARPA**. An explicit operator link overrides automatic identity decisions and needs careful identity confirmation. Divergence produces an alert. A split blocks that pair's automatic reunion until reset or radar reconnection. Associations are session state; radar reconnection clears them to prevent reuse of old radar IDs. Acknowledged contact warnings do not establish identity.

This is identity association of Mayara ARPA tracks, not an independent certified radar tracker. CPA, contact trails, tactical-zone acquisition and linking an original click to a newly assigned ARPA ID remain subsequent work.

## Sensors and alerts

See **SEU_PROTOCOL.md** for TCP/UDP/COM setup and supported NMEA sentences. Up to 32 configured inputs can coexist, including independent GPS, compass, depth, AIS and auxiliary channels. Freshness and source priority are configurable. Sensor workers reconnect off the UI thread.

The alert banner shows active events. **Review alerts** opens the protected Settings → Alerts tab; **Acknowledge all** is also available on the banner. Shared acknowledgement silences an occurrence without clearing the underlying condition. Recovery clears the active state; a new occurrence or increased severity requires acknowledgement again. A system sound is requested for new unacknowledged alerts when enabled. Windows sound settings determine actual audibility. Histories are bounded, session-only and shared with clients; logs separate Sensors, Contacts and Alerts.

Built-in alerts cover low under-keel clearance, depth/reference unavailable while armed, ENC hazard/assessment unavailable while armed, required sensor offline/stale, prolonged GPS loss, and uncertain AIS/ARPA association. Additional threshold rules support source ID, property, above/below limit, hysteresis, delay and severity. Stale measurements hold an active threshold/grounding hazard instead of clearing it; configure the sensor as Required to also alert on its disappearance. Disabling a rule or disarming its subsystem intentionally stops that monitoring.

## Anti-grounding preparation

**Settings → Grounding** starts unarmed. Enter real vessel draft and minimum under-keel clearance before arming. DPT with a negative offset already references the keel. Positive DPT offsets reference the waterline; draft is subtracted. DBT or zero-offset DPT needs configured transducer depth below waterline. No fresh measurement/reference means unavailable, not a zero depth or a green clearance.

For **ENC corridor look-ahead**, choose an unencrypted S-57 `.000`, beam, side margin, look-ahead seconds, a manually maintained water level relative to ENC datum, and squat/extra draft allowance. Confirm the datum. The ENC can be separate from the displayed MBTiles/KAP underlay; raster chart colours are never interpreted as soundings.

The worker checks actual corridor intersections against depth areas, land, wrecks, rocks and obstructions. Required chart depth = draft + minimum clearance + squat allowance − entered water level. The entire corridor must have suitable depth-area coverage before an **Assessed** result can be given. Insufficient coverage, raster-only data, missing geometry support, expired worker results, loss of fresh GPS or DR produce **Unavailable** and an alert while armed. Mapped shallows/land/dangers produce **HAZARD**. A hazard stays active through an unknown interval until a fresh assessed recovery or disarming.

This advisory does not plan routes, ingest tide predictions automatically, model a turn, derive survey uncertainty, guarantee all chart object hazards, or replace safe navigation practice. Old/outdated ENC content, incorrect water level, sensor offsets and draft can invalidate an assessment. Validate geometry, offsets, alert thresholds and actual vessel behaviour before relying on it. Physical depth/SEU/Windows/HALO24 trials have not been performed in the development environment.

## Upgrade

Close the older Rust application, extract **DNG_Rust_Windows.zip**, and run **DNG.exe**. No CMD launcher or Python is needed. Use Rust 0.2 on the master and every client. Existing Rust configuration fields load with defaults for the new features; grounding remains disarmed until configured. Settings password stays `DNG`; client connection keys keep their separate purpose. The previous Python application is a separate development line.
