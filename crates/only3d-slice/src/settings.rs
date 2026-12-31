//! Slice settings: the ~40 knobs that decide 95% of print outcomes. Defaults mirror Bambu
//! Studio's "0.20mm Standard @BBL H2D" process with "Bambu PLA Basic @BBL H2D" on a 0.4 nozzle.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum InfillPattern {
    /// Two crossing line directions every layer (Bambu default).
    #[default]
    Grid,
    /// One direction per layer, alternating 90°.
    Rectilinear,
    /// Concentric rings following the walls.
    Concentric,
    /// Waves that change with height (a gyroid surface): about as strong every way, and the
    /// usual choice where the infill shows through.
    Gyroid,
    /// One unbroken space-filling curve of right-angle turns, the same on every layer
    /// (Bambu Studio's `hilbertcurve`). A surface texture more than a structure.
    #[serde(alias = "hilbertcurve", alias = "hilbert")]
    HilbertCurve,
    /// Thin trees that grow from the walls only where something above needs holding up
    /// (Bambu Studio's `lightning`): the least filament under a top surface. With no top
    /// layers the branches cover the open top, a scattered, grass-like texture.
    Lightning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum WallGenerator {
    /// Loops of one width at fixed insets (Bambu's default).
    #[default]
    Classic,
    /// Walls whose width varies to fill thin parts and the gaps between walls.
    Arachne,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum SeamPosition {
    /// Line the seam up at the back of the part (cleanest look).
    #[default]
    Rear,
    /// Start each loop where the nozzle already is (fastest).
    Nearest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum WallOrder {
    /// Inner walls first, then the outer wall (best dimensional accuracy on overhangs; Bambu default).
    #[default]
    InnerOuter,
    OuterInner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
pub enum FuzzySkin {
    #[default]
    #[serde(rename = "none")]
    None,
    /// The outer wall of each part's outside contour (Bambu's "Contour").
    #[serde(rename = "external")]
    External,
    /// The outer wall of contours and holes (Bambu's "Contour and hole").
    #[serde(rename = "all")]
    All,
    /// Every wall loop, contours and holes (Bambu's "All walls").
    #[serde(rename = "allwalls")]
    AllWalls,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum SupportType {
    /// Straight columns under the overhangs, filled with lines (Bambu's "normal").
    Normal,
    /// Branches from small tips under the overhangs that merge on their way down (Bambu's
    /// default "tree").
    #[default]
    Tree,
}

/// The firmware a printer runs, which decides how some commands are written (Bambu Studio's and
/// OrcaSlicer's `gcode_flavor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "lowercase")]
pub enum Flavor {
    /// Marlin 1 ("marlin"; Bambu Lab printers report this).
    #[default]
    Marlin,
    /// Marlin 2 ("marlin2"): separate print and travel accelerations.
    Marlin2,
    Klipper,
    /// RepRapFirmware (Duet).
    RepRapFirmware,
    Repetier,
    Other,
}

impl Flavor {
    /// From a profile's `gcode_flavor`.
    pub fn from_profile(s: &str) -> Flavor {
        match s {
            "marlin" => Flavor::Marlin,
            "marlin2" => Flavor::Marlin2,
            "klipper" => Flavor::Klipper,
            "reprapfirmware" => Flavor::RepRapFirmware,
            "repetier" => Flavor::Repetier,
            _ => Flavor::Other,
        }
    }
}

/// How a printer wants its G-code written. From the printer preset, not a setting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Dialect {
    pub flavor: Flavor,
    /// A Bambu Lab printer: Bambu's comment tags, spaghetti detector and filament start block.
    /// Other printers get OrcaSlicer's (`;LAYER_CHANGE`, `;TYPE:`).
    pub bambu: bool,
    /// Relative extrusion (M83); else absolute E (M82).
    pub relative_e: bool,
    /// Retract with G10/G11 (the firmware's own retraction).
    pub firmware_retraction: bool,
    /// Klipper: ACCEL_TO_DECEL as a fraction of ACCEL (`None`: left to the printer).
    pub accel_to_decel: Option<f64>,
    /// The acceleration the time estimate assumes where none is set (an acceleration of 0
    /// leaves the printer's own): the machine's printing limit.
    pub fallback_accel: f64,
    /// Where the plate's corner is in the printer's coordinates (a delta's round bed is
    /// centred on 0,0): added to every X and Y written.
    pub origin: [f64; 2],
}

impl Default for Dialect {
    fn default() -> Self {
        Dialect { flavor: Flavor::Marlin, bambu: true, relative_e: true, firmware_retraction: false, accel_to_decel: None, fallback_accel: 1000.0, origin: [0.0, 0.0] }
    }
}

/// Every value is in mm, mm/s, mm/s², °C or a 0..1 fraction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SliceSettings {
    // geometry
    pub layer_height: f64,
    pub first_layer_height: f64,
    pub nozzle_diameter: f64,
    pub filament_diameter: f64,
    pub outer_wall_width: f64,
    pub inner_wall_width: f64,
    pub infill_width: f64,
    pub solid_infill_width: f64,
    pub top_surface_width: f64,
    pub first_layer_width: f64,
    pub wall_loops: u32,
    pub top_layers: u32,
    pub bottom_layers: u32,
    /// Sparse infill density 0..1.
    pub infill_density: f64,
    pub infill_pattern: InfillPattern,
    /// Infill angle in degrees.
    pub infill_angle: f64,
    /// Overlap of infill into the innermost wall, fraction of its width.
    pub infill_wall_overlap: f64,
    pub seam: SeamPosition,
    pub wall_order: WallOrder,
    pub wall_generator: WallGenerator,
    /// Arachne: the narrowest line printed (mm); thinner parts are printed this wide.
    pub min_bead_width: f64,
    /// Arachne: parts thinner than this are left out (mm).
    pub min_feature_size: f64,
    /// Brim width (mm) around the first layer; 0 = none.
    pub brim_width: f64,
    pub brim_gap: f64,
    /// Skirt loops around the first layer (primes the nozzle); 0 = none.
    pub skirt_loops: u32,
    /// Gap between skirt and objects (mm).
    pub skirt_distance: f64,
    /// Ironing pass over top surfaces.
    pub ironing: bool,
    /// Fuzzy skin: jitter wall points sideways for a matte, textured surface that hides layer lines.
    pub fuzzy_skin: FuzzySkin,
    /// Largest sideways jitter either way (mm).
    pub fuzzy_skin_thickness: f64,
    /// Average distance between jittered points (mm); each gap is 0.75 to 1.25 times this.
    pub fuzzy_skin_point_distance: f64,
    /// Also roughen the first layer (off: it stays smooth on the plate).
    pub fuzzy_skin_first_layer: bool,

    // supports
    pub support: bool,
    pub support_type: SupportType,
    /// Overhangs flatter than this angle from horizontal (degrees) get support.
    pub support_angle: f64,
    /// Distance between support lines (mm).
    pub support_spacing: f64,
    /// Dense layers at the top of each support column.
    pub support_interface_layers: u32,
    pub support_interface_spacing: f64,
    /// Horizontal clearance between support and model (mm).
    pub support_xy_gap: f64,
    /// Empty layers between the support top and the model.
    pub support_z_gap_layers: u32,
    /// Only build support that stands on the plate.
    pub support_on_plate_only: bool,
    pub support_speed: f64,
    pub support_interface_speed: f64,
    /// Filament slot (1-based) the supports' roofs print in; 0 = the part's own. In another
    /// filament (a support material, PETG under PLA) the roof touches the part (no Z gap) with
    /// solid lines, and comes off cleanly.
    pub support_interface_filament: u32,
    /// Tree supports: steepest a branch leans from vertical (degrees).
    pub tree_branch_angle: f64,
    /// Tree supports: diameter of a branch below its tip (mm); it thickens towards the plate.
    pub tree_branch_diameter: f64,
    /// Tree supports: how fast branches thicken going down (degrees).
    pub tree_branch_diameter_angle: f64,
    /// Tree supports: diameter of a branch's tip under the part (mm).
    pub tree_tip_diameter: f64,
    /// Tree supports: distance between the tips under an overhang (mm).
    pub tree_branch_distance: f64,

    // speeds (mm/s)
    pub outer_wall_speed: f64,
    pub inner_wall_speed: f64,
    pub sparse_infill_speed: f64,
    pub solid_infill_speed: f64,
    pub top_surface_speed: f64,
    pub bridge_speed: f64,
    pub first_layer_speed: f64,
    pub first_layer_infill_speed: f64,
    pub travel_speed: f64,

    // accelerations (mm/s²)
    pub default_accel: f64,
    pub outer_wall_accel: f64,
    pub top_surface_accel: f64,
    pub first_layer_accel: f64,
    pub travel_accel: f64,
    /// Travels on the first layer.
    pub first_layer_travel_accel: f64,
    /// A short hop (under the minimum retraction travel) onto an outer wall, gentler against
    /// ringing, as Bambu Studio does; 0 = like any travel.
    pub short_travel_accel: f64,

    // filament
    pub filament_type: String,
    pub filament_density: f64,
    pub filament_cost_per_kg: f64,
    pub flow_ratio: f64,
    pub max_volumetric_speed: f64,
    pub nozzle_temp: f64,
    pub first_layer_nozzle_temp: f64,
    pub bed_temp: f64,
    pub first_layer_bed_temp: f64,
    /// Part fan range (0..1) and the layer time (s) below which it runs at max.
    pub fan_min: f64,
    pub fan_max: f64,
    pub fan_full_below_layer_time: f64,
    pub aux_fan: f64,
    /// The machine's auxiliary fans by G-code index (`M106 P<n>`): 2 for the side fan, 10 for
    /// an optional one; none on Bambu's P1P and A1 series, whose G-code never mentions them.
    /// From the printer preset, not something to set.
    #[serde(skip)]
    #[schemars(skip)]
    pub aux_fan_slots: Vec<u32>,
    /// The part fan's speed (0..1) written before the start G-code, when the filament keeps
    /// the fan off for the first layers (`None`: Bambu writes nothing there). From the presets.
    #[serde(skip)]
    #[schemars(skip)]
    pub start_part_fan: Option<f64>,
    /// How this printer wants its G-code written. From the printer preset, not something to set.
    #[serde(skip)]
    #[schemars(skip)]
    pub dialect: Dialect,
    /// Where supports may go on the plate, [x0, y0, x1, y1] (the reach of the nozzle printing
    /// them). From the printer, not something to set.
    #[serde(skip)]
    #[schemars(skip)]
    pub support_area: Option<[f64; 4]>,
    pub fan_off_first_layers: u32,
    /// Slow down so each layer takes at least this long (s), never below `min_print_speed`.
    pub min_layer_time: f64,
    pub min_print_speed: f64,

    // retraction / travel
    pub retract_length: f64,
    pub retract_speed: f64,
    pub deretract_speed: f64,
    pub retract_min_travel: f64,
    pub z_hop: f64,
    pub wipe_distance: f64,
    /// Travel around holes and notches along their walls instead of across them (Bambu Studio's
    /// `reduce_crossing_wall`).
    pub avoid_crossing_walls: bool,
    /// Fill solid where the walls of the layers above or below do not sit over this layer's
    /// walls, so a sloped surface keeps a full shell (Bambu Studio's
    /// `ensure_vertical_shell_thickness`).
    pub ensure_vertical_shell_thickness: bool,
    /// Speed of the loops that fill behind a slope (mm/s; Bambu Studio's `vertical_shell_speed`,
    /// 80% of the internal solid infill there).
    pub vertical_shell_speed: f64,
    /// Slow walls down where they hang over the layer below (Bambu Studio's
    /// `enable_overhang_speed`).
    pub overhang_slowdown: bool,
    /// Wall speeds (mm/s) by how much of the line's width has nothing under it: 10–25%, 25–50%,
    /// 50–75%, 75–100%, and all of it. 0 = no slowdown for that band (Bambu Studio's
    /// `overhang_1_4_speed` … `overhang_4_4_speed`, `overhang_totally_speed`).
    pub overhang_speeds: [f64; 5],
    /// The most a detour may add to a travel, mm; a longer one goes straight. 0 = no limit
    /// (Bambu Studio's `max_travel_detour_distance`).
    pub max_travel_detour: f64,

    /// 0 = left nozzle, 1 = right nozzle (H2D).
    pub extruder: u32,
}

impl Default for SliceSettings {
    fn default() -> Self {
        SliceSettings {
            layer_height: 0.2,
            first_layer_height: 0.2,
            nozzle_diameter: 0.4,
            filament_diameter: 1.75,
            outer_wall_width: 0.42,
            inner_wall_width: 0.45,
            infill_width: 0.45,
            solid_infill_width: 0.42,
            top_surface_width: 0.42,
            first_layer_width: 0.5,
            wall_loops: 2,
            top_layers: 5,
            bottom_layers: 3,
            infill_density: 0.15,
            infill_pattern: InfillPattern::Grid,
            infill_angle: 45.0,
            infill_wall_overlap: 0.15,
            seam: SeamPosition::Rear,
            wall_order: WallOrder::InnerOuter,
            wall_generator: WallGenerator::Classic,
            min_bead_width: 0.34,
            min_feature_size: 0.1,
            brim_width: 0.0,
            brim_gap: 0.1,
            skirt_loops: 0,
            skirt_distance: 3.0,
            ironing: false,
            fuzzy_skin: FuzzySkin::None,
            fuzzy_skin_thickness: 0.3,
            fuzzy_skin_point_distance: 0.8,
            fuzzy_skin_first_layer: false,
            support: false,
            support_type: SupportType::Tree,
            support_angle: 30.0,
            support_spacing: 2.5,
            support_interface_layers: 2,
            support_interface_spacing: 0.5,
            support_xy_gap: 0.35,
            support_z_gap_layers: 1,
            support_on_plate_only: false,
            support_speed: 150.0,
            support_interface_speed: 80.0,
            support_interface_filament: 0,
            tree_branch_angle: 45.0,
            tree_branch_diameter: 2.0,
            tree_branch_diameter_angle: 5.0,
            tree_tip_diameter: 0.8,
            tree_branch_distance: 5.0,
            outer_wall_speed: 200.0,
            inner_wall_speed: 300.0,
            sparse_infill_speed: 350.0,
            solid_infill_speed: 250.0,
            top_surface_speed: 200.0,
            bridge_speed: 50.0,
            first_layer_speed: 50.0,
            first_layer_infill_speed: 105.0,
            travel_speed: 1000.0,
            default_accel: 8000.0,
            outer_wall_accel: 5000.0,
            top_surface_accel: 2000.0,
            first_layer_accel: 500.0,
            travel_accel: 10000.0,
            first_layer_travel_accel: 6000.0,
            short_travel_accel: 250.0,
            filament_type: "PLA".into(),
            filament_density: 1.26,
            filament_cost_per_kg: 15.99,
            flow_ratio: 0.98,
            max_volumetric_speed: 25.0,
            nozzle_temp: 220.0,
            first_layer_nozzle_temp: 220.0,
            bed_temp: 55.0,
            first_layer_bed_temp: 55.0,
            fan_min: 0.6,
            fan_max: 0.8,
            fan_full_below_layer_time: 100.0,
            aux_fan: 0.75,
            aux_fan_slots: vec![2],
            start_part_fan: Some(0.0),
            dialect: Dialect::default(),
            support_area: None,
            fan_off_first_layers: 1,
            min_layer_time: 4.0,
            min_print_speed: 20.0,
            retract_length: 0.4,
            retract_speed: 30.0,
            deretract_speed: 30.0,
            retract_min_travel: 1.0,
            z_hop: 0.4,
            wipe_distance: 1.0,
            avoid_crossing_walls: false,
            ensure_vertical_shell_thickness: true,
            vertical_shell_speed: 200.0,
            overhang_slowdown: true,
            overhang_speeds: [0.0, 50.0, 30.0, 10.0, 10.0],
            max_travel_detour: 0.0,
            extruder: 1,
        }
    }
}

/// The settings the slicer applies to one object (`update_object` settings). Everything else
/// (layer heights, temperatures, cooling, retraction, accelerations, skirt, the filament and
/// machine) belongs to the whole plate: `set_process`.
pub const PER_OBJECT: &[&str] = &[
    "outer_wall_width",
    "inner_wall_width",
    "infill_width",
    "solid_infill_width",
    "top_surface_width",
    "first_layer_width",
    "wall_loops",
    "top_layers",
    "bottom_layers",
    "infill_density",
    "infill_pattern",
    "infill_angle",
    "infill_wall_overlap",
    "seam",
    "wall_order",
    "wall_generator",
    "min_bead_width",
    "min_feature_size",
    "brim_width",
    "brim_gap",
    "ironing",
    "fuzzy_skin",
    "fuzzy_skin_thickness",
    "fuzzy_skin_point_distance",
    "fuzzy_skin_first_layer",
    "support",
    "support_angle",
    "support_spacing",
    "support_interface_layers",
    "support_interface_spacing",
    "support_xy_gap",
    "support_z_gap_layers",
    "support_on_plate_only",
    "support_speed",
    "support_interface_speed",
    "outer_wall_speed",
    "inner_wall_speed",
    "sparse_infill_speed",
    "solid_infill_speed",
    "top_surface_speed",
    "bridge_speed",
    "vertical_shell_speed",
    "first_layer_speed",
    "first_layer_infill_speed",
];

/// Whether a height range of an object (`update_object` height_ranges) can set `key`: what the
/// slicer decides layer by layer. Brims, supports and the first layer belong to the whole object.
pub fn per_height(key: &str) -> bool {
    PER_OBJECT.contains(&key) && !key.starts_with("brim") && !key.starts_with("support") && !key.contains("first_layer")
}

/// Bambu Studio / OrcaSlicer names agents reach for, and what to set here instead.
pub fn bambu_alias(key: &str) -> Option<&'static str> {
    Some(match key {
        "brim_type" => "brim_width (mm; 0 = no brim, e.g. 5)",
        "brim_object_gap" => "brim_gap",
        "sparse_infill_density" => "infill_density (a fraction, 0.15 = 15%)",
        "sparse_infill_pattern" => "infill_pattern",
        "wall_loop" | "wall_count" | "perimeters" => "wall_loops",
        "top_shell_layers" => "top_layers",
        "bottom_shell_layers" => "bottom_layers",
        "enable_support" | "support_enable" => "support",
        "support_threshold_angle" => "support_angle",
        "seam_position" => "seam",
        "reduce_crossing_wall" | "avoid_crossing_perimeters" => "avoid_crossing_walls (true/false)",
        "max_travel_detour_distance" => "max_travel_detour (mm; 0 = no limit)",
        "wall_generator_type" => "wall_generator",
        "ironing_type" => "ironing (true/false)",
        "initial_layer_print_height" => "first_layer_height",
        "initial_layer_speed" => "first_layer_speed",
        "outer_wall_line_width" => "outer_wall_width",
        "inner_wall_line_width" => "inner_wall_width",
        "skirt_loops_count" => "skirt_loops",
        "nozzle_temperature" => "nozzle_temp",
        "hot_plate_temp" | "bed_temperature" => "bed_temp",
        _ => return None,
    })
}

impl SliceSettings {
    /// Apply a JSON object of overrides (keys are field names). Returns the keys that were unknown.
    pub fn apply_overrides(&mut self, overrides: &serde_json::Map<String, serde_json::Value>) -> Result<Vec<String>, String> {
        // what comes from the printer and filament presets doesn't go through JSON; keep it
        let (aux_fan_slots, start_part_fan, dialect, support_area) = (self.aux_fan_slots.clone(), self.start_part_fan, self.dialect.clone(), self.support_area);
        let mut v = serde_json::to_value(&*self).map_err(|e| e.to_string())?;
        let obj = v.as_object_mut().expect("settings serialise to an object");
        let mut unknown = Vec::new();
        for (k, val) in overrides {
            if obj.contains_key(k) {
                obj.insert(k.clone(), val.clone());
            } else {
                unknown.push(k.clone());
            }
        }
        *self = serde_json::from_value(v).map_err(|e| format!("invalid override value: {e}"))?;
        self.aux_fan_slots = aux_fan_slots;
        self.start_part_fan = start_part_fan;
        self.dialect = dialect;
        self.support_area = support_area;
        self.validate()?;
        Ok(unknown)
    }

    pub fn validate(&self) -> Result<(), String> {
        let n = self.nozzle_diameter;
        let checks: [(bool, String); 11] = [
            (self.layer_height > 0.0 && self.layer_height <= n + 1e-9, format!("layer_height {} must be in (0, {n}] for a {n} mm nozzle", self.layer_height)),
            (self.first_layer_height > 0.0 && self.first_layer_height <= n + 1e-9, format!("first_layer_height {} out of range", self.first_layer_height)),
            (self.infill_density >= 0.0 && self.infill_density <= 1.0, format!("infill_density {} must be a fraction 0..1 (e.g. 0.15 for 15%)", self.infill_density)),
            (self.outer_wall_width >= n * 0.6 && self.outer_wall_width <= n * 2.0, format!("outer_wall_width {} out of range for a {n} mm nozzle", self.outer_wall_width)),
            (self.nozzle_temp >= 150.0 && self.nozzle_temp <= 350.0, format!("nozzle_temp {} out of range", self.nozzle_temp)),
            (self.bed_temp >= 0.0 && self.bed_temp <= 120.0, format!("bed_temp {} out of range", self.bed_temp)),
            (self.extruder <= 1, format!("extruder must be 0 (left) or 1 (right), got {}", self.extruder)),
            (self.fuzzy_skin_thickness >= 0.0 && self.fuzzy_skin_thickness <= 1.0, format!("fuzzy_skin_thickness {} must be in 0..1 mm", self.fuzzy_skin_thickness)),
            (self.fuzzy_skin_point_distance >= 0.1 && self.fuzzy_skin_point_distance <= 5.0, format!("fuzzy_skin_point_distance {} must be in 0.1..5 mm", self.fuzzy_skin_point_distance)),
            (self.min_bead_width >= 0.1 && self.min_bead_width <= 2.0 * n, format!("min_bead_width {} must be in 0.1..{} mm for a {n} mm nozzle", self.min_bead_width, 2.0 * n)),
            (self.min_feature_size >= 0.0 && self.min_feature_size <= n, format!("min_feature_size {} must be in 0..{n} mm", self.min_feature_size)),
        ];
        for (ok, msg) in checks {
            if !ok {
                return Err(msg);
            }
        }
        Ok(())
    }

    /// Cross-section area of an extrusion (Slic3r rounded-rectangle model), mm².
    pub fn bead_area(width: f64, height: f64) -> f64 {
        (width - height) * height + std::f64::consts::PI * (height / 2.0).powi(2)
    }

    /// Distance between neighbouring bead centre lines.
    pub fn spacing(width: f64, height: f64) -> f64 {
        width - height * (1.0 - std::f64::consts::FRAC_PI_4)
    }

    pub fn filament_area(&self) -> f64 {
        std::f64::consts::PI * (self.filament_diameter / 2.0).powi(2)
    }
}

/// UI/agent metadata for one setting (drives the settings editor and `settings_catalog`).
#[derive(Clone, Debug, Serialize)]
pub struct SettingInfo {
    pub key: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    /// "number" | "integer" | "bool" | "enum"
    pub kind: &'static str,
    pub unit: &'static str,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub options: Vec<&'static str>,
    pub description: &'static str,
    pub advanced: bool,
    /// Stored as a 0..1 fraction, shown as a percentage.
    pub percent: bool,
    /// Can be set for one object (`update_object` settings); otherwise the whole plate's.
    pub per_object: bool,
}

pub const GROUPS: [(&str, &str); 11] = [
    ("quality", "Quality"),
    ("walls", "Walls & shells"),
    ("infill", "Infill"),
    ("support", "Support"),
    ("adhesion", "Adhesion (brim & skirt)"),
    ("speed", "Speed"),
    ("acceleration", "Acceleration"),
    ("temperature", "Temperature"),
    ("cooling", "Cooling"),
    ("retraction", "Retraction & travel"),
    ("filament", "Filament & machine"),
];

#[allow(clippy::too_many_arguments)]
fn s(key: &'static str, label: &'static str, group: &'static str, kind: &'static str, unit: &'static str, min: f64, max: f64, step: f64, description: &'static str, advanced: bool) -> SettingInfo {
    SettingInfo { key, label, group, kind, unit, min: Some(min), max: Some(max), step: Some(step), options: Vec::new(), description, advanced, percent: false, per_object: PER_OBJECT.contains(&key) }
}

/// Every editable setting with its group, unit, range and explanation.
pub fn catalog() -> Vec<SettingInfo> {
    let pct = |mut i: SettingInfo| {
        i.percent = true;
        i
    };
    let opts = |mut i: SettingInfo, o: Vec<&'static str>| {
        i.kind = "enum";
        i.options = o;
        i.min = None;
        i.max = None;
        i.step = None;
        i
    };
    let b = |key, label, group, description, advanced| SettingInfo { key, label, group, kind: "bool", unit: "", min: None, max: None, step: None, options: Vec::new(), description, advanced, percent: false, per_object: PER_OBJECT.contains(&key) };
    vec![
        s("layer_height", "Layer height", "quality", "number", "mm", 0.04, 0.32, 0.02, "Thinner layers look smoother but take longer (0.2 mm is the standard for a 0.4 mm nozzle).", false),
        s("first_layer_height", "First layer height", "quality", "number", "mm", 0.1, 0.32, 0.02, "A thicker first layer forgives an uneven bed.", true),
        opts(s("seam", "Seam position", "quality", "enum", "", 0.0, 0.0, 0.0, "Where each wall loop starts and ends: rear hides it at the back, nearest is fastest.", false), vec!["rear", "nearest"]),
        b("ironing", "Ironing", "quality", "A slow, nearly dry pass over top surfaces for a smooth finish.", false),
        opts(s("fuzzy_skin", "Fuzzy skin", "quality", "enum", "", 0.0, 0.0, 0.0, "Jitters the walls sideways for a matte, stone-like texture that hides layer lines. external: outside of each part; all: outside and holes; allwalls: every wall.", false), vec!["none", "external", "all", "allwalls"]),
        s("fuzzy_skin_thickness", "Fuzzy skin thickness", "quality", "number", "mm", 0.0, 1.0, 0.05, "How far the wall jitters either way. Coarser = rougher.", false),
        s("fuzzy_skin_point_distance", "Fuzzy skin point distance", "quality", "number", "mm", 0.1, 5.0, 0.1, "Distance between jitter points. Shorter = finer grain, larger G-code.", false),
        b("fuzzy_skin_first_layer", "Fuzzy skin on first layer", "quality", "Also roughen the first layer (off keeps the bottom edge clean).", true),
        s("outer_wall_width", "Outer wall line width", "quality", "number", "mm", 0.3, 0.8, 0.01, "Width of the visible outer wall.", true),
        s("inner_wall_width", "Inner wall line width", "quality", "number", "mm", 0.3, 0.8, 0.01, "", true),
        s("first_layer_width", "First layer line width", "quality", "number", "mm", 0.3, 0.8, 0.01, "Wider first-layer lines stick better.", true),
        s("wall_loops", "Wall loops", "walls", "integer", "", 1.0, 12.0, 1.0, "Number of perimeters. More walls = stronger and more watertight.", false),
        opts(s("wall_generator", "Wall generator", "walls", "enum", "", 0.0, 0.0, 0.0, "classic: loops of one width. arachne: walls whose width varies, so thin parts and the gaps between walls are filled (best for text, thin fins and lettering).", false), vec!["classic", "arachne"]),
        s("min_bead_width", "Minimum wall width (Arachne)", "walls", "number", "mm", 0.1, 1.0, 0.01, "The narrowest line Arachne prints; thinner parts are printed this wide.", true),
        s("min_feature_size", "Minimum feature size (Arachne)", "walls", "number", "mm", 0.0, 1.0, 0.01, "Parts thinner than this are left out.", true),
        opts(s("wall_order", "Wall order", "walls", "enum", "", 0.0, 0.0, 0.0, "inner_outer gives cleaner overhangs; outer_inner gives better dimensional accuracy.", true), vec!["inner_outer", "outer_inner"]),
        s("top_layers", "Top solid layers", "walls", "integer", "", 0.0, 20.0, 1.0, "Solid layers closing the top. Raise for smoother tops over sparse infill; 0 leaves the infill open to view.", false),
        s("bottom_layers", "Bottom solid layers", "walls", "integer", "", 0.0, 20.0, 1.0, "Solid layers at the bottom; 0 prints infill straight onto the plate.", false),
        pct(s("infill_density", "Sparse infill density", "infill", "number", "%", 0.0, 1.0, 0.01, "How much of the inside is filled (15% is standard; 25–40% for functional parts).", false)),
        opts(s("infill_pattern", "Infill pattern", "infill", "enum", "", 0.0, 0.0, 0.0, "grid: strong in two directions; rectilinear: fast; concentric: follows the walls; gyroid: waves that change with height, about as strong every way (looks best through translucent parts); hilbert_curve: one maze-like curve, a texture for open tops; lightning: sparse trees only under what needs holding up. With top_layers 0 the infill is the visible surface.", false), vec!["grid", "rectilinear", "concentric", "gyroid", "hilbert_curve", "lightning"]),
        s("infill_angle", "Infill angle", "infill", "number", "°", 0.0, 180.0, 5.0, "Direction of infill lines.", true),
        pct(s("infill_wall_overlap", "Infill/wall overlap", "infill", "number", "%", 0.0, 0.5, 0.01, "How far infill reaches into the walls (bonding).", true)),
        s("infill_width", "Infill line width", "infill", "number", "mm", 0.3, 0.8, 0.01, "", true),
        s("solid_infill_width", "Solid infill line width", "infill", "number", "mm", 0.3, 0.8, 0.01, "", true),
        s("top_surface_width", "Top surface line width", "infill", "number", "mm", 0.3, 0.8, 0.01, "", true),
        b("support", "Enable supports", "support", "Supports under overhangs flatter than the threshold angle. Try auto-orient first.", false),
        opts(s("support_type", "Type", "support", "enum", "", 0.0, 0.0, 0.0, "tree: branches that merge on their way down (less material, easier to remove); normal: straight columns.", false), vec!["tree", "normal"]),
        s("support_angle", "Threshold angle", "support", "number", "°", 5.0, 85.0, 1.0, "Overhangs flatter than this angle (from horizontal) get support.", false),
        b("support_on_plate_only", "On build plate only", "support", "Only build supports that stand on the plate (never on the model).", false),
        s("support_spacing", "Support line spacing", "support", "number", "mm", 0.5, 10.0, 0.1, "Distance between support lines: wider = less material, easier removal.", true),
        s("support_interface_layers", "Interface layers", "support", "integer", "", 0.0, 6.0, 1.0, "Dense layers on top of the support for a cleaner underside.", false),
        s("support_interface_spacing", "Interface line spacing", "support", "number", "mm", 0.2, 3.0, 0.05, "", true),
        s("support_xy_gap", "XY distance to model", "support", "number", "mm", 0.0, 3.0, 0.05, "Horizontal gap between support and the part.", true),
        s("support_z_gap_layers", "Top Z distance (layers)", "support", "integer", "", 0.0, 5.0, 1.0, "Empty layers between support and the part: more = easier removal, rougher underside.", false),
        s("support_speed", "Support speed", "support", "number", "mm/s", 10.0, 500.0, 5.0, "", true),
        s("support_interface_speed", "Support interface speed", "support", "number", "mm/s", 10.0, 300.0, 5.0, "", true),
        s("support_interface_filament", "Interface filament", "support", "integer", "", 0.0, 32.0, 1.0, "Filament slot for the supports' top layers (0 = the part's). Another material (a support filament, PETG under PLA) touches the part with no gap and still comes off cleanly.", false),
        s("tree_branch_angle", "Tree branch angle", "support", "number", "°", 0.0, 60.0, 1.0, "Steepest lean of a branch: higher reaches further around the part.", true),
        s("tree_branch_diameter", "Tree branch diameter", "support", "number", "mm", 1.0, 10.0, 0.1, "Branch thickness below the tip; branches thicken towards the plate.", true),
        s("tree_branch_diameter_angle", "Tree branch diameter angle", "support", "number", "°", 0.0, 15.0, 0.5, "How fast branches thicken going down.", true),
        s("tree_tip_diameter", "Tree tip diameter", "support", "number", "mm", 0.4, 5.0, 0.1, "Thickness of a branch where it touches the part.", true),
        s("tree_branch_distance", "Tree tip distance", "support", "number", "mm", 1.0, 20.0, 0.5, "Distance between tips under an overhang: smaller holds better, removes harder.", true),
        s("brim_width", "Brim width", "adhesion", "number", "mm", 0.0, 20.0, 0.5, "Extra loops around the first layer to stop warping and tipping (0 = none).", false),
        s("brim_gap", "Brim-object gap", "adhesion", "number", "mm", 0.0, 1.0, 0.05, "Small gap makes the brim easy to peel off.", true),
        s("skirt_loops", "Skirt loops", "adhesion", "integer", "", 0.0, 10.0, 1.0, "Loops drawn around the parts before printing them (primes the nozzle).", false),
        s("skirt_distance", "Skirt distance", "adhesion", "number", "mm", 0.5, 20.0, 0.5, "Gap between skirt and parts.", true),
        s("outer_wall_speed", "Outer wall", "speed", "number", "mm/s", 10.0, 600.0, 5.0, "Slower outer walls look better.", false),
        s("inner_wall_speed", "Inner wall", "speed", "number", "mm/s", 10.0, 600.0, 5.0, "", false),
        s("sparse_infill_speed", "Sparse infill", "speed", "number", "mm/s", 10.0, 600.0, 5.0, "", false),
        s("solid_infill_speed", "Internal solid infill", "speed", "number", "mm/s", 10.0, 600.0, 5.0, "", true),
        s("top_surface_speed", "Top surface", "speed", "number", "mm/s", 10.0, 600.0, 5.0, "", false),
        s("bridge_speed", "Bridge", "speed", "number", "mm/s", 5.0, 200.0, 5.0, "", true),
        s("vertical_shell_speed", "Fill behind slopes", "speed", "number", "mm/s", 10.0, 600.0, 5.0, "The loops that fill behind a sloped wall (ensure_vertical_shell_thickness).", true),
        b("overhang_slowdown", "Slow down for overhangs", "speed", "Walls slow down where they hang over the layer below: the more of the line has nothing under it, the slower (50, 30 and 10 mm/s from a quarter of its width on, as Bambu Studio's presets set it). Off prints every wall at full speed, which is faster and leaves rougher undersides.", false),
        s("first_layer_speed", "First layer", "speed", "number", "mm/s", 5.0, 200.0, 5.0, "", false),
        s("first_layer_infill_speed", "First layer infill", "speed", "number", "mm/s", 5.0, 300.0, 5.0, "", true),
        s("travel_speed", "Travel", "speed", "number", "mm/s", 50.0, 1000.0, 10.0, "", true),
        s("min_print_speed", "Minimum print speed", "speed", "number", "mm/s", 5.0, 100.0, 1.0, "Floor for cooling slowdown.", true),
        s("default_accel", "Default", "acceleration", "number", "mm/s²", 500.0, 20000.0, 500.0, "", true),
        s("outer_wall_accel", "Outer wall", "acceleration", "number", "mm/s²", 500.0, 20000.0, 500.0, "", true),
        s("top_surface_accel", "Top surface", "acceleration", "number", "mm/s²", 500.0, 20000.0, 500.0, "", true),
        s("first_layer_accel", "First layer", "acceleration", "number", "mm/s²", 100.0, 5000.0, 100.0, "", true),
        s("travel_accel", "Travel", "acceleration", "number", "mm/s²", 500.0, 20000.0, 500.0, "", true),
        s("first_layer_travel_accel", "First layer travel", "acceleration", "number", "mm/s²", 100.0, 20000.0, 500.0, "", true),
        s("short_travel_accel", "Short travel to an outer wall", "acceleration", "number", "mm/s²", 0.0, 20000.0, 50.0, "Hops shorter than the minimum retraction travel onto an outer wall, gentler against ringing; 0 = like any travel.", true),
        s("nozzle_temp", "Nozzle", "temperature", "number", "°C", 150.0, 320.0, 5.0, "From the filament preset; override for tests.", false),
        s("first_layer_nozzle_temp", "Nozzle (first layer)", "temperature", "number", "°C", 150.0, 320.0, 5.0, "", false),
        s("bed_temp", "Bed", "temperature", "number", "°C", 0.0, 120.0, 5.0, "Plate temperature for the chosen plate type.", false),
        s("first_layer_bed_temp", "Bed (first layer)", "temperature", "number", "°C", 0.0, 120.0, 5.0, "", false),
        pct(s("fan_min", "Part fan minimum", "cooling", "number", "%", 0.0, 1.0, 0.05, "", false)),
        pct(s("fan_max", "Part fan maximum", "cooling", "number", "%", 0.0, 1.0, 0.05, "", false)),
        pct(s("aux_fan", "Auxiliary fan", "cooling", "number", "%", 0.0, 1.0, 0.05, "Side fan (PLA likes it, PETG/ASA less).", false)),
        s("fan_off_first_layers", "No cooling for first layers", "cooling", "integer", "", 0.0, 10.0, 1.0, "", true),
        s("min_layer_time", "Minimum layer time", "cooling", "number", "s", 0.0, 60.0, 1.0, "Slow small layers down so they can cool.", true),
        s("fan_full_below_layer_time", "Full fan below layer time", "cooling", "number", "s", 0.0, 300.0, 5.0, "", true),
        s("retract_length", "Retraction length", "retraction", "number", "mm", 0.0, 5.0, 0.05, "Pulls filament back on travel to stop stringing.", false),
        s("retract_speed", "Retraction speed", "retraction", "number", "mm/s", 5.0, 100.0, 5.0, "", true),
        s("deretract_speed", "Deretraction speed", "retraction", "number", "mm/s", 5.0, 100.0, 5.0, "", true),
        s("retract_min_travel", "Minimum travel for retraction", "retraction", "number", "mm", 0.0, 10.0, 0.5, "", true),
        s("z_hop", "Z hop", "retraction", "number", "mm", 0.0, 2.0, 0.05, "Lift the nozzle on travel to avoid scuffing tops.", false),
        s("wipe_distance", "Wipe distance", "retraction", "number", "mm", 0.0, 5.0, 0.1, "", true),
        b("ensure_vertical_shell_thickness", "Ensure vertical shell thickness", "strength", "On slopes the walls of one layer do not sit on the walls of the next. Fill solid there, under and over the walls of the top_layers above and bottom_layers below, so the shell is as thick as on flat faces (Bambu Studio does the same). Off saves material on organic shapes and leaves thin spots behind slopes.", false),
        b("avoid_crossing_walls", "Avoid crossing walls", "retraction", "Travel around holes and notches along their walls instead of across them, so a hollow part gets fewer strings inside (PETG, TPU). Travels get longer.", false),
        s("max_travel_detour", "Maximum travel detour", "retraction", "number", "mm", 0.0, 1000.0, 5.0, "With avoid_crossing_walls: a detour that adds more than this goes straight across instead. 0 = no limit.", true),
        s("flow_ratio", "Flow ratio", "filament", "number", "", 0.8, 1.2, 0.005, "Extrusion multiplier from flow calibration.", false),
        s("max_volumetric_speed", "Max volumetric speed", "filament", "number", "mm³/s", 1.0, 60.0, 0.5, "Caps speed so the hotend can melt enough filament.", true),
        s("filament_density", "Density", "filament", "number", "g/cm³", 0.8, 2.0, 0.01, "Used for grams and cost.", true),
        s("filament_cost_per_kg", "Cost per kg", "filament", "number", "", 0.0, 200.0, 0.5, "", true),
        opts(s("extruder", "Nozzle", "filament", "enum", "", 0.0, 0.0, 0.0, "H2D nozzle (normally chosen from the filament slot): 0 = left, 1 = right.", true), vec!["0", "1"]),
    ]
}
