# Direct Navigation & Guidance
Made by Jeffrey · Version 0.5.0 · Windows x64

Extract the **entire ZIP** into a new folder. Keep `runtime` beside the EXEs. No Python, CMD launcher or separate Mayara window is required. Do not copy only an EXE out of the package.

## Applications

| Application | Function |
|---|---|
| ServerClient.exe | Combined radar server and local operations display. |
| Client.exe | Remote operations display; authorized clients can control the server's radars. |
| Server.exe | Headless radar server, operated and configured through Client. Its console shows startup information; Ctrl+C stops it. |

Run either ServerClient or Server on the server computer, not both simultaneously. Run Client on additional stations. Server is a console application, not an installed Windows service.

Existing server configuration stays in `%LOCALAPPDATA%\DirectNavigationGuidanceRust\config.json`. Client configuration is separate in the `Client` subfolder. Back up existing settings before upgrading and use 0.5.0 on all stations.

For a new headless server, start Server.exe once. Its generated connection key is stored in the server configuration file. A maintainer copies that key to authorized clients. In Client, open **Settings → Maintainer / admin**, unlock and choose **Connection**, enter the server URL (for example `http://192.168.1.20:8765`) and key, then **Save connection and load server setup**. Maintenance tabs then edit server settings remotely. Bind-address changes require a server restart. Use a controlled navigation network; this release's HTTP/WebSocket connection is not encrypted.

In maintenance Connection, enable **Start bundled Mayara server**, select its network adapter if needed, and save. **Force restart Mayara** is available there. Logs have separate stdout/stderr channels. Clients let maintainers select **Server** or **This display** in Application logs. Remote diagnostics refresh every three seconds while the unlocked Logs page is open. Display charts are local files on each display computer. Grounding ENC paths refer to the server's filesystem.

## Display theme and access

Settings opens in **Operator**. To change colours, open **Maintainer / admin**, enter the maintenance password and choose **Appearance**. Pick **Bridge blue**, **Daylight** or **Night amber**. The theme applies immediately and is remembered after restart, separately on each display. Echo intensity colours, chart colours and navigation symbols keep their usual meanings. Closing Settings, choosing Operator or selecting **Lock maintenance** locks the protected pages again.

| Operator · no maintenance password | Maintainer / admin · password required |
|---|---|
| Open a local chart, review accepted readings, review and acknowledge alerts | Set the display theme, connection details and Mayara service options |
| Use radar range, gain, sea, rain, power and supported factory modes | Add sensors, configure COM/SEU/network inputs, validation rules and multicast outputs |
| Place VRM/EBL, mark echoes and operate the configured grounding advisory | Review application/diagnostic logs and change alert, grounding or association settings |

## HALO24 in dual view

1. Enable **Dual view**. In the source selectors, choose Mayara's HALO24 A in one pane and HALO24 B in the other. The pane's “View A/B” label is just its screen position. It is possible for both panes to be looking at the same source.
2. On pane A, enable **Low visibility** to dim the chart, strengthen the range rings and highlight own ship. This affects that pane only. Optionally choose the manufacturer's **Harbour** mode under **Mode** for close navigation.
3. On pane B, choose **Mode → Bird** if that source reports it. This is the manufacturer's bird preset. It does not classify or identify drones. The selected mode is confirmed by the source's feedback.
4. **Control this radar** selects the source for the left-hand hardware controls. A change to that source is visible to all clients. When both panes use the same source they can have different zoom, chart visibility and Low visibility, but share physical range and mode. DNG cannot create a second independent channel if Mayara exposes only one.

HALO24's rated maximum range is **48 NM (88,896 m)**. A lower limit or shorter set of steps reported by the source takes precedence. If a known HALO24 has not reported its steps yet, the app offers provisional range requests up to that limit and displays the range the radar actually reports. An unidentified scanner with no range information is not assigned a HALO24 maximum. If both identified channels of the same HALO24 are reporting Bird mode, selectable range is capped at **24 NM**. A and B share a physical rotation speed.

Sources: [Simrad HALO24 specifications](https://www.simrad-yachting.com/en-eu/simrad/type/radar/halo24simrad24radar/) and [Simrad NSSevo3S operator manual, “Modes in dual ranges”](https://softwaredownloads.navico.com/Simrad/SimradYachting_Software%20-%20Copy/Downloads/nssevo3/NSSevo3S_OM_EN_002_w.pdf).

## Operator functions

- **Alerts** or **Review alerts** opens its own resizable review window without a password. Acknowledgement does not disable the underlying condition.
- **Readings / contacts** shows accepted sensor readings and AIS/ARPA association actions without a password.
- Chart loading/display, radar controls, measurements and contact marking are available to operators. Connection setup, sensor input configuration, validation limits, vessel geometry, alert thresholds, automatic-association parameters and multicast setup require maintenance access. The password is not displayed on startup.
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

**Maintainer / admin → Sensor rules** has separate labels and editable number boxes. Add an enabled rule, choose its source (`*` means all) and property, and enable minimum and/or maximum bounds. Recognized properties cover GPS latitude/longitude, position jumps, ground/water/wind speed, heading/course, depth, voltage, temperature, pressure, turn rate and radar target bearing/range. Optional checks cover rate of change, frozen readings and disagreement with a trusted reference.

Use latitude/longitude scalar properties for geographic bounds. The position-pair property uses rate or disagreement checks. A failed reading cannot update accepted navigation, tracks or sensor baselines. NMEA sentences and target objects are validated transactionally. Configure a sensor/SEU input under Sensors before expecting readings; adding a validation rule does not implement an unsupported sensor protocol.

Open **Maintainer / admin → Logs**. Application, Heartbeat, Validation, Plausibility, Integrity and Failed checks each appear once. The Application page lists ordinary channels only. Failed checks collects rejected events from all categories; a failure remains visible in its own category too.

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
