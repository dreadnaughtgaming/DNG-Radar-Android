# DNG Rust 0.3 network additions

State protocol: `DNG-RUST/3`. WebSocket `/api/stream` requires Bearer connection key and `X-DNG-Protocol: DNG-RUST/3`. Older display protocols receive HTTP 426. State and commands remain on the existing authenticated endpoints.

Antenna-scoped commands add `antenna_id`: control, acquire, marker, fusion_link, fusion_split, fusion_reset. Omission selects the default radar. Unknown explicit antenna IDs are rejected by the command worker and logged. `radar_id` inside a fusion command remains the **ARPA track ID**, not the antenna ID. For example:

```json
{"kind":"control","antenna_id":"A","id":"range","value":{"value":7408}}
```

```json
{"kind":"fusion_link","antenna_id":"A","radar_id":"r1","ais_id":"123456789"}
```

The shared state has a `radars` object keyed by antenna ID. Each entry includes id/name, online/status, reconnect epoch, controls/capabilities, raw tracks, canonical contacts, markers and last video receipt time. Shared AIS/own ship/sensors/quality/alerts stay at the root. Legacy top-level radar fields reflect the configured/default antenna. Marker metadata includes its antenna scope. Contact identities and raw ARPA IDs must be interpreted with their antenna namespace.

Binary video uses:

| Bytes | Meaning |
|---|---|
| 0..4 | ASCII DNG2 |
| 4 | UTF-8 antenna ID byte length, 1–128 |
| 5..5+length | Antenna ID |
| Remainder | Existing validated DNG1 spoke |

The synthetic single-radar demo may still emit a bare DNG1 spoke scoped to its `demo` state. Multi-antenna live/API feeds always use tagged frames. CAT-240 does not use this private envelope; its configured single antenna is filtered before encoding. JSON metadata remains labelled DNG-JSON/1 with additive `radars` and `quality` fields. Downstream consumers should render `radars[id].contacts`, rather than drawing both raw AIS and raw ARPA again.

The quality snapshot includes aggregate heartbeats, rejected transaction count and a bounded set of recent pass/fail events. Failed-event raw excerpts are diagnostics only and must never be re-ingested as accepted measurements. Invalid data does not update accepted baselines or own-vessel/track/measurement receipt times.
