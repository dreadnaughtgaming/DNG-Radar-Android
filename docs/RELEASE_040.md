# Version 0.4.0
Direct Navigation & Guidance — made by Jeffrey.

## Changes

- Three applications: ServerClient, Client and Server; no startup role chooser. Remote maintenance and remote server/Mayara logs are available from Client. Operator commands no longer include a maintenance password.
- Customer-facing branding and version information; startup password hint and development-roadmap text removed.
- Independent unlocked alert review and readings/contacts windows; maintenance settings resize. F11 retains controls. Selected control antenna is highlighted and named. Range rings carry distance labels.
- Echo selection requests acquisition. Automatic linking waits for a unique new reported target and two fresh reports. Placeholder target ID 0 is not used. Ambiguous, failed, timed-out and lost states are visible. Explicit operator attachment is available. Shared tracked markers follow on clients.
- Separate validation labels and numeric fields. Source/property-specific min/max checks include GPS coordinates, depth and other recognized sensors. Rejected transactions leave accepted baselines unchanged. Duplicate log categories removed.
- Speed-dependent grounding outline with vessel length, beam, turn radius, speed limit and CCRP/GPS offsets. Operator arming is unlocked after maintenance setup. Outline availability is separate from ENC assessment; unknown data is never shown as verified clear.
- Windows product/description/version/icon resources and asInvoker manifest. Shared, hash-checked Mayara/GDAL runtime files replace executable self-extraction. No Defender exclusions or signature bypasses are used.

## Verification

56 automated tests passed; two tests requiring external GDAL fixtures were skipped. Tests include marker context selection, independent VRM/EBL placement, ring labels, unlocked review, acquisition ambiguity/timeouts/session changes, transactional GPS/depth bounds and envelope geometry/freshness.

The integration fixture runs two synthetic Mayara-compatible radar APIs and two real Rust clients. It verifies antenna isolation, physical-command routing, simultaneous video, remote maintenance authorization/persistence, moving-track following, explicit attachment and operator grounding/alert actions. Evidence is included in the source archive.

Windows x64 binaries were cross-compiled and their resources inspected. No physical HALO/SEU/depth sensor, live sea trial, Windows execution or Defender scan was performed. An earlier rendering of the interface was inspected during development; recovered source was checked again through automated tests.

## Remaining limitations

This release has no trusted Authenticode signature. A signing identity/certificate was not supplied. Product metadata alone does not establish publisher trust, and even signing does not guarantee immediate SmartScreen reputation. Defender malware detections need the actual detection name and affected file for investigation.

S-57 display uses basic geographic styling, not full S-52 portrayal. S-63 and vector PBF MBTiles are unsupported. Each display loads one chart source at a time. Tactical acquisition zones, route planning and the proposed drone profile are not added in this release.

References:
- https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation
- https://learn.microsoft.com/en-us/defender-xdr/developer-faq
- https://github.com/MarineYachtRadar/mayara-server/blob/v3.14.0/src/bin/mayara-server/web/signalk/v2.rs
