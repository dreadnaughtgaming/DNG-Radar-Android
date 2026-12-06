# Direct Navigation & Guidance · 0.5.0
Made by Jeffrey · Windows x64

- **Appearance**: choose Bridge blue, Daylight or Night amber with maintenance access. The theme is kept locally on that display when it restarts.
- **Access**: operators retain chart, radar, measurement, reading and alert-review controls. Logs, sensors, input/output configuration and setup are protected. Closing Settings or returning to Operator locks maintenance. Remote diagnostic requests require both the client connection key and the maintenance password.
- **Logs**: each diagnostic category has one tab. Application channels have a separate chooser. Select Server or This display when viewing application logs from a client. The operational HTTP/WebSocket state and multicast metadata do not carry the diagnostic journal.
- **Dual view**: each pane offers modes announced by its selected Mayara source. Low visibility is a local presentation setting. Bird is a factory radar mode and does not identify drones.
- **Range**: the UI and server both enforce the model ceiling and available steps. HALO24 is capped at 48 NM, lower reported limits take priority, and two identified channels on one HALO24 both in Bird mode are capped at 24 NM.

**Upgrade**: extract the complete Windows ZIP and update every station. Keep the runtime folder. Existing connection keys and configuration can remain in place. An integration that used the retired operational `quality` field must use the protected `/api/diagnostics` endpoint for this data.

**Verification**: Rust UI and logic tests cover persistent themes, locking and relocking, unique categories, independent display options, range ceilings and mode selection. A headless server and two Rust clients against simulated Mayara sources verified independent modes, shared controls, video, range rejection and restricted diagnostics. These tests did not exercise a physical HALO24 or a native Windows GUI. The Windows executables are unsigned.
