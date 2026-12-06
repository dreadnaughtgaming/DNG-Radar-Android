# Rust 0.3.1 — echo-only click markers

Left-click and Shift-click create markers only on a visible radar return from the selected antenna. Blank space, chart features, range rings and AIS/ARPA symbols without radar video do not create markers. Existing markers remain selectable and right-click actions remain available. Dragging still pans.

Picking uses the same transformed radar quad as rendering, with a three-logical-pixel tolerance. Masks are isolated per antenna and rejected after range changes, reconnects, or if older than one second. Position and orientation remain required for geographical markers. This change does not add automatic target tracking or distinguish a vessel from clutter.

Update every display to receive this interaction fix. Network protocol remains DNG-RUST/3 and is compatible with the 0.3.0 master. No settings reset is required.
