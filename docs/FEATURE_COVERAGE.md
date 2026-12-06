# Historical feature coverage (0.3.x)

For current behavior see OPERATING_040.md and RELEASE_040.md.

# Rust 0.3.0 feature coverage

Direct Navigation & Guidance — by Jeffrey.

This is the third runnable Rust milestone. The Python 0.6 release remains a separate application. Version numbers belong to separate development lines.

| Feature | Rust milestone |
|---|---|
| One Windows executable with Master/Server and Client role chooser | Implemented |
| Native blue interface, full rectangular display and full-screen mode | Implemented; circular display mask removed, correct geographic scale |
| Dual view | Independent antenna selection, zoom/pan/orientation/chart visibility; same antenna or different antennas, shared chart cache |
| Multiple radar IDs | Concurrent discovery/streams for up to eight Mayara API radar IDs; controls/tracks/markers/video scoped by antenna |
| Sensor admission | Range/format, position/rate plausibility, timestamp/freeze/reference integrity checks; failed data excluded |
| Sensor heartbeat and data-quality logs | Received vs accepted age/counts/rate, pass summaries and separate failed-reading view |
| Sensor / future SEU configuration | Up to 32 source-aware COM/TCP client/TCP listener/UDP channels, priorities/freshness and diagnostics |
| Anti-grounding | DPT/DBT clearance alarms and conservative S-57 depth corridor assessment; unknown coverage unavailable; hardware validation pending |
| Shared alerts | Active/history, acknowledgement, recurrence, sound and configurable sensor thresholds |
| HALO connection through Mayara | Adapter implemented, official emulator validation documented separately; physical HALO24 test pending |
| Hidden embedded Mayara start, force restart, distinct stdout/stderr log tabs | Implemented; Windows process launch awaits Windows hardware test |
| Every authorised client controls the same radar | Implemented; per-antenna reported settings are distributed to all clients |
| Independent antenna range and chart/display zoom | Implemented |
| Smooth chart pan/zoom with off-thread tile loading | Implemented; four workers, bounded queues, stale request skipping, 384 texture cache |
| Raster MBTiles | Implemented, TMS and metadata-declared XYZ, PNG/JPEG/WebP |
| Zoom-out below stored MBTiles levels | Worker-generated overview, maximum 8,192 source tiles per generated tile; very large datasets need prepared overviews |
| GeoTIFF, georeferenced KAP | GDAL tile rendering implemented |
| S-57 ENC .000 | Basic geographic underlay; full S-52 portrayal is not implemented |
| S-63 / encrypted charts, vector PBF MBTiles | Not implemented |
| Multiple loaded chart sources / chart catalogue | Not yet ported; one source at a time |
| GPS/true compass on COM, ESP32 NMEA prefixes | RMC/GGA/VTG/HDT, checksums, 8N1; baud selection |
| AIS on COM or UDP and Mayara Signal K | Position types 1/2/3/18/19; static name types 5/24; bounded multipart assembly |
| GPS-loss map retention and WGS84 DR | Last ground speed/course projected after 3 s, warning after 10 s, capped at 120 s then held; no turn integration during the outage in this milestone |
| Heading priority | Fresh true HDT/Signal K compass, then GPS course while moving |
| Click marker / Shift-click share / right-click classify | Implemented |
| On-screen EBL and VRM | Derived from own position and selected marker |
| ARPA acquisition on chosen echo | Sends acquisition request to Mayara; new tracks appear in the list and PPI |
| Existing ARPA track follows a selected track marker | Implemented by track identity, stale/lost indications |
| Automatic association of newly acquired echo marker with resulting track | Not yet ported; select the confirmed track after acquisition |
| Tactical polygons, zone acquisition, entry alerts | Not yet ported |
| Dedicated drone profile / fast RPM controls | Not yet ported |
| AIS-to-radar association | Implemented; conservative sustained auto matching, one combined contact, operator link/split/reset |
| CPA/history tools | Not yet ported |
| Route planning / GPX / voyage recording | Not yet ported |
| Raw CAT-240 output | Implemented, independent toggle, multicast adapter/SAC/SIC; one selected antenna per configured output channel; measured true bearing required; source samples are Mayara palette indices |
| JSON metadata output | Implemented; canonical contacts, raw tracks/AIS, classification, own ship, shared marker VRM/EBL, sensor status/measurements, grounding, alerts and palette legend; snapshots above 60 kB are skipped and logged |
| Settings password DNG / generated client key | Implemented; separate purposes |
| Python DNG network compatibility | No; use Rust master and Rust clients together (DNG-RUST/3) |

The next small development steps are Windows/HALO24 verification with Jeffrey’s charts, then tracking/acquisition association and tactical-zone parity, then routes/GPX and remaining controls. No claim of certified ECDIS/ARPA performance is made by this development build.
