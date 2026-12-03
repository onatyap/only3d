# Letting only3d start prints on a Bambu Lab printer

Since Bambu's 2025 firmware ("Authorization Control"), a Bambu printer starts prints, pauses,
stops and runs G-code only when Bambu's own apps sign the command, unless it is in **LAN Only
mode with Developer Mode on**. Without them only3d still shows the printer's status, camera and
alerts, but the printer refuses a print start: it stays idle and shows alert
`0500_0500_0001_0007`. only3d says so before you approve a print once it has seen that alert,
and its print dialog shows the steps below for your model.

You don't have to change the printer. You can also **print from Bambu Studio**: in the print
dialog choose *Open in Bambu Studio* (agents: `export` with a `.gcode.3mf` path and
`open: true`). Bambu Studio opens the plate sliced as only3d sliced it, gyroid infill and
Arachne walls included; press *Print plate* there.

## The steps

On the printer's own screen:

1. Open the network settings (the menu for your model is in the table).
2. Turn on **LAN Only Mode** and confirm. **Developer Mode** appears once it is on.
3. Turn on **Developer Mode** and confirm.
4. Check the **access code** on the same page. If it changed, give only3d the new one
   (Printer ▸ Add Printer; agents: `printer_add` with the printer's name and the new
   `access_code`).
5. Clear alert `0500_0500_0001_0007` on the printer's screen if it is still there, and start
   the print again. In the print dialog, *I've turned them on: check* (agents:
   `printer_lan_mode` with `check: true`) connects again and says what it can see.

| Models | Screen | Menu | First firmware with Developer Mode | Checked by only3d |
|---|---|---|---|---|
| H2D, H2D Pro, H2S, H2C, H3C | touchscreen | Settings ▸ Network (some firmware: "LAN Mode") | 01.01.00.01 on the H2D | ✅ on the H2D (2026-11-15) |
| P2S, X2D | touchscreen | Settings ▸ Network (some firmware: "LAN Mode") | from the first firmware | not yet |
| X1 Carbon, X1, X1E | touchscreen | Settings ▸ Network (some firmware: Settings ▸ LAN Mode) | 01.08.03.00 | not yet |
| P1S, P1P | screen and dial | Settings ▸ WLAN (Network); Developer Mode is further down the page | 01.08.02.00 | not yet |
| A1, A1 mini, A2L | touchscreen | Settings ▸ WLAN (Network) | 01.05.00.00 | not yet |

Firmware older than the version in the table has no Developer Mode and no authorization to lift:
LAN Only mode alone is enough there. Menu names differ between firmware versions, so the
printer's own screen is the guide; the paths for models only3d hasn't checked come from
published guides (SimplyPrint's help centre, May 2026, and others).

Notes by model:

- **P1 series:** file uploads in LAN Only mode need a microSD card in the printer.
- **A1 series:** the access code shows only once LAN Only is on; if it reads all zeros, turn LAN
  Only off and on again. Uploads need a microSD card.
- **H2 series:** uploads need a USB flash drive in the top port.

## What changes

- The Bambu Handy app and printing from away (Bambu's cloud) stop working while LAN Only is on.
- Bambu Studio still prints over your network: add the printer there with its IP address and
  access code.
- Firmware updates come from Bambu Studio over the network or from a card, not the Handy app;
  or turn LAN Only off for the update.
- Any app on your network that has the access code can control the printer, as only3d does.

Turning LAN Only off again puts everything back.
