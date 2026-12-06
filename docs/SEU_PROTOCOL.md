# Serial Expansion Unit input contract — DNG Rust 0.3

The Windows master owns sensor connections and shares their results with clients. An ESP32 or Arduino SEU can bridge each physical serial channel to a distinct TCP or UDP endpoint. Firmware is not included in this release. This contract uses standard NMEA sentences, without a DNG-specific JSON envelope.

## Configure an input

Unlock Settings with `DNG`, open **Sensors**, and choose **Add sensor / SEU channel**. Enter a name, transport, host/bind address and port, role, priority and freshness timeout. Unit/channel labels identify the hardware source for debugging and metadata; a generated immutable source ID identifies the configured input. Save & apply starts or reconnects workers without blocking the display. Remove a channel to stop and forget it.

| Transport | DNG action | SEU action |
|---|---|---|
| TcpClient | Connect to SEU host:port; reconnect after failure | Listen and stream sentences to DNG |
| TcpListen | Listen on configured local address:port | Connect to DNG and send sentences |
| Udp | Bind local address:port, e.g. 0.0.0.0:10111 | Send datagrams to DNG's LAN address:port, or local subnet broadcast |
| Serial | Open Windows COM port at selected baud, 8N1 | Direct serial connection; no Ethernet bridge |

Use one endpoint per independently identified channel, for example GPS TCP 10111, compass TCP 10112, depth UDP 10113 and AIS TCP 10114. Multiple channels may belong to one SEU. Mixed NMEA on one endpoint is supported, but separate sources/roles are needed for independent freshness and priorities. Avoid DNG's HTTP port 8765, navigation bridge 8766, Mayara's port 6502, legacy NMEA UDP 10110 and multicast output ports 55010/55011.

TCP is an ordered byte stream: sentences may be split across reads or combined. Send ASCII sentences ending CRLF. UDP datagrams may contain one or multiple newline-delimited sentences; do not split an individual sentence across datagrams. Maximum retained TCP line buffer is 8 KiB and UDP receive buffer is 8 KiB; normal NMEA lines are much shorter. TCP listeners accept one active connection per configured input. UDP here is unicast/broadcast reception, without multicast-group subscription. Network delivery is not authenticated or encrypted; use the vessel's trusted sensor LAN.

Checksums are required. A sentence starts with `$` (navigation/sensors) or `!` (AIS), ends with `*HH`, and HH is the XOR of the body bytes. A log prefix before the sentence is accepted. DNG timestamps network receipt; firmware timestamps and arbitrary binary sensor protocols are not interpreted. AIS multipart state is separate per input and bounded. Reconfiguration invalidates old worker generations so late packets cannot update a replacement channel.

## Supported data and source roles

| Role/data | Sentences | Metadata property and units |
|---|---|---|
| Navigation | RMC, GGA, VTG | Own position, speed m/s, course degrees true |
| Compass | HDT | True heading; magnetic HDM requires an upstream variation correction |
| Depth | DPT, DBT | `depth.transducer_m`, metres; signed DPT offset retained |
| AIS | VDM/VDO 1/2/3/18/19; static name 5/24 | MMSI, position, ground motion, name |
| Auxiliary | MTW | `temperature.water_c`, Celsius |
| Auxiliary | MWV | Wind angle and speed; N/M/K speed units converted to m/s |
| Auxiliary | ROT | Turn rate in degrees/minute |
| Auxiliary | VHW | Water speed converted to m/s |
| Auxiliary | XDR U/V, C/C, P/B | `voltage.volts`, `temperature.c`, `pressure.bar` |

Mixed accepts navigation, AIS and auxiliary values; Auxiliary also accepts depth. A role filters interpretation, rather than changing the wire format. Unsupported XDR names/types do not create configurable arbitrary measurements. Multiple readings of the same property on one channel replace the previous value; give distinct sensors separate channels if they need distinct identity.

Lower priority numbers win among enabled, fresh sources; fresh backup GPS is selected when the primary goes stale/invalid. Legacy navigation inputs have priority 100 and Mayara navigation 200. Compass selection is independent of GPS source and true heading leads the GPS movement estimate. Compass freshness is capped at 5 seconds. Navigation DR begins after the last fix ages 3 seconds, so choose GPS freshness appropriately (e.g. 1–3 seconds for a frequent GPS). A stale primary timeout longer than 3 seconds can temporarily cause DR before backup selection.

Sensor health, source IDs, receipt age, valid/invalid counts and errors appear in Settings → Sensors. `Required` raises a shared alert after the input's initial freshness grace period expires. Source-specific threshold rules can target one configured ID. Unqualified measurements select the highest-priority fresh source; JSON also exposes `sourceId::property` values for diagnostics. Sensor health means checksum-valid traffic was received; individual measurement freshness is evaluated separately.

Example depth body: `SDDPT,7.5,-1.2`. Use its correctly calculated checksum. A negative offset is from the transducer to the keel: clearance is 7.5 − 1.2 = 6.3 m. A positive offset is to the waterline and configured vessel draft must be subtracted. DBT/zero-offset DPT needs an explicit transducer-to-waterline reference. Do not invent an offset to silence a warning.

## Shared state and output

Rust 0.3 uses state protocol `DNG-RUST/3`. All master and client computers must use this release. The WebSocket handshake requires `X-DNG-Protocol: DNG-RUST/3` plus the usual Bearer connection key; old display clients receive HTTP 426. Multi-radar spoke frames use a `DNG2` antenna envelope around the existing `DNG1` spoke. See NETWORK_03.md.

DNG-JSON/1 multicast adds `contacts`, `sensors`, `measurements`, `alerts` and `grounding` alongside raw `tracks`, `ais`, own ship, markers and controls. Use `contacts` to draw one associated symbol; raw streams deliberately preserve their separate observations. The existing 60 kB metadata datagram limit remains: an oversized complete snapshot is skipped and logged, not truncated. Larger installations need a later paged/fragmented output protocol or the authenticated state/WebSocket interface.


Sensor admission and rejected-value logging are documented in OPERATING_03.md. Failed readings never refresh accepted input/position timestamps.
