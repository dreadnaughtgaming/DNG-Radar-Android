# Direct Navigation & Guidance 0.4.1
Made by Jeffrey

- Demo-only, operator-accessible manual GPS latitude/longitude, shared by the server with all clients. Available in standby as well as transmit.
- Corrected floating-point range controls so synthetic video follows the selected range instead of staying at 1 NM.
- Smooth synthetic echo strength gradient: green edge, yellow middle, red centre. Live radar rendering is unchanged.
- All three Windows executables included: ServerClient, Client and Server. Use matching versions on all stations and retain the runtime folder.

Validation: 58 automated tests passed; 2 external GDAL fixture tests skipped. A running native server passed authenticated API/video checks for two range changes, persistent manual position, standby position changes and invalid latitude rejection. Windows executables cross-compiled; Windows GUI and physical HALO hardware were not exercised for this release.

Manual demo position resets when the source restarts. Demo echoes are synthetic and do not supply ARPA tracking. Windows executables remain unsigned.
