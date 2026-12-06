# Direct Navigation & Guidance
Made by Jeffrey · Version 0.4.1 · Windows x64

Extract the **entire ZIP** into a new folder. Keep `runtime` beside the EXEs. No Python, CMD launcher or separate Mayara window is required. Do not copy only an EXE out of the package.

## Applications

| Application | Function |
|---|---|
| ServerClient.exe | Combined radar server and local operations display. |
| Client.exe | Remote operations display; authorized clients can control the server's radars. |
| Server.exe | Headless radar server, operated and configured through Client. Its console shows startup information; Ctrl+C stops it. |

Run either ServerClient or Server on the server computer, not both simultaneously. Run Client on additional stations. Server is a console application, not an installed Windows service.

Existing server configuration stays in `%LOCALAPPDATA%\DirectNavigationGuidanceRust\config.json`. Client configuration is separate in the `Client` subfolder. Back up existing settings before upgrading and use 0.4.1 on all stations.

For a new headless server, start Server.exe once. Its generated connection key is stored in the server configuration file. A maintainer copies that key to authorized clients. In Client, open Settings / Connection, unlock maintenance, enter the server URL (for example `http://192.168.1.20:8765`) and key, then **Save connection and load server setup**. Maintenance tabs then edit server settings remotely. Bind-address changes require a server restart. Use a controlled navigation network; this release's HTTP/WebSocket connection is not encrypted.

In maintenance Connection, enable **Start bundled Mayara server**, select its network adapter if needed, and save. **Force restart Mayara** is available there. Logs have separate stdout/stderr channels. Clients show `Remote / …` server channels, refreshed every three seconds. Display charts are local files on each display computer. Grounding ENC paths refer to the server's filesystem.

## Operator functions

- **Alerts** or **Review alerts** opens its own resizable review window without a password. Acknowledgement does not disable the underlying condition.
- **Readings / contacts** shows accepted sensor readings and AIS/ARPA association actions without a password.
- Chart loading/display, logs, radar controls, measurements and contact marking are available to operators. Connection setup, sensor input configuration, validation limits, vessel geometry, alert thresholds, automatic-association parameters and multicast setup require maintenance access. The password is not displayed on startup.
- **F11** and **Full display** switch full-screen mode while retaining the radar controls. Escape exits full screen.
- **Control this radar** selects the antenna controlled by the left panel. The selected button is highlighted and the panel names that antenna. With one antenna, it is already selected.
- Dual view can show two antennas or one antenna with independent zoom/chart visibility.
- **Range rings** shows labelled distances: metres below one nautical mile, NM above.
- **Set VRM** or **Set EBL**, then click to place that measurement independently. Ordinary clicks do not change them.

## Tracking a selected echo

Click a fresh radar echo to create a local marker and request ARPA acquisition; Shift-click shares it. If a reported track is already close to the selected echo it can be attached directly. Right-click selects the marker and opens sharing, classification, acquisition retry and explicit ARPA-attachment actions.

Labels show **ACQUIRING**, **TRACKING**, **AMBIGUOUS**, **FAILED**, **NOT ACQUIRED** or **LOST**. Mayara acknowledges requests before assigning real target IDs. DNG waits for a uniquely matching new target and two distinct fresh reports before linking. It does not treat Mayara's placeholder ID 0 as a track. Ambiguous candidates are not chosen automatically. Confirm identity before explicitly attaching a reported track. Acquisition times out after 30 seconds; antenna-session changes invalidate links. Lost markers hold their last accepted position and show LOST.

Tracking needs suitable fresh echoes, navigation/orientation data and Mayara ARPA tracking. Clicking alone cannot guarantee target detection. Physical HALO hardware has not been tested for this release.

## Validation

Maintenance / Validation has separate labels and editable number boxes. Add an enabled rule, choose its source (`*` means all) and property, and enable minimum and/or maximum bounds. Recognized properties cover GPS latitude/longitude, position jumps, ground/water/wind speed, heading/course, depth, voltage, temperature, pressure, turn rate and radar target bearing/range. Optional checks cover rate of change, frozen readings and disagreement with a trusted reference.

Use latitude/longitude scalar properties for geographic bounds. The position-pair property uses rate or disagreement checks. A failed reading cannot update accepted navigation, tracks or sensor baselines. NMEA sentences and target objects are validated transactionally. Configure a sensor/SEU input under Sensors before expecting readings; adding a validation rule does not implement an unsupported sensor protocol.

Heartbeat, Validation, Plausibility, Integrity and Failed checks each have one diagnostic tab. Application log channels are separate.

## Grounding advisory

A maintainer enters draft, beam, length, minimum clearance, turn-radius allowance, maximum expected speed, CCRP distance forward from stern and GPS antenna offsets. Positive offsets are forward/starboard of CCRP; negative offsets are aft/port. Set look-ahead time and optionally a fresh accepted speed-reading property. Blank uses GPS ground speed; `speed.water_mps` selects water speed; `source-id::speed.water_mps` selects a particular source.

Operators can enable/disable the configured advisory from the right panel without a maintenance password. With valid position, direction, speed and geometry, a rectangle at rest extends into a widening trapezoid as speed rises. Reach includes hull length plus speed × look-ahead time. Forward width adds a speed-scaled turn-radius allowance. This is an advisory envelope, not a hydrodynamic turning-circle prediction.

The outline is distinct from verified chart-depth assessment. ENC look-ahead requires a valid S-57 .000 chart, confirmed datum/water level and fresh measured GPS ground motion. Unknown coverage, missing references or DR are never reported as verified clear. Raster/MBTiles imagery alone cannot provide depth-area checking. GPS-gap location retention and short-term DR remain available for display continuity.

## Windows trust

The EXEs include application icons, product/version information and a normal-user manifest. Runtime files are distributed openly and hash checked, replacing embedded executable extraction at startup. These changes do not constitute Authenticode signing. This release is **unsigned**; SmartScreen or Defender may still warn or block it. Do not disable Defender to install it. Trusted signing and investigation of a specific Defender detection are separate release steps.

Automated and simulated integration checks are described in Release_Notes.md. Windows binaries were cross-compiled; Windows execution, Defender testing, physical radar/depth hardware and sea trials were not performed here.

## Demo GPS and echo display

With the synthetic source enabled, open **Demo GPS location** under **OWN SHIP** on the right. Enter latitude and longitude in decimal degrees (negative for south/west), then click **Apply demo position**. These controls need no maintenance password. The server applies the position to all connected displays, including while the synthetic radar is in standby. Coordinates remain for this demo session; restarting the source returns to 52° N, 4° E. Live mode does not allow this override.

Changing radar range now changes the synthetic video range as well. Demo targets retain their relative positions within the selected range, so the synthetic scene expands or contracts geographically with it. Chart zoom remains independently adjustable. The display fills over the next synthetic sweep.

Demo echoes have green edges, yellow middle areas and red centres. Colours represent synthetic echo intensity, not classification or danger. Live radar colours are unchanged.
