# Rust 0.3.2 — marker menu, independent measurements and antenna sweep

- Fixed marker right-click selection: choose the nearest marker and retain its identity/antenna while the pointer enters the menu or classification submenu. Share and acquisition commands carry that antenna identity.
- Removed the automatic EBL line and VRM circle from selected markers. Marker selection now highlights its symbol only.
- Added side buttons Set VRM / Set EBL. The next left-click places only that measurement, including on empty space, then returns to normal echo selection. Clear controls and cancellation are separate.
- Added independent A/B measurement state, with a sidebar view selector and controls above each pane in full-display mode.
- Added a sweep line driven by incoming antenna azimuth/bearing, ending at physical video range and scaling with chart zoom.
- Added estimated RPM from relative azimuth progression and source timestamps. Heading changes do not count as antenna rotation. Each antenna is isolated; gaps, out-of-order steps, range/reconnect changes and stale/stationary video reset or suppress the estimate.

One DNG.exe retains client, master/display and headless server roles. Update every display to obtain the UI changes. Network protocol remains DNG-RUST/3 and settings do not need resetting. The new independent measurement tools are local session display controls; existing shared markers and their derived metadata remain separate.
