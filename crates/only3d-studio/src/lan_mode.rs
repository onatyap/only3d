//! How to let only3d start prints on a Bambu Lab printer: LAN Only mode, then Developer Mode, on
//! the printer's own screen, for each model family.
//!
//! Since Bambu's 2025 firmware ("Authorization Control"), a printer in cloud mode, or in LAN Only
//! mode with Developer Mode off, accepts print starts, pause, stop and G-code only when Bambu's
//! own apps sign them. It refuses only3d's with err_code 84033543 and raises alert
//! `0500_0500_0001_0007`; status, the camera and the lights keep working. Developer Mode, which
//! appears once LAN Only is on, lifts that.
//!
//! The menu paths come from the H2D (checked on the printer, 2026-11-15) and from published
//! guides for the other families (SimplyPrint's help centre, May 2026, and others), which name
//! the menu differently between firmware versions: both names are given where they differ.

use serde::Serialize;

/// The models a family covers, the menu path, and the first firmware with Developer Mode.
struct Family {
    models: &'static [&'static str],
    label: &'static str,
    /// The screen: "touchscreen", or the P1's small screen and dial.
    screen: &'static str,
    /// Where LAN Only mode and Developer Mode are.
    menu: &'static str,
    /// The first firmware with Developer Mode (older firmware has no authorization to lift).
    firmware: Option<&'static str>,
    /// Anything special about the steps on this family.
    note: Option<&'static str>,
    /// What LAN Only costs on this family besides what it costs on every printer.
    cost: Option<&'static str>,
    /// only3d checked these steps on the printer.
    checked: bool,
}

const FAMILIES: &[Family] = &[
    Family {
        models: &["H2D", "H2D Pro", "H2S", "H2C", "H3C"],
        label: "H2 series",
        screen: "touchscreen",
        menu: "Settings ▸ Network (some firmware names it \"LAN Mode\")",
        firmware: Some("01.01.00.01 on the H2D"),
        note: None,
        cost: Some("Print files go to a USB flash drive in the top port, as they do from Bambu Studio over the network."),
        checked: true,
    },
    Family {
        models: &["P2S", "X2D"],
        label: "P2S and X2D",
        screen: "touchscreen",
        menu: "Settings ▸ Network (some firmware names it \"LAN Mode\")",
        firmware: None,
        note: Some("Developer Mode is there from the first firmware."),
        cost: None,
        checked: false,
    },
    Family {
        models: &["X1C", "X1", "X1E"],
        label: "X1 series",
        screen: "touchscreen",
        menu: "Settings ▸ Network (on some firmware: Settings ▸ LAN Mode)",
        firmware: Some("01.08.03.00"),
        note: None,
        cost: None,
        checked: false,
    },
    Family {
        models: &["P1S", "P1P"],
        label: "P1 series",
        screen: "screen and dial",
        menu: "Settings ▸ WLAN (Network); Developer Mode is further down the same page",
        firmware: Some("01.08.02.00"),
        note: None,
        cost: Some("Print files go to a microSD card, which must be in the printer: without one, nothing can be sent over the network."),
        checked: false,
    },
    Family {
        models: &["A1", "A1 mini", "A2L"],
        label: "A1 series",
        screen: "touchscreen",
        menu: "Settings ▸ WLAN (Network)",
        firmware: Some("01.05.00.00"),
        note: Some("The access code shows only once LAN Only is on; if it reads all zeros, turn LAN Only off and on again."),
        cost: Some("Print files go to a microSD card, which must be in the printer: without one, nothing can be sent over the network."),
        checked: false,
    },
];

/// The steps for one printer.
#[derive(Clone, Debug, Serialize)]
pub struct Guide {
    /// "H2D", or "your printer" when the model isn't known.
    pub model: String,
    pub family: String,
    pub steps: Vec<String>,
    /// What LAN Only and Developer Mode bring.
    pub gains: Vec<String>,
    /// What they cost.
    pub costs: Vec<String>,
    /// The other way: print from Bambu Studio, nothing changed on the printer.
    pub alternative: String,
    /// only3d checked these steps on this family.
    pub checked: bool,
}

/// "H2D" for "Bambu Lab H2D" or a machine preset's "Bambu Lab H2D 0.4 nozzle".
fn short_name(model: &str) -> &str {
    let m = model.trim().trim_start_matches("Bambu Lab ").trim();
    match m.rsplit_once(' ') {
        Some((head, "nozzle")) => head.rsplit_once(' ').map(|(h, _)| h).unwrap_or(head),
        _ => m,
    }
}

fn family(model: Option<&str>) -> Option<&'static Family> {
    let m = short_name(model?);
    let m = match m {
        "X1 Carbon" => "X1C",
        "A1MINI" => "A1 mini",
        "H2DPRO" => "H2D Pro",
        m => m,
    };
    FAMILIES.iter().find(|f| f.models.iter().any(|x| x.eq_ignore_ascii_case(m)))
}

/// The steps for `model` ("Bambu Lab H2D", "P1S"…; any family's when it isn't known).
pub fn guide(model: Option<&str>) -> Guide {
    let f = family(model);
    let name = model.map(|m| short_name(m).to_string()).filter(|m| !m.is_empty()).unwrap_or_else(|| "your printer".into());
    let menu = f.map(|f| f.menu).unwrap_or("Settings ▸ Network (or WLAN, or LAN Mode, depending on the model)");
    let mut steps = vec![
        format!("On the {}'s {}, open {menu}.", name, f.map(|f| f.screen).unwrap_or("screen")),
        "Turn on LAN Only Mode and confirm. Developer Mode appears once it is on.".to_string(),
        "Turn on Developer Mode and confirm.".to_string(),
        "Check the access code on the same page. If it changed, give only3d the new one (Printer ▸ Add Printer in the window; agents: printer_add with the name and the new access_code).".to_string(),
        "Clear the alert 0500_0500_0001_0007 on the printer's screen if it is still there, then start the print again.".to_string(),
    ];
    if let Some(fw) = f.and_then(|f| f.firmware) {
        steps.push(format!("No Developer Mode switch? It came with firmware {fw}; older firmware needs only LAN Only Mode."));
    }
    if let Some(n) = f.and_then(|f| f.note) {
        steps.push(n.to_string());
    }
    Guide {
        model: name,
        family: f.map(|f| f.label).unwrap_or("Bambu Lab").to_string(),
        steps,
        gains: vec![
            "only3d and your agents can start, pause and stop prints, and send the plate exactly as only3d sliced it (gyroid infill, Arachne walls).".into(),
            "Printing, status and the camera run over your own network only: they keep working without internet or Bambu's servers, and nothing about your prints passes through Bambu's cloud.".into(),
            "Bambu Studio and OrcaSlicer still print over your network: add the printer there with its IP address and access code.".into(),
        ],
        costs: {
            let mut c: Vec<String> = vec![
                "The Bambu Handy app and printing from away (Bambu's cloud) stop working while LAN Only is on.".into(),
                "Firmware updates through the Handy app stop: update from a card, or turn LAN Only off for the update.".into(),
                "With Developer Mode, any app on your network that has the access code can control the printer, as only3d does: keep the code to yourself.".into(),
            ];
            c.extend(f.and_then(|f| f.cost).map(str::to_string));
            c.push("Turning LAN Only off again puts it all back.".into());
            c
        },
        alternative: "Leave the printer as it is and print this plate from Bambu Studio: export it as a .gcode.3mf with open: true (only3d's slice, as checked), then press Print plate there.".into(),
        checked: f.is_some_and(|f| f.checked),
    }
}

impl Guide {
    pub fn text(&self) -> String {
        let steps: Vec<String> = self.steps.iter().enumerate().map(|(i, s)| format!("{}. {s}", i + 1)).collect();
        format!(
            "To start prints from only3d on the {} ({}), turn on LAN Only Mode and then Developer Mode:\n{}\nWhat you gain:\n{}\nWhat you give up:\n{}\nOr: {}{}",
            self.model,
            self.family,
            steps.join("\n"),
            self.gains.iter().map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n"),
            self.costs.iter().map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n"),
            self.alternative,
            if self.checked { "" } else { "\n(Menu names differ between firmware versions; the printer's own screen is the guide.)" }
        )
    }

    /// One paragraph for an error's hint.
    pub fn hint(&self) -> String {
        format!(
            "Tell the user the two ways. (1) Print from Bambu Studio, nothing changed on the printer: export {{\"path\": \"<name>.gcode.3mf\", \"open\": true}}, then Print plate there. (2) Let only3d print: on the {} open {}, turn on LAN Only Mode, then Developer Mode (the Handy app and cloud printing stop; Bambu Studio keeps working over the network). printer_lan_mode gives the full steps; printer_lan_mode with check: true confirms it worked.",
            self.model,
            family(Some(&self.model)).map(|f| f.menu).unwrap_or("Settings ▸ Network")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bambu_model_has_its_steps() {
        for m in only3d_bambu::models::MODELS {
            assert!(family(Some(m.name)).is_some(), "{} has no LAN Only steps", m.name);
            assert!(family(Some(m.short)).is_some(), "{}", m.short);
        }
        let h2d = guide(Some("Bambu Lab H2D"));
        assert_eq!(h2d.model, "H2D");
        assert!(h2d.checked);
        assert!(h2d.text().contains("Settings ▸ Network") && h2d.text().contains("Developer Mode"));
        let p1s = guide(Some("P1S"));
        assert!(p1s.text().contains("WLAN") && p1s.text().contains("01.08.02.00") && p1s.text().contains("Menu names differ"));
        // both sides, with the P1's own cost (the microSD card) among the costs, not the steps
        assert!(p1s.gains.iter().any(|g| g.contains("start, pause and stop")) && p1s.gains.iter().any(|g| g.contains("without internet")));
        assert!(p1s.costs.iter().any(|c| c.contains("Handy")) && p1s.costs.iter().any(|c| c.contains("microSD")));
        assert!(!p1s.steps.iter().any(|s| s.contains("microSD")));
        assert!(p1s.text().contains("What you gain:") && p1s.text().contains("What you give up:"));
        assert_eq!(guide(Some("Bambu Lab H2D 0.4 nozzle")).model, "H2D");
        assert!(guide(Some("Bambu Lab H2D 0.4 nozzle")).checked, "a machine preset's name finds its family");
        let unknown = guide(None);
        assert_eq!(unknown.model, "your printer");
        assert!(unknown.hint().contains("export"));
    }
}
