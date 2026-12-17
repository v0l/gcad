use anyhow::{Result, anyhow, bail};
use clap::{Parser, Subcommand};
use gcad::model::{Run, run_path};
use gcad::{export, render, select};

mod lsp;

#[derive(Parser)]
#[command(
    about = "Parametric CAD written like G-code: one operation per line",
    version = env!("GCAD_BUILD_VERSION"),
    args_conflicts_with_subcommands = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Open this file in the viewer (the default when no command is given)
    file: Option<String>,
    /// Set a variable, overriding the file's `let`, as name=value (repeatable)
    #[arg(long = "set", global = true, value_parser = parse_set)]
    set: Vec<(String, f64)>,
}

fn parse_price(text: &str) -> std::result::Result<u64, String> {
    let euro: f64 = text
        .trim_start_matches('€')
        .parse()
        .map_err(|_| format!("`{text}` is not a price in euro an hour, like 2.50"))?;
    if !(0.0..=1000.0).contains(&euro) {
        return Err("the price should be from 0 (free runners only) to 1000 euro an hour".into());
    }
    Ok((euro * 100.0).round() as u64)
}

fn parse_point(text: &str) -> std::result::Result<[f64; 3], String> {
    let v: Vec<f64> = text
        .split(',')
        .map(|p| p.trim().parse::<f64>())
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| format!("`{text}` is not a point, write x,y,z"))?;
    v.try_into()
        .map_err(|_| format!("`{text}` is not a point, write x,y,z"))
}

fn parse_zoom(text: &str) -> std::result::Result<([f64; 3], f64), String> {
    let v: Vec<f64> = text
        .split(',')
        .map(|p| p.trim().parse::<f64>())
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| format!("`{text}` is not a zoom, write x,y,z,r"))?;
    match v[..] {
        [x, y, z, r] if r > 0.0 => Ok(([x, y, z], r)),
        _ => Err(format!(
            "`{text}` is not a zoom, write x,y,z,r with r above 0"
        )),
    }
}

fn parse_pixel(text: &str) -> std::result::Result<(f64, f64), String> {
    let (x, y) = text.split_once(',').ok_or("write a pixel as x,y")?;
    Ok((
        x.trim()
            .parse()
            .map_err(|_| format!("`{x}` is not a number"))?,
        y.trim()
            .parse()
            .map_err(|_| format!("`{y}` is not a number"))?,
    ))
}

fn parse_set(text: &str) -> std::result::Result<(String, f64), String> {
    let (name, value) = text.split_once('=').ok_or("write it as name=value")?;
    let value = value
        .parse::<f64>()
        .map_err(|_| format!("`{value}` is not a number"))?;
    Ok((name.to_string(), value))
}

#[derive(Subcommand)]
enum Command {
    #[cfg(feature = "game-assets")]
    /// Clean abandoned, marked FBX stages; skip stages held by gcad or a helper
    AssetFbxRecover { directory: std::path::PathBuf },
    #[cfg(feature = "game-assets")]
    /// Experimental GLB-to-FBX/PNG package conversion using the reviewed native helper
    AssetFbxExperimental {
        /// Canonical gcad-exported GLB with provenance
        input: std::path::PathBuf,
        /// New package directory (must not exist)
        output: std::path::PathBuf,
        #[arg(long)]
        helper: std::path::PathBuf,
        /// Deadline in seconds for each helper process
        #[arg(long, default_value_t = 120)]
        timeout_seconds: u64,
    },
    #[cfg(feature = "game-assets")]
    /// Inspect an explicitly configured native FBX helper (does not export)
    AssetFbxHelper {
        #[arg(long)]
        helper: std::path::PathBuf,
    },
    #[cfg(feature = "game-assets")]
    /// Replace saved faces' skin weights in a new derived GLB
    AssetFaceWeights {
        file: String,
        node: String,
        selection: String,
        output: String,
        /// Existing skin joint and positive weight, JOINT=VALUE (repeat up to four)
        #[arg(long, required = true, value_parser = parse_set)]
        influence: Vec<(String, f64)>,
        /// Split selected boundary tuples, or reject shared selected/unselected vertices
        #[arg(long, value_parser = ["reject-shared", "split"])]
        boundary: String,
    },
    #[cfg(feature = "game-assets")]
    /// Transform saved faces' UVs and preserve skin weights in a new derived GLB
    AssetFaceUv {
        file: String,
        node: String,
        selection: String,
        output: String,
        #[arg(long, default_value = "1,1", allow_hyphen_values = true)]
        scale: String,
        #[arg(long, default_value_t = 0., allow_hyphen_values = true)]
        rotation: f64,
        #[arg(long, default_value = "0,0", allow_hyphen_values = true)]
        offset: String,
    },
    #[cfg(feature = "game-assets")]
    /// Assign surface settings to saved source faces and write a new derived GLB
    AssetFaceMaterial {
        file: String,
        node: String,
        selection: String,
        output: String,
        /// Surface KEY=VALUE override; repeat for additional settings
        #[arg(long, required = true)]
        surface: Vec<String>,
    },
    #[cfg(feature = "game-assets")]
    /// Validate a saved face selector and return prepared node triangle indices
    AssetFaceResolve {
        file: String,
        node: String,
        selection: String,
    },
    #[cfg(feature = "game-assets")]
    /// Capture a source-bound face selector into a new JSON record
    AssetFaceBind {
        file: String,
        source: String,
        selector: String,
        output: String,
        /// Select one body from a wildcard assembly source
        #[arg(long)]
        body: Option<String>,
    },
    #[cfg(feature = "game-assets")]
    /// Check a saved face selection against current CAD inputs without updating it
    AssetFaceCheck {
        file: String,
        source: String,
        selection: String,
        #[arg(long)]
        body: Option<String>,
    },
    #[cfg(feature = "game-assets")]
    /// Quantise skin weights to UNORM16 in a new GLB with explicit sampled limits
    AssetQuantizeWeights {
        file: String,
        output: String,
        /// Maximum sampled position error in millimetres
        #[arg(long)]
        max_error: f64,
        /// Maximum sampled normal/tangent angle error in degrees
        #[arg(long)]
        max_angle: f64,
        #[arg(long, default_value_t = 17)]
        samples: usize,
    },
    #[cfg(feature = "game-assets")]
    /// Remove unused skin palette entries into a new GLB, preserving every scene node
    AssetPruneJoints {
        file: String,
        output: String,
        /// Additional scene nodes whose skin-palette entries must be retained
        #[arg(long, value_delimiter = ',')]
        keep: Vec<String>,
    },
    #[cfg(feature = "game-assets")]
    /// Dry-run GLB encoding and report export capabilities as JSON
    AssetCapabilities { file: String },
    #[cfg(all(feature = "game-assets", not(target_arch = "wasm32")))]
    /// Export a derived GLB and density report, preserving authored texture files
    AssetNormalizeTextures {
        file: String,
        output: String,
        #[arg(long, default_value_t = 512.0)]
        pixels_per_metre: f64,
        #[arg(long, default_value_t = 2048)]
        max_dimension: u32,
    },
    #[cfg(all(feature = "game-assets", not(target_arch = "wasm32")))]
    /// Export a GPU-rendered transparent sprite sheet and frame metadata from a JSON recipe
    AssetSprites {
        file: String,
        recipe: String,
        output: String,
    },
    #[cfg(all(feature = "game-assets", not(target_arch = "wasm32")))]
    /// Preview an authored asset, or render a software diagnostic PNG
    AssetPreview {
        file: String,
        #[arg(long)]
        clip: Option<String>,
        #[arg(long, default_value_t = 0.0)]
        time: f64,
        #[arg(long)]
        snapshot: Option<String>,
    },
    #[cfg(feature = "game-assets")]
    /// Export labelled UV islands and matching model views for painting
    #[cfg(not(target_arch = "wasm32"))]
    AssetPaintGuide {
        file: String,
        node: String,
        output: String,
        #[arg(long, default_value_t = 0)]
        primitive: usize,
        #[arg(long, default_value_t = 1024)]
        resolution: u32,
        #[arg(long, default_value_t = 8)]
        padding: u32,
    },
    #[cfg(all(feature = "game-assets", not(target_arch = "wasm32")))]
    /// Validate a painted image against its UV guide and extend island-edge padding
    AssetPaintApply {
        file: String,
        guide: String,
        painted: String,
        output: String,
    },
    #[cfg(feature = "game-assets")]
    /// Emit JSON geometry counts and sampled skin-deformation diagnostics
    AssetReport {
        file: String,
        /// Also validate CPU shading directions; singular blended transforms fail
        #[arg(long)]
        shading: bool,
        /// Regular samples per clip, supplemented by keys and STEP left limits
        #[arg(long, default_value_t = 17)]
        samples: usize,
    },
    #[cfg(feature = "game-assets")]
    /// Reduce a selected clip against sampled world-space error limits; create a new GLB
    AssetReduce {
        file: String,
        output: String,
        #[arg(long)]
        clip: String,
        #[arg(long)]
        max_error: f64,
        #[arg(long)]
        max_angle: f64,
        #[arg(long, default_value_t = 4)]
        subdivisions: usize,
        #[arg(long, default_value_t = 1000)]
        max_trials: usize,
    },
    #[cfg(feature = "game-assets")]
    /// Export an in-place clip and explicit root-motion metadata in a new GLB
    AssetRootMotion {
        file: String,
        node: String,
        output: String,
        #[arg(long)]
        clip: String,
        #[arg(long)]
        in_place: String,
        /// Extract explicit CAD axes, e.g. xy or xyz (Z is vertical)
        #[arg(long, required_unless_present = "rigid", conflicts_with = "rigid")]
        axes: Option<String>,
        /// Extract all translation and quaternion rotation with turning loop composition
        #[arg(long)]
        rigid: bool,
    },
    #[cfg(feature = "game-assets")]
    /// Derive a sampled, node-specific LOD into a new GLB
    AssetLod {
        file: String,
        node: String,
        output: String,
        #[arg(long, default_value_t = 0)]
        primitive: usize,
        #[arg(long)]
        triangles: usize,
        #[arg(long)]
        max_error: f64,
        #[arg(long)]
        max_uv_error: f64,
        #[arg(long)]
        max_surface_error: Option<f64>,
        #[arg(long)]
        max_surface_p95: Option<f64>,
        #[arg(long)]
        max_silhouette_difference: Option<f64>,
        #[arg(long)]
        max_angle: f64,
        #[arg(long, default_value_t = 17)]
        samples: usize,
        #[arg(long, default_value_t = 1000)]
        max_trials: usize,
        /// Order collapses by edge length instead of quadric error
        #[arg(long)]
        edge_length_order: bool,
        #[arg(long, value_delimiter = ',')]
        lock: Vec<usize>,
        /// Bake original rest normals onto this LOD at SIZE x SIZE resolution
        #[arg(long, requires = "bake_distance")]
        bake_normals: Option<u32>,
        /// Maximum projection distance in target mesh-local millimetres
        #[arg(long, requires = "bake_normals")]
        bake_distance: Option<f64>,
        #[arg(long, default_value_t = 2)]
        bake_padding: u8,
    },
    #[cfg(feature = "game-assets")]
    /// Bake source rest-pose normals into a target primitive and create a new GLB
    AssetBakeNormals {
        file: String,
        node: String,
        source: String,
        source_node: String,
        output: String,
        #[arg(long, default_value_t = 0)]
        primitive: usize,
        #[arg(long, default_value_t = 0)]
        source_primitive: usize,
        #[arg(long)]
        width: u32,
        #[arg(long)]
        height: u32,
        /// Maximum projection distance in target mesh-local millimetres
        #[arg(long)]
        max_distance: f64,
        #[arg(long, default_value_t = 0.0)]
        min_normal_dot: f64,
        #[arg(long, default_value_t = 0.0)]
        max_missed_fraction: f64,
        #[arg(long, default_value_t = 2)]
        padding: u8,
    },
    #[cfg(feature = "game-assets")]
    /// Explicitly create a new skin weight file; never overwrites an existing file
    AssetBind {
        file: String,
        node: String,
        output: String,
        /// One rigid joint, two with --blend, or ordered joints with --chain
        #[arg(long, value_delimiter = ',', required = true)]
        joints: Vec<String>,
        /// Mesh-local linear blend interval in mm: x,START,END (or y/z)
        #[arg(long, conflicts_with = "chain")]
        blend: Option<String>,
        /// Mesh-local piecewise blend knots in mm: AXIS,KNOT0,KNOT1,...
        #[arg(long)]
        chain: Option<String>,
        /// Explicit peer skin nodes to repair later; normal check/export remain strict
        #[arg(long = "defer-skin", value_delimiter = ',')]
        deferred_skins: Vec<String>,
    },
    /// Run every line and report what each one did
    Check {
        file: String,
        /// Show how long each line took
        #[arg(long)]
        time: bool,
        /// Fail when any line prints a warning
        #[arg(long)]
        strict: bool,
    },
    /// Report skin weight quality per rigged body: weight jumps across edges, contested and unrelated weights, rigid cores, and posed triangle quality over every clip key
    Skincheck { file: String },
    /// Build the file with the kernel and with kernel-free gcad-mesh and compare each body's bounding box, volume and colour
    CheckMesh {
        file: String,
        /// Largest share of the volume or of the body's size the two may differ by
        #[arg(long, default_value_t = 0.03)]
        bound: f64,
    },
    /// Run the file, then one `measure` line without adding it, like `gcad measure case.gasm space at=0,0,5`
    Measure {
        file: String,
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        what: Vec<String>,
    },
    /// List the faces and edges a selector matches after the whole file (or up to --line)
    Query {
        file: String,
        selector: String,
        #[arg(long)]
        line: Option<usize>,
    },
    /// Write the solid as .step, .stl, .obj, .3mf or an .svg drawing, or a .gdwg drawing file as .pdf or .svg sheets
    Export {
        file: String,
        output: String,
        /// For an .svg drawing, add a section view cut across this plane, like y=0
        #[arg(long)]
        section: Option<gcad::drawing::Section>,
        /// For a mesh, decimate every unskinned body to this many triangles before writing it
        #[arg(long)]
        tris: Option<usize>,
        /// For a mesh, decimate as far as the surface stays within this distance of the full-detail one
        #[arg(long)]
        max_error: Option<f64>,
        /// For a .glb, scale the model to this height with its lowest point at 0
        #[arg(long, conflicts_with = "scale")]
        height: Option<f64>,
        /// For a .glb, scale the model by this factor with its lowest point at 0, like 0.01 for cm to m
        #[arg(long)]
        scale: Option<f64>,
        /// For a .glb, also centre the model on the vertical axis
        #[arg(long)]
        centre: bool,
    },
    /// Run a .gsim simulation, write NAME.result.bin beside it and print the readings
    Sim {
        file: String,
        /// Build the problem and print its size without solving it
        #[arg(long)]
        dry_run: bool,
        /// Print no progress while it runs
        #[arg(long, short)]
        quiet: bool,
        /// Build the parts here and solve them on a paid remote worker (see `gcad remote`)
        #[arg(long, conflicts_with = "dry_run")]
        remote: bool,
        /// The longest a remote run may take; its cost is held from the balance while it runs
        #[arg(long, default_value_t = 60, requires = "remote")]
        max_minutes: u64,
        /// The most a remote runner may charge, in euro an hour; 0 takes only free runners (default: any runner online)
        #[arg(long, requires = "remote", value_parser = parse_price)]
        max_price: Option<u64>,
    },
    /// Manage the account that pays for `gcad sim --remote`
    Remote {
        #[command(subcommand)]
        action: RemoteAction,
    },
    /// Measure the GPU the flow solver uses: FP32 TFLOPS and memory bandwidth, as JSON
    #[command(hide = true)]
    GpuBench,
    /// Panic on purpose so the crash log can be checked
    #[command(hide = true)]
    PanicProbe { message: String },
    /// Solve a job packed by `gcad sim --remote` (the remote worker runs this)
    #[command(hide = true)]
    SimJob {
        job: String,
        out: String,
        #[arg(long, short)]
        quiet: bool,
    },
    /// List the materials a file can use: materials.toml files above it, ~/.config/gcad, and the built-in ones; or the materials in one library file
    Materials { file: Option<String> },
    /// List the parts an assembly is made of, counted by file, body and variables
    Bom {
        file: String,
        /// Write CSV instead of a table
        #[arg(long)]
        csv: bool,
    },
    /// Print a building schedule: doors, windows, rooms, areas, zones, finishes, walls, slabs, roofs, stairs, columns, materials or members
    Schedule {
        file: String,
        kind: String,
        /// Write CSV (the default)
        #[arg(long)]
        csv: bool,
        /// Write JSON
        #[arg(long)]
        json: bool,
        /// Write an SVG table
        #[arg(long)]
        svg: bool,
        /// A rates.toml of prices per m2, m3, m or item; adds a cost column to `materials`
        #[arg(long)]
        rates: Option<String>,
    },
    /// Nest the flat parts of a file onto stock sheets and print where every piece and saw cut goes
    Nest {
        file: String,
        /// The stock sheet, length x width in mm; several sizes, comma separated, buy the mix that wastes least
        #[arg(long, default_value = "2440x1220")]
        stock: String,
        /// The stock's two long edges are finished (factory edge banded)
        #[arg(long)]
        edged: bool,
        /// Parts whose long edge shows and must sit on a finished stock edge (name patterns, repeatable)
        #[arg(long)]
        edge: Vec<String>,
        /// The least space between pieces: the saw kerf plus any allowance, in mm
        #[arg(long, default_value_t = 4.0)]
        gap: f64,
        /// Trim this much off every stock edge first, in mm
        #[arg(long, default_value_t = 0.0)]
        trim: f64,
        /// Only parts this thick (the thinnest side of each part's box)
        #[arg(long)]
        thickness: Option<f64>,
        /// Keep each part's length along the stock's length (grain or pattern)
        #[arg(long)]
        grain: bool,
        /// Parts to nest, by name with * wildcards; ! leaves parts out (default: all)
        parts: Vec<String>,
    },
    /// Draw iso, top, front and right views into one PNG
    Render {
        file: String,
        output: String,
        /// Draw an assembly with its parts moved apart as its `explode` lines say
        #[arg(long)]
        explode: bool,
        /// For a flow simulation, draw the air speed on slices through the parts
        #[arg(long)]
        flow: bool,
        /// Light the model from the position of its `sun` line and draw the shadows
        #[arg(long)]
        sun: bool,
        /// For a flow simulation, draw the mean streamlines round the parts in 3D, coloured by speed
        #[arg(long)]
        lines: bool,
        /// Draw a turntable sheet instead: this many views round the model, one row per pose
        #[arg(long)]
        turns: Option<usize>,
        /// With --turns, pose the model in this clip, one row per --times entry
        #[arg(long, requires = "turns")]
        clip: Option<String>,
        /// With --clip, the clip times in seconds, comma separated (default 0)
        #[arg(long, requires = "clip", value_delimiter = ',')]
        times: Vec<f64>,
    },
    /// Draw one view with surface normals as colour, a labelled world grid, scale bar, part names and reference marks, and print what each pick hits, for placing detail by eye
    Inspect {
        file: String,
        output: Option<String>,
        /// Write a one page inspection report of a scan instead: out.pdf or out.csv
        #[arg(long)]
        report: Option<String>,
        /// front, back, right, left, top, bottom or iso
        #[arg(long, default_value = "front")]
        view: String,
        /// Frame this part (a mesh part or a body)
        #[arg(long)]
        part: Option<String>,
        /// Centre the view on this point, x,y,z
        #[arg(long, value_parser = parse_point)]
        at: Option<[f64; 3]>,
        /// Show this many units across
        #[arg(long)]
        span: Option<f64>,
        /// Grid spacing in units (picked to suit the span unless given)
        #[arg(long)]
        grid: Option<f64>,
        /// Mark a point, x,y,z or name=x,y,z (repeatable)
        #[arg(long)]
        mark: Vec<String>,
        /// Report the surface point and normal under this pixel, x,y (repeatable)
        #[arg(long, value_parser = parse_pixel)]
        pick: Vec<(f64, f64)>,
        /// Frame a close-up of radius r around a point, x,y,z,r
        #[arg(long, value_parser = parse_zoom)]
        zoom: Option<([f64; 3], f64)>,
        /// Draw the triangle edges over the surface
        #[arg(long)]
        wire: bool,
        /// Preview a stroke: draw these points, x,y,z (repeatable), where they land on the surface
        #[arg(long, value_parser = parse_point)]
        path: Vec<[f64; 3]>,
        /// Show the model as it is after this line, with that line's selection
        #[arg(long)]
        line: Option<usize>,
    },
    /// Design calculators for standard parts, printing a result and a why line
    Calc {
        #[command(subcommand)]
        what: CalcKind,
    },
    /// Standard parts catalogue: gcad parts list, gcad parts show iso4762:M6x25
    Parts {
        #[command(subcommand)]
        action: PartsAction,
    },
    /// Print the format reference: every operation, selector and assembly line
    Docs,
    /// Serve the Language Server Protocol on stdio: diagnostics as `check` reports them, document symbols and op hover
    Lsp,
    /// Read the persistent log: gcad log path|tail|export|level
    Log {
        #[command(subcommand)]
        action: LogAction,
    },
    /// Read and change the settings store: gcad config get|set|list|export|import|path
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Open the file in a window that rebuilds whenever it is saved
    View {
        file: Option<String>,
        /// Highlight what this selector matches
        #[arg(long, default_value = "")]
        select: String,
        /// Show the model as it is after this line
        #[arg(long)]
        line: Option<usize>,
    },
}

#[derive(Subcommand)]
enum LogAction {
    /// Print the log file path
    Path,
    /// Print the last lines of the log
    Tail {
        #[arg(short = 'n', long, default_value_t = 20)]
        lines: usize,
    },
    /// Write the whole log (rotated files included) to a file
    Export { output: std::path::PathBuf },
    /// Show the file log level, or keep a new one in the settings store: off error warn info debug trace
    Level { level: Option<String> },
}

#[derive(Subcommand)]
enum ConfigAction {
    /// Print one setting
    Get { name: String },
    /// Keep a setting in the store
    Set { name: String, value: String },
    /// Print every setting, secrets redacted
    List,
    /// Print the settings as TOML, secrets left out
    Export,
    /// Read settings from a TOML file into the store
    Import { input: std::path::PathBuf },
    /// Print the store path and schema version
    Path,
}

fn log_command(action: LogAction) -> Result<()> {
    match action {
        LogAction::Path => {
            let path = gcad_log::log_path().ok_or_else(|| anyhow!("there is no data directory"))?;
            println!("{}", path.display());
        }
        LogAction::Tail { lines } => {
            for line in gcad_log::tail(lines)? {
                println!("{line}");
            }
        }
        LogAction::Export { output } => {
            let count = gcad_log::export(&output)?;
            println!("wrote {count} lines to {}", output.display());
        }
        LogAction::Level { level: Some(level) } => {
            gcad_log::set_level(&level)?;
            println!("log level {level}");
        }
        LogAction::Level { level: None } => println!("{}", gcad_log::current_level()),
    }
    Ok(())
}

fn config_command(action: ConfigAction) -> Result<()> {
    use gcad_host::store::{Store, is_secret};
    let store = Store::open().ok_or_else(|| anyhow!("there is no config directory"))?;
    match action {
        ConfigAction::Get { name } => match store.get(&name) {
            Some(_) if is_secret(&name) => println!("<redacted>"),
            Some(value) => println!("{value}"),
            None => bail!("`{name}` is not set"),
        },
        ConfigAction::Set { name, value } => {
            store.set(&name, &value)?;
            println!("{name} set");
        }
        ConfigAction::List => {
            for (name, value) in gcad_log::redacted_settings(&store) {
                println!("{name}={value}");
            }
        }
        ConfigAction::Export => print!("{}", store.export()),
        ConfigAction::Import { input } => {
            let text = std::fs::read_to_string(&input)?;
            let count = store.import(&text).map_err(|e| anyhow!(e))?;
            println!("imported {count} settings");
        }
        ConfigAction::Path => println!("{} (schema {})", store.path().display(), store.version()),
    }
    Ok(())
}

#[derive(Subcommand)]
enum CalcKind {
    /// Pick an o-ring and size its groove: gcad calc oring piston 50 --pressure 10
    Oring {
        /// face, static, rod or piston
        application: gcad::calc::oring::Application,
        /// Face seal groove diameter, static bore, rod or piston bore diameter, in mm
        diameter: f64,
        /// Cross-section in mm (default: from the diameter)
        #[arg(long)]
        cs: Option<f64>,
        /// Working pressure in bar
        #[arg(long, default_value_t = 0.0)]
        pressure: f64,
        /// nitrile, epdm, fkm, polyurethane, silicone or fluorosilicone
        #[arg(long, default_value = "nitrile")]
        material: gcad::calc::oring::Material,
        /// Diametral clearance of the mating parts in mm
        #[arg(long)]
        clearance: Option<f64>,
        /// Check this ring instead of searching: an AS568 dash number like 214 or 40x2.65
        #[arg(long)]
        ring: Option<String>,
        /// Show the formulas and sources
        #[arg(long)]
        formulas: bool,
    },
    /// Thread sizes, drills, heads, torque and hole depth: gcad calc thread M6 --material alu --depth 14
    Thread {
        /// M6, M8x1, #8-32, 1/4-20 or G1/4
        size: String,
        /// steel, aluminium, stainless, brass, pla, petg, abs or nylon
        #[arg(long, default_value = "steel")]
        material: String,
        /// Strength class of the screw: 8.8, 10.9, 12.9, 4.6, 5.8, A2-70 or A4-70
        #[arg(long, default_value = "8.8")]
        class: String,
        /// Nut factor K in the torque formula
        #[arg(long, default_value_t = gcad::calc::thread::DEFAULT_NUT_FACTOR)]
        nut_factor: f64,
        /// Check a tapped hole of this depth in mm
        #[arg(long)]
        depth: Option<f64>,
        /// The hole goes right through, so there is no tap runout
        #[arg(long)]
        through: bool,
        /// Show the formulas and sources
        #[arg(long)]
        formulas: bool,
    },
    /// ISO 286 limits for a hole and shaft pair: gcad calc fit H7/g6 25
    Fit {
        /// Hole and shaft class, like H7/g6, H7/p6, H11/c11 or F7/h6
        pair: String,
        /// Nominal size in mm, up to 500
        nominal: f64,
        /// Show the formulas and sources
        #[arg(long)]
        formulas: bool,
    },
    /// Properties and thread engagement of a material: gcad calc material alu
    Material {
        name: String,
        /// Show the formulas and sources
        #[arg(long)]
        formulas: bool,
    },
    /// Bearing lookup, seats and L10 life: gcad calc bearing 6205 --radial 2 --rpm 3000
    Bearing {
        /// 608, 6205, 6305, F608, 51104 or LM8UU
        name: String,
        /// Radial load in kN
        #[arg(long, default_value_t = 0.0)]
        radial: f64,
        /// Axial load in kN
        #[arg(long, default_value_t = 0.0)]
        axial: f64,
        /// Speed in rpm, to give life in hours
        #[arg(long)]
        rpm: Option<f64>,
        /// Fit load class: light, normal or heavy (default: from the load)
        #[arg(long)]
        load: Option<gcad::calc::bearing::Load>,
        /// Show the formulas and sources
        #[arg(long)]
        formulas: bool,
    },
}

#[derive(Subcommand)]
enum PartsAction {
    /// List the standards, or the sizes of one: gcad parts list [kind]
    List { kind: Option<String> },
    /// Show one part: its spec string, size, material and BOM line
    Show { spec: String },
}

#[derive(Subcommand)]
enum RemoteAction {
    /// Make an account and keep its token in the platform credential store (GCAD_SIMS_TOKEN for headless runners)
    Signup {
        #[arg(long)]
        server: Option<String>,
    },
    /// Use an existing account token on this machine
    Login {
        token: String,
        #[arg(long)]
        server: Option<String>,
    },
    /// Show the account id and balance
    Account,
    /// List the runners: their GPU, measured speed and price an hour
    Runners,
    /// List recent remote runs
    Jobs,
    /// Stop a remote run; the time it used is still charged
    Cancel { id: String },
}

fn remote(action: RemoteAction) -> Result<()> {
    use gcad::remote;
    match action {
        RemoteAction::Signup { server } => remote::signup(server.as_deref()),
        RemoteAction::Login { token, server } => remote::login(&token, server.as_deref()),
        RemoteAction::Account => remote::account(),
        RemoteAction::Runners => remote::runners(),
        RemoteAction::Jobs => remote::jobs(),
        RemoteAction::Cancel { id } => remote::cancel(&id),
    }
}

fn simulate_remote(
    file: &str,
    vars: &[(String, f64)],
    limits: gcad::remote::Limits,
    quiet: bool,
) -> Result<()> {
    let path = std::path::Path::new(file);
    if !gcad::sim::is_sim(path) {
        bail!("`gcad sim` runs a .gsim file");
    }
    gcad::remote::simulate(path, vars, &limits, || {
        let _listening = (!quiet).then(progress_on_stderr);
        let run = {
            let _building = gcad::progress::stage("building the model", None, "");
            load(file, None, vars)?
        };
        finished(&run)?;
        Ok(run)
    })
}

fn load(file: &str, until: Option<usize>, vars: &[(String, f64)]) -> Result<Run> {
    run_path(std::path::Path::new(file), vars, until)
}

fn finished(run: &Run) -> Result<()> {
    if let Some((line, Err(error))) = run.steps.last() {
        bail!("line {}: {}: {error:#}", line.number, line.text);
    }
    if let Some(spec) = gcad::sim::spec(&run.model) {
        spec.target()?;
        return Ok(());
    }
    if run.model.solids().is_empty()
        && run.model.meshes().is_empty()
        && run.model.clouds.is_empty()
        && run.model.arch.underlays.is_empty()
    {
        bail!("the file builds no solid");
    }
    Ok(())
}

fn inspect_report(file: &str, report: &str, vars: &[(String, f64)]) -> Result<()> {
    let path = std::path::Path::new(file);
    let mut soft = vars.to_vec();
    soft.push(("_soft_checks".to_string(), 1.0));
    let run = load(file, None, &soft)?;
    finished(&run)?;
    let title = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let lower = report.to_ascii_lowercase();
    if lower.ends_with(".csv") {
        std::fs::write(report, gcad::report::csv(&run.model, &title))?;
    } else if lower.ends_with(".pdf") {
        std::fs::write(report, gcad::report::pdf(&run.model, &title)?)?;
    } else {
        bail!("a report is written as .pdf or .csv");
    }
    let failed = gcad::report::failed_checks(&run.model);
    println!(
        "wrote {report}: {} check(s), {failed} failed",
        run.model.checks.len()
    );
    if failed > 0 {
        bail!("{failed} check(s) failed");
    }
    Ok(())
}

fn check_drawing(file: &str, vars: &[(String, f64)]) -> Result<()> {
    let drawing = gcad::drafting::run(std::path::Path::new(file), vars)?;
    let width = drawing
        .steps
        .iter()
        .map(|(line, _)| line.text.len())
        .max()
        .unwrap_or(0);
    for (line, result) in &drawing.steps {
        match result {
            Ok(text) => println!("{:4} {:width$}  ok  {text}", line.number, line.text),
            Err(error) => println!("{:4} {:width$}  ERROR  {error:#}", line.number, line.text),
        }
    }
    if let Some((line, error)) = drawing.failed() {
        bail!("stopped at line {}: {error:#}", line.number);
    }
    println!("{} sheets", drawing.sheets.len());
    Ok(())
}

fn check(file: &str, vars: &[(String, f64)], time: bool, strict: bool) -> Result<()> {
    let mut warned = 0;
    let run = load(file, None, vars)?;
    let width = run
        .steps
        .iter()
        .map(|(line, _)| line.text.len())
        .max()
        .unwrap_or(0);
    for (k, (line, result)) in run.steps.iter().enumerate() {
        let spent = match (time, run.took.get(k)) {
            (true, Some(d)) => format!("{:>7.0} ms ", d.as_secs_f64() * 1000.0),
            _ => String::new(),
        };
        match result {
            Ok(summary) => {
                warned += summary.matches("warning:").count();
                println!(
                    "{:>4} {:<width$}  {spent}{}  {summary}",
                    line.number,
                    line.text,
                    if summary.starts_with("FAIL:") { "fail" } else { "ok" }
                )
            }
            Err(error) => {
                println!(
                    "{:>4} {:<width$}  {spent}ERROR  {error:#}",
                    line.number, line.text
                )
            }
        }
    }
    if time {
        let total: std::time::Duration = run.took.iter().sum();
        println!("{:.2} s in all", total.as_secs_f64());
    }
    let bodies: Vec<String> = run
        .model
        .body_names()
        .into_iter()
        .filter(|name| !run.model.members.contains(name) && !run.model.arch.owns(name))
        .collect();
    if !run.model.assembly && bodies.len() > 1 {
        println!(
            "note: {} separate bodies ({}). If they are separate parts, bring this file into a .gasm with `part` to place, join and check them; if they are one part, `combine` them",
            bodies.len(),
            bodies.join(", ")
        );
    }
    match run.steps.last() {
        Some((line, Err(_))) => bail!("stopped at line {}", line.number),
        _ => finished(&run)?,
    }
    for warning in run.model.seat_warnings() {
        warned += 1;
        println!("{warning}");
    }
    if strict && warned > 0 {
        bail!("{warned} warning(s) in strict mode");
    }
    let failed = gcad::report::failed_checks(&run.model);
    if failed > 0 {
        bail!("{failed} check(s) failed");
    }
    if run.model.sim.is_some() {
        let path = std::path::Path::new(file);
        match gcad::sim::stale(path, vars) {
            Some(why) => println!("note: {why}"),
            None => {
                let result = gcad::sim::result_path(path);
                println!("{} is up to date", result.display());
                if let Ok(outcome) = gcad::sim::Outcome::read(&result) {
                    print!("{}", outcome.table());
                }
            }
        }
    }
    Ok(())
}

fn progress_on_stderr() -> gcad::progress::Listening {
    use std::io::{IsTerminal, Write};
    struct Seen {
        printed: std::collections::HashMap<String, std::time::Duration>,
    }
    let terminal = std::io::stderr().is_terminal();
    let seen = std::sync::Mutex::new(Seen {
        printed: Default::default(),
    });
    gcad::progress::listen(move |report| {
        let mut seen = seen.lock().unwrap_or_else(|e| e.into_inner());
        let mut err = std::io::stderr().lock();
        let line = match (&report.parent, terminal) {
            (Some(parent), true) => format!("{parent}: {}", report.line()),
            (Some(_), false) => format!("  {}", report.line()),
            (None, _) => report.line(),
        };
        if terminal {
            let shown: String = line.chars().take(200).collect();
            if report.finished && report.elapsed < std::time::Duration::from_millis(50) {
                let _ = write!(err, "\r\x1b[2K");
            } else if report.finished {
                let _ = writeln!(err, "\r\x1b[2K{shown}");
            } else {
                let _ = write!(err, "\r\x1b[2K{shown}");
            }
            let _ = err.flush();
            return;
        }
        let key = format!("{:?}/{}", report.phase, report.stage);
        let every = std::time::Duration::from_secs(10);
        let last = seen.printed.get(&key).copied().unwrap_or_default();
        if report.finished {
            seen.printed.remove(&key);
            if report.elapsed >= std::time::Duration::from_millis(50) {
                let _ = writeln!(err, "{line}");
            }
        } else if report.elapsed >= last + every {
            let _ = writeln!(err, "{line}");
            seen.printed.insert(key, report.elapsed);
        }
    })
}

fn simulate(file: &str, vars: &[(String, f64)], dry_run: bool) -> Result<()> {
    let path = std::path::Path::new(file);
    if !gcad::sim::is_sim(path) {
        bail!("`gcad sim` runs a .gsim file");
    }
    let run = {
        let _building = gcad::progress::stage("building the model", None, "");
        load(file, None, vars)?
    };
    finished(&run)?;
    let spec = gcad::sim::spec(&run.model).expect("a .gsim file runs as a simulation");
    if dry_run {
        println!("{}", gcad::sim::plan(spec)?);
        return Ok(());
    }
    let outcome = gcad::sim::simulate(spec)?;
    let out = {
        let _writing = gcad::progress::stage("writing the result", None, "");
        gcad::sim::save(path, vars, &outcome)?
    };
    print!("{}", outcome.table());
    println!("wrote {}", out.display());
    let failed = outcome.failed();
    if !failed.is_empty() {
        bail!("expectation not met: {}", failed.join("; "));
    }
    Ok(())
}

fn skincheck(file: &str, vars: &[(String, f64)]) -> Result<()> {
    let run = load(file, None, vars)?;
    finished(&run)?;
    let rest = run.model.rest_meshes();
    let mut any = false;
    for (name, rig) in run.model.rigs() {
        let Some((_, mesh)) = rest.iter().find(|(n, _)| *n == name) else {
            continue;
        };
        match gcad::mesh::skin_check::check(mesh, rig) {
            Some(report) => {
                any = true;
                print!("body {name}\n{report}");
            }
            None => println!("body {name}: not skinned"),
        }
    }
    if !any {
        bail!("no skinned body; add bones and `skin auto`");
    }
    Ok(())
}

fn check_mesh(file: &str, vars: &[(String, f64)], bound: f64) -> Result<()> {
    use gcad::model::parity;
    let source = std::fs::read_to_string(file)?;
    let options = gcad_mesh::Options {
        y_up: false,
        vars: vars.to_vec(),
        ..Default::default()
    };
    let mesh = match gcad_mesh::build_with(&source, &options) {
        Ok(model) => model,
        Err(refused) => {
            println!("gcad-mesh does not build it: {refused}");
            return Ok(());
        }
    };
    let run = load(file, None, vars)?;
    finished(&run)?;
    let differences = parity::compare(&parity::kernel(&run.model), &parity::measured(&mesh))
        .map_err(|e| anyhow::anyhow!(e))?;
    println!(
        "{:<16} {:>14} {:>14} {:>14} {:>9} {:>9} {:>7}  compared",
        "body", "kernel", "kernel glb", "mesh", "diff %", "bbox %", "colour"
    );
    let mut over = Vec::new();
    for d in &differences {
        println!(
            "{:<16} {:>14.4} {:>14.4} {:>14.4} {:>9.4} {:>9.4} {:>7.3}  {}",
            d.body,
            d.kernel_volume,
            d.kernel_glb_volume,
            d.mesh_volume,
            d.volume() * 100.0,
            d.bbox_share() * 100.0,
            d.colour,
            d.what()
        );
        if !d.within(bound) {
            over.push(d.body.clone());
        }
    }
    if !over.is_empty() {
        bail!(
            "{} differ by more than {:.2}%: {}",
            over.len(),
            bound * 100.0,
            over.join(", ")
        );
    }
    Ok(())
}

fn measure(file: &str, what: &str, vars: &[(String, f64)]) -> Result<()> {
    let mut run = load(file, None, vars)?;
    finished(&run)?;
    let after = run.steps.last().map_or(0, |(line, _)| line.number) + 1;
    let line = gcad::parse::parse_line(after, &format!("measure {what}"))?;
    println!("{}", run.model.apply(&line)?);
    Ok(())
}

fn query(file: &str, selector: &str, until: Option<usize>, vars: &[(String, f64)]) -> Result<()> {
    let run = load(file, until, vars)?;
    finished(&run)?;
    let solid = run
        .model
        .solid
        .as_ref()
        .ok_or_else(|| anyhow!("`query` looks at a part file's current body"))?;
    let tolerance = run.model.tolerance();
    let faces = select::faces(solid);
    let edge_part = selector.contains('&') || selector.contains('|');
    if !edge_part {
        let indices = select::select_faces(selector, solid, &run.model.groups, tolerance)?;
        println!("{} face(s)", indices.len());
        for i in indices {
            let face = &faces[i];
            let kind = match face.oriented_surface() {
                monstertruck::modeling::Surface::Plane(plane) => {
                    let n = plane.normal();
                    format!("plane normal ({:.3}, {:.3}, {:.3})", n.x, n.y, n.z)
                }
                _ => "curved".to_string(),
            };
            println!("  face {i}: {kind}, {} edges", face.edge_iter().count());
        }
    }
    let edges = select::select_edges(selector, solid, &run.model.groups, tolerance)?;
    println!("{} edge(s)", edges.len());
    for edge in edges {
        let (a, b) = (edge.front().point(), edge.back().point());
        println!(
            "  ({:.3}, {:.3}, {:.3}) -> ({:.3}, {:.3}, {:.3})",
            a.x, a.y, a.z, b.x, b.y, b.z
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let logged = !matches!(
        cli.command,
        Some(Command::Log { .. } | Command::Config { .. } | Command::Lsp)
    );
    if logged {
        gcad_log::init("gcad");
    }
    let operation = logged.then(|| {
        gcad_log::begin(gcad_log::command_name(std::env::args().skip(1)))
    });
    let result = run(cli);
    if let Some(operation) = operation {
        operation.finish(&result);
    }
    result
}

fn run(cli: Cli) -> Result<()> {
    gcad::model::store_parts_in(gcad::model::default_part_store());
    let vars = cli.set;
    let command = cli.command.unwrap_or(Command::View {
        file: cli.file,
        select: String::new(),
        line: None,
    });
    match command {
        #[cfg(feature = "game-assets")]
        Command::AssetFbxRecover { directory } => {
            let removed = gcad::asset::fbx_package::recover(&directory)?;
            println!("{}", serde_json::json!({"removed":removed}));
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetFbxExperimental {
            input,
            output,
            helper,
            timeout_seconds,
        } => {
            let output = if output.is_absolute() {
                output
            } else {
                std::env::current_dir()?.join(output)
            };
            let published = gcad::asset::fbx_helper::convert_experimental(
                &helper,
                &input,
                &output,
                std::time::Duration::from_secs(timeout_seconds),
                &std::sync::atomic::AtomicBool::new(false),
            )?;
            println!(
                "{}",
                serde_json::json!({"experimental":true,"package":published})
            );
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetFbxHelper { helper } => {
            let info = gcad::asset::fbx_helper::inspect(
                &helper,
                std::time::Duration::from_secs(10),
                &std::sync::atomic::AtomicBool::new(false),
            )?;
            println!("{}", serde_json::to_string_pretty(&info)?);
            Ok(())
        }
        #[cfg(all(feature = "game-assets", not(target_arch = "wasm32")))]
        Command::AssetPaintGuide {
            file,
            node,
            output,
            primitive,
            resolution,
            padding,
        } => {
            let asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            gcad::asset::paint_guide::export(
                &asset,
                &node,
                primitive,
                resolution,
                padding,
                std::path::Path::new(&output),
            )?;
            println!("Painting guide: {output}");
            Ok(())
        }
        #[cfg(all(feature = "game-assets", not(target_arch = "wasm32")))]
        Command::AssetPaintApply {
            file,
            guide,
            painted,
            output,
        } => {
            let asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            gcad::asset::paint_guide::apply(
                &asset,
                std::path::Path::new(&guide),
                std::path::Path::new(&painted),
                std::path::Path::new(&output),
            )?;
            println!("Padded paint texture: {output}");
            Ok(())
        }
        #[cfg(all(feature = "game-assets", not(target_arch = "wasm32")))]
        Command::AssetNormalizeTextures {
            file,
            output,
            pixels_per_metre,
            max_dimension,
        } => {
            let output = std::path::Path::new(&output);
            anyhow::ensure!(!output.exists(), "preserving existing output directory");
            let mut asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            let (scene, report) = gcad::asset::texel_density::normalize(
                &asset.scene,
                gcad::asset::texel_density::Settings {
                    pixels_per_metre,
                    max_dimension,
                },
            )?;
            asset.scene = scene;
            let bytes = asset.encode_glb()?;
            let report = serde_json::to_vec_pretty(&report)?;
            std::fs::create_dir(output)?;
            std::fs::write(output.join("asset.glb"), bytes)?;
            std::fs::write(output.join("density.json"), report)?;
            println!("Normalized asset: {}", output.display());
            Ok(())
        }
        #[cfg(all(feature = "game-assets", not(target_arch = "wasm32")))]
        Command::AssetSprites {
            file,
            recipe,
            output,
        } => {
            let bytes = std::fs::read(&recipe)?;
            anyhow::ensure!(bytes.len() <= 1024 * 1024, "sprite recipe exceeds 1 MiB");
            let recipe: gcad::view::asset::sprites::Recipe = serde_json::from_slice(&bytes)?;
            let asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            gcad::view::asset::sprites::install_headless()?;
            gcad::view::asset::sprites::export(
                &asset,
                &recipe,
                std::path::Path::new(&output),
                &std::sync::atomic::AtomicBool::new(false),
            )?;
            println!("Sprite sheet exported: {output}");
            Ok(())
        }
        #[cfg(all(feature = "game-assets", not(target_arch = "wasm32")))]
        Command::AssetPreview {
            file,
            clip,
            time,
            snapshot,
        } => {
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset"),
                "asset-preview requires a .gasset file"
            );
            anyhow::ensure!(
                time.is_finite() && time >= 0.,
                "preview time must be finite and nonnegative"
            );
            let asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            let clip = clip
                .map(|name| {
                    asset
                        .scene
                        .clips
                        .iter()
                        .position(|c| c.name == name)
                        .ok_or_else(|| anyhow!("unknown clip `{name}`"))
                })
                .transpose()?;
            if let Some(path) = snapshot {
                for difference in gcad::view::asset::differences(&asset) {
                    tracing::warn!("{difference}");
                }
                gcad::view::asset::snapshot(&asset, clip, time, std::path::Path::new(&path))
            } else {
                let clip = clip.map(|i| asset.scene.clips[i].name.clone());
                gcad::view::run_asset(std::path::PathBuf::from(file), vars, clip, time)
                    .map_err(|e| anyhow!("gcad viewer failed: {e}"))
            }
        }
        #[cfg(feature = "game-assets")]
        Command::AssetBakeNormals {
            file,
            node,
            source,
            source_node,
            output,
            primitive,
            source_primitive,
            width,
            height,
            max_distance,
            min_normal_dot,
            max_missed_fraction,
            padding,
        } => {
            use std::io::Write;
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset")
                    && source.to_ascii_lowercase().ends_with(".gasset")
                    && output.to_ascii_lowercase().ends_with(".glb"),
                "asset-bake-normals requires two .gasset inputs and a new .glb output"
            );
            let evaluation_started = std::time::Instant::now();
            let mut target = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            let source = gcad::asset::author::load(std::path::Path::new(&source), &vars)?;
            let evaluation = evaluation_started.elapsed();
            let processing_started = std::time::Instant::now();
            let target_node = target
                .scene
                .nodes
                .iter()
                .position(|n| n.name == node)
                .ok_or_else(|| anyhow::anyhow!("normal bake target node not found"))?;
            let source_node = source
                .scene
                .nodes
                .iter()
                .position(|n| n.name == source_node)
                .ok_or_else(|| anyhow::anyhow!("normal bake source node not found"))?;
            let report = gcad::asset::projection::apply_to_scene(
                &mut target.scene,
                (target_node, primitive),
                &source.scene,
                (source_node, source_primitive),
                gcad::asset::projection::Options {
                    width,
                    height,
                    max_distance_mm: max_distance,
                    min_normal_dot,
                    max_missed_fraction,
                },
                padding,
            )?;
            let bytes = target.encode_glb()?;
            let processing = processing_started.elapsed();
            let writing_started = std::time::Instant::now();
            let mut destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            destination.write_all(&bytes)?;
            let timing = serde_json::json!({
                "evaluation": evaluation.as_secs_f64(),
                "derive_and_encode": processing.as_secs_f64(),
                "write": writing_started.elapsed().as_secs_f64(),
                "scope": "Wall-clock evaluation, derivation/validation/GLB encoding, and output open/write. Excludes diagnostic JSON serialization/output and engine work. Write is not an fsync durability measurement. Cache-dependent."
            });
            let mut diagnostic = serde_json::to_value(&report)?;
            diagnostic["processing_seconds"] = timing;
            println!("{}", serde_json::to_string_pretty(&diagnostic)?);
            tracing::info!(output = %output, "wrote output");
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetLod {
            file,
            node,
            output,
            primitive,
            triangles,
            max_error,
            max_uv_error,
            max_surface_error,
            max_surface_p95,
            max_silhouette_difference,
            max_angle,
            samples,
            max_trials,
            edge_length_order,
            lock,
            bake_normals,
            bake_distance,
            bake_padding,
        } => {
            use std::io::Write;
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset")
                    && output.to_ascii_lowercase().ends_with(".glb"),
                "asset-lod requires .gasset input and a new .glb output"
            );
            let limits = gcad::asset::lod::Acceptance {
                max_surface_mm: max_surface_error,
                max_surface_p95_mm: max_surface_p95,
                max_silhouette_difference,
            };
            limits.validate()?;
            let evaluation_started = std::time::Instant::now();
            let asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            let evaluation = evaluation_started.elapsed();
            let processing_started = std::time::Instant::now();
            let node = asset
                .scene
                .nodes
                .iter()
                .position(|n| n.name == node)
                .ok_or_else(|| anyhow::anyhow!("unknown LOD node"))?;
            let (mut scene, skins, mut report) = gcad::asset::lod::derive_node(
                &asset.scene,
                &asset.skins,
                node,
                primitive,
                &lock,
                samples,
                &gcad::asset::lod::Options {
                    target_triangles: triangles,
                    max_error_mm: max_error,
                    max_uv_error,
                    max_angle_degrees: max_angle,
                    max_trials,
                    edge_length_order,
                },
            )?;
            report.accept(limits)?;
            if let Some(size) = bake_normals {
                report.normal_bake = Some(gcad::asset::projection::apply_to_scene(
                    &mut scene,
                    (node, primitive),
                    &asset.scene,
                    (node, primitive),
                    gcad::asset::projection::Options {
                        width: size,
                        height: size,
                        max_distance_mm: bake_distance.unwrap(),
                        min_normal_dot: 0.,
                        max_missed_fraction: 0.,
                    },
                    bake_padding,
                )?);
            }
            let bytes = gcad::asset::glb::encode_skinned_scene(&scene, &skins)?;
            let processing = processing_started.elapsed();
            let writing_started = std::time::Instant::now();
            let mut destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            destination.write_all(&bytes)?;
            let timing = serde_json::json!({
                "evaluation": evaluation.as_secs_f64(),
                "derive_and_encode": processing.as_secs_f64(),
                "write": writing_started.elapsed().as_secs_f64(),
                "scope": "Wall-clock evaluation, derivation/validation/GLB encoding, and output open/write. Excludes diagnostic JSON serialization/output and engine work. Write is not an fsync durability measurement. Cache-dependent."
            });
            let mut diagnostic = serde_json::to_value(&report)?;
            diagnostic["processing_seconds"] = timing;
            println!("{}", serde_json::to_string_pretty(&diagnostic)?);
            tracing::info!(output = %output, "wrote output");
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetRootMotion {
            file,
            node,
            output,
            clip,
            in_place,
            axes,
            rigid,
        } => {
            use std::io::Write;
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset")
                    && output.to_ascii_lowercase().ends_with(".glb"),
                "asset-root-motion requires .gasset input and a new .glb output"
            );
            let mut selected = [false; 3];
            if let Some(axes) = axes {
                anyhow::ensure!(
                    !axes.is_empty(),
                    "root-motion axes must be a nonempty subset of xyz"
                );
                for axis in axes.chars() {
                    let index = match axis {
                        'x' => 0,
                        'y' => 1,
                        'z' => 2,
                        _ => anyhow::bail!("root-motion axes must be a subset of xyz"),
                    };
                    anyhow::ensure!(!selected[index], "duplicate root-motion axis");
                    selected[index] = true;
                }
            }
            let evaluation_started = std::time::Instant::now();
            let asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            let evaluation = evaluation_started.elapsed();
            let processing_started = std::time::Instant::now();
            let node = asset
                .scene
                .nodes
                .iter()
                .position(|n| n.name == node)
                .ok_or_else(|| anyhow::anyhow!("root-motion node not found"))?;
            let clip = asset
                .scene
                .clips
                .iter()
                .position(|c| c.name == clip)
                .ok_or_else(|| anyhow::anyhow!("root-motion clip not found"))?;
            let (bytes, report) = if rigid {
                let (bytes, motion) = gcad::asset::glb::encode_rigid_root_motion(
                    &asset.scene,
                    &asset.skins,
                    clip,
                    node,
                    &in_place,
                )?;
                (bytes, motion.to_json()?)
            } else {
                let (bytes, motion) = gcad::asset::glb::encode_root_motion(
                    &asset.scene,
                    &asset.skins,
                    clip,
                    node,
                    selected,
                    &in_place,
                )?;
                (bytes, motion.to_json()?)
            };
            let processing = processing_started.elapsed();
            let writing_started = std::time::Instant::now();
            let mut destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            destination.write_all(&bytes)?;
            let timing = serde_json::json!({
                "evaluation": evaluation.as_secs_f64(),
                "derive_and_encode": processing.as_secs_f64(),
                "write": writing_started.elapsed().as_secs_f64(),
                "scope": "Wall-clock evaluation, derivation/validation/GLB encoding, and output open/write. Includes trajectory JSON serialization; excludes diagnostic output and engine work. Write is not an fsync durability measurement. Cache-dependent."
            });
            println!("{report}");
            tracing::info!(timing = %serde_json::json!({"processing_seconds": timing}), "processing");
            tracing::info!(output = %output, "wrote output");
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetReduce {
            file,
            output,
            clip,
            max_error,
            max_angle,
            subdivisions,
            max_trials,
        } => {
            use std::io::Write;
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset")
                    && output.to_ascii_lowercase().ends_with(".glb"),
                "asset-reduce requires .gasset input and a new .glb output"
            );
            let evaluation_started = std::time::Instant::now();
            let mut asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            let evaluation = evaluation_started.elapsed();
            let processing_started = std::time::Instant::now();
            let index = asset
                .scene
                .clips
                .iter()
                .position(|c| c.name == clip)
                .ok_or_else(|| anyhow::anyhow!("unknown clip `{clip}`"))?;
            let (reduced, report) = gcad::asset::reduce::reduce(
                &asset.scene,
                &asset.skins,
                &asset.scene.clips[index],
                &gcad::asset::reduce::Options {
                    max_error_mm: max_error,
                    max_angle_degrees: max_angle,
                    subdivisions,
                    max_trials,
                },
            )?;
            asset.scene.clips[index] = reduced;
            let bytes = asset.encode_glb()?;
            let processing = processing_started.elapsed();
            let writing_started = std::time::Instant::now();
            let mut destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            destination.write_all(&bytes)?;
            let timing = serde_json::json!({
                "evaluation": evaluation.as_secs_f64(),
                "derive_and_encode": processing.as_secs_f64(),
                "write": writing_started.elapsed().as_secs_f64(),
                "scope": "Wall-clock evaluation, derivation/validation/GLB encoding, and output open/write. Excludes diagnostic JSON serialization/output and engine work. Write is not an fsync durability measurement. Cache-dependent."
            });
            let mut diagnostic = serde_json::to_value(&report)?;
            diagnostic["processing_seconds"] = timing;
            println!("{}", serde_json::to_string_pretty(&diagnostic)?);
            tracing::info!(output = %output, "wrote output");
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetQuantizeWeights {
            file,
            output,
            max_error,
            max_angle,
            samples,
        } => {
            use std::io::Write;
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset")
                    && output.to_ascii_lowercase().ends_with(".glb"),
                "asset-quantize-weights requires .gasset input and a new .glb output"
            );
            let started = std::time::Instant::now();
            let asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            let evaluated = started.elapsed();
            let (bytes, report) = gcad::asset::quantize::encode(
                &asset.scene,
                &asset.skins,
                &gcad::asset::quantize::Options {
                    samples_per_clip: samples,
                    max_error_mm: max_error,
                    max_angle_degrees: max_angle,
                },
            )?;
            let processing = started.elapsed().saturating_sub(evaluated);
            let writing = std::time::Instant::now();
            let mut destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            destination.write_all(&bytes)?;
            let elapsed_write = writing.elapsed();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "version": 1, "encoding": "UNORM16", "validation": report,
                    "limits": {"max_error_mm": max_error, "max_angle_degrees": max_angle},
                    "encoded_bytes": bytes.len(),
                    "scope": "Sampled weight-only error; excludes other float32 encoding and engine errors. Not a continuous bound.",
                    "processing_seconds": {"evaluation": evaluated.as_secs_f64(),
                        "derive_and_encode": processing.as_secs_f64(), "write": elapsed_write.as_secs_f64(),
                        "scope": "Wall-clock evaluation, quantisation/validation/GLB encoding and buffered open/write; excludes report output, fsync durability and engine work."}
                }))?
            );
            tracing::info!(output = %output, "wrote output");
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetPruneJoints { file, output, keep } => {
            use std::io::Write;
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset")
                    && output.to_ascii_lowercase().ends_with(".glb"),
                "asset-prune-joints requires .gasset input and a new .glb output"
            );
            let started = std::time::Instant::now();
            let asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            anyhow::ensure!(!asset.skins.is_empty(), "asset has no skins to prune");
            let keep = keep
                .iter()
                .map(|name| {
                    asset
                        .scene
                        .nodes
                        .iter()
                        .position(|node| &node.name == name)
                        .ok_or_else(|| anyhow!("protected node `{name}` does not exist"))
                })
                .collect::<Result<Vec<_>>>()?;
            let evaluated = started.elapsed();
            let mut skins = Vec::new();
            let mut remaps = Vec::new();
            for skin in &asset.skins {
                let (derived, report) = skin.prune_palette(&asset.scene, &keep)?;
                skins.push(derived);
                remaps.push(report);
            }
            let bytes = gcad::asset::glb::encode_skinned_scene(&asset.scene, &skins)?;
            let processing = started.elapsed().saturating_sub(evaluated);
            let writing = std::time::Instant::now();
            let mut destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            destination.write_all(&bytes)?;
            let elapsed_write = writing.elapsed();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "version": 1, "scene_nodes_preserved": true, "skins": remaps,
                    "encoded_bytes": bytes.len(),
                    "processing_seconds": {"evaluation": evaluated.as_secs_f64(),
                        "derive_and_encode": processing.as_secs_f64(), "write": elapsed_write.as_secs_f64(),
                        "scope": "Wall-clock evaluation, palette derivation/GLB encoding and buffered open/write; excludes report output and engine work."}
                }))?
            );
            tracing::info!(output = %output, "wrote output");
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetFaceBind {
            file,
            source,
            selector,
            output,
            body,
        } => {
            use std::io::Write;
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset")
                    && output.to_ascii_lowercase().ends_with(".json"),
                "asset-face-bind requires .gasset input and a new .json output"
            );
            let source = gcad::asset::face_author::load(
                std::path::Path::new(&file),
                &vars,
                &source,
                body.as_deref(),
            )?;
            let record = source.capture(&selector)?;
            let bytes = record.to_json()?;
            let mut destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            destination.write_all(&bytes)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "version": 1, "selected_faces": record.selected_face_count(), "record_bytes": bytes.len(),
                    "scope": "Source-bound raw tessellation; no render-mesh preparation or automatic rebinding."
                }))?
            );
            tracing::info!(output = %output, "wrote output");
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetFaceCheck {
            file,
            source,
            selection,
            body,
        } => {
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset"),
                "asset-face-check requires .gasset input"
            );
            let record = gcad::asset::faces::SelectionFile::from_json(&gcad::host::read(
                std::path::Path::new(&selection),
            )?)?;
            let source = gcad::asset::face_author::load(
                std::path::Path::new(&file),
                &vars,
                &source,
                body.as_deref(),
            )?;
            let resolved = source.resolve(&record)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "version": 1, "current": true, "selected_faces": record.selected_face_count(),
                    "selected_triangles": resolved.triangles.len(), "total_triangles": resolved.mesh.triangles.len(),
                    "scope": "Current raw CAD tessellation in source-body local millimetres; excludes render-mesh preparation."
                }))?
            );
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetFaceWeights {
            file,
            node,
            selection,
            output,
            influence,
            boundary,
        } => {
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset")
                    && output.to_ascii_lowercase().ends_with(".glb"),
                "asset-face-weights requires .gasset input and new .glb output"
            );
            let record = gcad::asset::faces::SelectionFile::from_json(&gcad::host::read(
                std::path::Path::new(&selection),
            )?)?;
            let asset = gcad::asset::author::load_with_faces(std::path::Path::new(&file), &vars)?;
            let index = asset
                .scene
                .nodes
                .iter()
                .position(|n| n.name == node)
                .ok_or_else(|| anyhow!("face target node does not exist"))?;
            let policy = match boundary.as_str() {
                "split" => gcad::asset::face_weights::Boundary::Split,
                "reject-shared" => gcad::asset::face_weights::Boundary::RejectShared,
                _ => bail!("unknown face weight boundary policy"),
            };
            let influences: Vec<_> = influence.iter().map(|(n, w)| (n.as_str(), *w)).collect();
            let edited =
                gcad::asset::face_weights::edit_scene(&asset, index, &record, &influences, policy)?;
            let bytes = edited.encode_glb()?;
            use std::io::Write;
            let mut destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            destination.write_all(&bytes)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "version": 1, "node": node, "selected_triangles": edited.selected_triangles,
                    "assigned_vertices": edited.assigned_vertices.iter().flatten().filter(|v| **v).count(),
                    "split_vertices": edited.split_vertices, "boundary": boundary, "encoded_bytes": bytes.len(),
                    "scope": "Selected corner weights replaced; unselected weights preserved. Separate tuples can diverge during deformation, including existing shading seams."
                }))?
            );
            tracing::info!(output = %output, "wrote output");
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetFaceUv {
            file,
            node,
            selection,
            output,
            scale,
            rotation,
            offset,
        } => {
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset")
                    && output.to_ascii_lowercase().ends_with(".glb"),
                "asset-face-uv requires .gasset input and new .glb output"
            );
            let pair = |text: &str| -> Result<[f64; 2]> {
                let values = text
                    .split(',')
                    .map(str::parse::<f64>)
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                values
                    .try_into()
                    .map_err(|_| anyhow!("UV scale/offset requires two comma-separated values"))
            };
            let transform = gcad::asset::uv_edit::Transform {
                scale: pair(&scale)?,
                rotation_degrees: rotation,
                offset: pair(&offset)?,
            };
            transform.validate()?;
            let record = gcad::asset::faces::SelectionFile::from_json(&gcad::host::read(
                std::path::Path::new(&selection),
            )?)?;
            let asset = gcad::asset::author::load_with_faces(std::path::Path::new(&file), &vars)?;
            let index = asset
                .scene
                .nodes
                .iter()
                .position(|n| n.name == node)
                .ok_or_else(|| anyhow!("face target node does not exist"))?;
            let edited = gcad::asset::uv_edit::edit_scene(&asset, index, &record, transform)?;
            let bytes = edited.encode_glb()?;
            use std::io::Write;
            let mut destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            destination.write_all(&bytes)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "version": 1, "node": node, "selected_triangles": edited.selected_triangles,
                    "encoded_bytes": bytes.len(), "scale": transform.scale, "rotation_degrees": rotation, "offset": transform.offset,
                    "scope": "Selected UV sampling coordinates transformed; materials and texture pixels unchanged; skin weights remapped exactly."
                }))?
            );
            tracing::info!(output = %output, "wrote output");
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetFaceMaterial {
            file,
            node,
            selection,
            output,
            surface,
        } => {
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset")
                    && output.to_ascii_lowercase().ends_with(".glb"),
                "asset-face-material requires .gasset input and new .glb output"
            );
            let mut named = std::collections::BTreeMap::new();
            for setting in surface {
                let (key, value) = setting
                    .split_once('=')
                    .ok_or_else(|| anyhow!("surface setting requires KEY=VALUE"))?;
                anyhow::ensure!(
                    named.insert(key.to_string(), value.to_string()).is_none(),
                    "duplicate surface setting"
                );
            }
            let settings = gcad::asset::author::SurfaceSettings::parse(&named)?;
            let record = gcad::asset::faces::SelectionFile::from_json(&gcad::host::read(
                std::path::Path::new(&selection),
            )?)?;
            let asset = gcad::asset::author::load_with_faces(std::path::Path::new(&file), &vars)?;
            let index = asset
                .scene
                .nodes
                .iter()
                .position(|n| n.name == node)
                .ok_or_else(|| anyhow!("face target node does not exist"))?;
            let derived = gcad::asset::face_material::assign(&asset, index, &record, &settings)?;
            let bytes = derived.encode_glb()?;
            use std::io::Write;
            let mut destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            destination.write_all(&bytes)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "version": 1, "node": node, "selected_triangles": derived.selected_triangles,
                    "primitives": derived.source_triangles.len(), "encoded_bytes": bytes.len(),
                    "scope": "Derived material primitives; source asset, selection, vertex attributes and weight values preserved."
                }))?
            );
            tracing::info!(output = %output, "wrote output");
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetFaceResolve {
            file,
            node,
            selection,
        } => {
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset"),
                "asset-face-resolve requires .gasset input"
            );
            let record = gcad::asset::faces::SelectionFile::from_json(&gcad::host::read(
                std::path::Path::new(&selection),
            )?)?;
            let asset = gcad::asset::author::load_with_faces(std::path::Path::new(&file), &vars)?;
            let index = asset
                .scene
                .nodes
                .iter()
                .position(|n| n.name == node)
                .ok_or_else(|| anyhow!("face target node does not exist"))?;
            let selections = asset.resolve_face_primitives(index, &record)?;
            let primitives = &asset.scene.meshes[asset.scene.nodes[index].mesh.unwrap()].primitives;
            if selections.len() > 1 {
                let results: Vec<_> = selections.iter().zip(primitives).enumerate().map(|(i,(triangles, primitive))| serde_json::json!({
                    "primitive": i, "triangles": triangles, "selected_triangles": triangles.len(), "total_triangles": primitive.geometry.triangles.len()
                })).collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "version": 2, "current": true, "node": node, "selected_faces": record.selected_face_count(),
                        "selected_triangles": selections.iter().map(Vec::len).sum::<usize>(), "primitives": results,
                        "scope": "Prepared node-local mesh from this evaluation; triangle indices are local to each primitive and transient."
                    }))?
                );
                return Ok(());
            }
            let triangles = &selections[0];
            let mesh = &primitives[0].geometry;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "version": 1, "current": true, "node": node, "primitive": 0,
                    "selected_faces": record.selected_face_count(), "selected_triangles": triangles.len(),
                    "total_triangles": mesh.triangles.len(), "triangles": triangles,
                    "scope": "Prepared node-local mesh from this evaluation; indices are transient. Source record remains unchanged."
                }))?
            );
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetCapabilities { file } => {
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset"),
                "asset-capabilities requires a .gasset file"
            );
            let started = std::time::Instant::now();
            let asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            let evaluated = started.elapsed();
            let encoding = std::time::Instant::now();
            let report = gcad::asset::capabilities::inspect(&asset.scene, &asset.skins);
            let inspected = encoding.elapsed();
            let mut output = serde_json::to_value(&report)?;
            output["processing_seconds"] = serde_json::json!({
                "evaluation": evaluated.as_secs_f64(),
                "encode_and_inspect": inspected.as_secs_f64(),
                "scope": "Wall-clock evaluation and in-memory GLB encoding/inspection; excludes report serialization, output I/O and engine work. Cache-dependent."
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
            anyhow::ensure!(
                report.exportable,
                "asset cannot be encoded as GLB; see capability report"
            );
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetReport {
            file,
            samples,
            shading,
        } => {
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset"),
                "asset-report requires a .gasset file"
            );
            anyhow::ensure!(
                (2..=10001).contains(&samples),
                "samples must be between 2 and 10001"
            );
            let start = std::time::Instant::now();
            let asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            let loaded = start.elapsed();
            let report = gcad::asset::report::inspect_with_shading(
                &asset.scene,
                &asset.skins,
                samples,
                shading,
            )?;
            let inspected = start.elapsed().saturating_sub(loaded);
            let mut output = serde_json::to_value(&report)?;
            output["processing_seconds"] = serde_json::json!({
                "evaluation": loaded.as_secs_f64(),
                "diagnostics": inspected.as_secs_f64(),
                "scope": "Wall-clock evaluation and sampled diagnostics; excludes report serialization, output I/O and engine work. Cache-dependent."
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
            tracing::info!(
                evaluation_seconds = loaded.as_secs_f64(),
                report_seconds = inspected.as_secs_f64(),
                "report built"
            );
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::AssetBind {
            file,
            node,
            output,
            joints,
            blend,
            chain,
            deferred_skins,
        } => {
            use gcad::asset::skin::{Assignment, Skin};
            use std::io::Write;
            anyhow::ensure!(
                file.to_ascii_lowercase().ends_with(".gasset"),
                "asset-bind requires a .gasset file"
            );
            let asset = gcad::asset::author::load_for_binding_deferred(
                std::path::Path::new(&file),
                &vars,
                &node,
                &deferred_skins,
            )?;
            let node_index = asset
                .scene
                .nodes
                .iter()
                .position(|n| n.name == node)
                .ok_or_else(|| anyhow!("unknown mesh node"))?;
            let joint_indices = joints
                .iter()
                .map(|name| {
                    asset
                        .scene
                        .nodes
                        .iter()
                        .position(|n| &n.name == name)
                        .ok_or_else(|| anyhow!("unknown joint `{name}`"))
                })
                .collect::<Result<Vec<_>>>()?;
            let assignment = if let Some(blend) = blend {
                let parts: Vec<_> = blend.split(',').collect();
                anyhow::ensure!(parts.len() == 3, "blend expects AXIS,START,END");
                let axis = match parts[0] {
                    "x" => 0,
                    "y" => 1,
                    "z" => 2,
                    _ => bail!("blend axis must be x, y or z"),
                };
                Assignment::Linear {
                    axis,
                    start_mm: parts[1].parse()?,
                    end_mm: parts[2].parse()?,
                }
            } else {
                Assignment::Rigid
            };
            let skin = if let Some(chain) = chain {
                let parts: Vec<_> = chain.split(',').collect();
                anyhow::ensure!(parts.len() >= 3, "chain expects AXIS,KNOT0,KNOT1,...");
                let axis = match parts[0] {
                    "x" => 0,
                    "y" => 1,
                    "z" => 2,
                    _ => bail!("chain axis must be x, y or z"),
                };
                let knots = parts[1..]
                    .iter()
                    .map(|v| v.parse::<f64>())
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                Skin::assign_chain(&asset.scene, node_index, joint_indices, axis, &knots)?
            } else {
                Skin::assign(&asset.scene, node_index, joint_indices, assignment)?
            };
            let bytes = asset.weight_file(&skin)?.to_json()?;
            let mut destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&output)?;
            destination.write_all(&bytes)?;
            println!(
                "wrote {output}; reference it with `skin {node} weights=PATH` relative to the asset file"
            );
            Ok(())
        }
        #[cfg(feature = "game-assets")]
        Command::Check { file, .. } if file.to_ascii_lowercase().ends_with(".ifc") => {
            let text = std::fs::read_to_string(&file)?;
            let ifc = gcad_brep::ifc_read::Ifc::parse(&text)?;
            let problems = ifc.problems();
            for problem in &problems {
                println!("ERROR  {problem}");
            }
            anyhow::ensure!(problems.is_empty(), "{} problems in {file}", problems.len());
            println!("{} entities, schema {}", ifc.entities.len(), ifc.schema);
            println!("every reference is defined");
            println!("every element is in a storey");
            println!("every opening voids a host");
            Ok(())
        }
        Command::Check { file, time, .. } if file.to_ascii_lowercase().ends_with(".gasset") => {
            let start = std::time::Instant::now();
            let asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
            println!(
                "asset valid: {} meshes, {} nodes, {} skins",
                asset.scene.meshes.len(),
                asset.scene.nodes.len(),
                asset.skins.len()
            );
            if time {
                println!("elapsed: {:.3}s", start.elapsed().as_secs_f64());
            }
            Ok(())
        }
        Command::Check { file, .. }
            if gcad::drafting::is_drawing(std::path::Path::new(&file)) =>
        {
            check_drawing(&file, &vars)
        }
        Command::Check { file, time, strict } => check(&file, &vars, time, strict),
        Command::Measure { file, what } => measure(&file, &what.join(" "), &vars),
        Command::Skincheck { file } => skincheck(&file, &vars),
        Command::CheckMesh { file, bound } => check_mesh(&file, &vars, bound),
        Command::Inspect {
            file,
            output,
            report,
            view,
            part,
            at,
            span,
            grid,
            mark,
            pick,
            zoom,
            wire,
            path,
            line,
        } => {
            if let Some(report) = report {
                return inspect_report(&file, &report, &vars);
            }
            let output = output.ok_or_else(|| anyhow!("give an output picture, or `--report out.pdf|.csv` for a scan"))?;
            let run = load(&file, line, &vars)?;
            finished(&run)?;
            let marks = mark
                .iter()
                .enumerate()
                .map(|(k, text)| {
                    let (name, point) = match text.split_once('=') {
                        Some((name, point)) => (name.to_string(), point),
                        None => (format!("m{}", k + 1), text.as_str()),
                    };
                    parse_point(point)
                        .map(|p| (name, p))
                        .map_err(|e| anyhow!(e))
                })
                .collect::<Result<Vec<_>>>()?;
            let picture = gcad::inspect::inspect(
                &run.model,
                &gcad::inspect::Options {
                    view: gcad::inspect::view(&view)?,
                    centre: at,
                    span,
                    part,
                    grid,
                    marks,
                    picks: pick,
                    zoom,
                    wire,
                    path,
                },
            )?;
            picture.canvas.save(&output)?;
            gcad::inspect::record_view(std::path::Path::new(&file), &picture.frame)?;
            print!("{}", picture.report);
            Ok(())
        }
        Command::Calc { what } => {
            match what {
                CalcKind::Oring {
                    application,
                    diameter,
                    cs,
                    pressure,
                    material,
                    clearance,
                    ring,
                    formulas,
                } => {
                    let design = gcad::calc::oring::design(&gcad::calc::oring::Input {
                        application,
                        diameter,
                        cross_section: cs,
                        pressure_bar: pressure,
                        material,
                        clearance,
                        ring,
                    })?;
                    println!("{}", gcad::calc::oring::report(&design).render(formulas));
                }
                CalcKind::Thread {
                    size,
                    material,
                    class,
                    nut_factor,
                    depth,
                    through,
                    formulas,
                } => {
                    let report = gcad::calc::thread::report(&gcad::calc::thread::Input {
                        thread: gcad::calc::thread::find(&size)?,
                        material: gcad::calc::materials::find(&material)?,
                        class,
                        nut_factor,
                        depth,
                        through,
                    })?;
                    println!("{}", report.render(formulas));
                }
                CalcKind::Fit {
                    pair,
                    nominal,
                    formulas,
                } => {
                    let fit = gcad::calc::fit::fit(&pair, nominal)?;
                    println!("{}", gcad::calc::fit::report(&fit).render(formulas));
                }
                CalcKind::Material { name, formulas } => {
                    let material = gcad::calc::materials::find(&name)?;
                    println!(
                        "{}",
                        gcad::calc::materials::report(material).render(formulas)
                    );
                }
                CalcKind::Bearing {
                    name,
                    radial,
                    axial,
                    rpm,
                    load,
                    formulas,
                } => {
                    let report = gcad::calc::bearing::report(&gcad::calc::bearing::Input {
                        bearing: gcad::calc::bearing::find(&name)?,
                        radial_kn: radial,
                        axial_kn: axial,
                        rpm,
                        load,
                    })?;
                    println!("{}", report.render(formulas));
                }
            }
            Ok(())
        }
        Command::Parts { action } => {
            match action {
                PartsAction::List { kind } => {
                    println!("{}", gcad::calc::parts::list(kind.as_deref())?)
                }
                PartsAction::Show { spec } => println!("{}", gcad::calc::parts::show(&spec)?),
            }
            Ok(())
        }
        Command::Lsp => lsp::serve(),
        Command::PanicProbe { message } => panic!("{message}"),
        Command::Docs => {
            print!("{}", include_str!("../docs/format.md"));
            Ok(())
        }
        Command::Query {
            file,
            selector,
            line,
        } => query(&file, &selector, line, &vars),
        Command::Export {
            file,
            output,
            section,
            tris,
            max_error,
            height,
            scale,
            centre,
        } => {
            let fit = gcad_mesh::gltf::Fit {
                height,
                scale,
                centre,
            };
            if !fit.is_none() {
                anyhow::ensure!(
                    output.to_ascii_lowercase().ends_with(".glb"),
                    "--height, --scale and --centre apply to a .glb export"
                );
            }
            let fitted = |output: &str| -> Result<()> {
                if !fit.is_none() {
                    let glb = gcad_mesh::gltf::fit(&std::fs::read(output)?, &fit)?;
                    std::fs::write(output, glb)?;
                }
                Ok(())
            };
            #[cfg(feature = "game-assets")]
            if file.to_ascii_lowercase().ends_with(".gasset") {
                anyhow::ensure!(section.is_none(), "asset export does not support --section");
                anyhow::ensure!(
                    output.to_ascii_lowercase().ends_with(".glb"),
                    "asset export currently supports .glb only"
                );
                let asset = gcad::asset::author::load(std::path::Path::new(&file), &vars)?;
                let bytes = asset.encode_glb()?;
                std::fs::write(&output, bytes)?;
                fitted(&output)?;
                println!("wrote {output}");
                return Ok(());
            }
            if gcad::drafting::is_drawing(std::path::Path::new(&file)) {
                let drawing = gcad::drafting::run(std::path::Path::new(&file), &vars)?;
                if let Some((line, error)) = drawing.failed() {
                    bail!("line {}: {}: {error:#}", line.number, line.text);
                }
                for written in gcad::drafting::write(&drawing, &output)? {
                    println!("wrote {written}");
                }
                return Ok(());
            }
            let mut run = load(&file, None, &vars)?;
            finished(&run)?;
            for line in run.model.scene.budget(tris, max_error) {
                tracing::warn!("{line}");
            }
            if let Some(section) = section {
                if !output.to_ascii_lowercase().ends_with(".svg") {
                    bail!("--section only applies to an .svg drawing");
                }
                let parts = run.model.parts();
                std::fs::write(
                    &output,
                    gcad::drawing::drawing_noted(&parts, Some(section), &run.model.hole_notes),
                )?;
                return Ok(());
            }
            export::export_model(&run.model, std::path::Path::new(&file), &output)?;
            fitted(&output)
        }
        Command::Sim {
            file,
            quiet,
            remote: true,
            max_minutes,
            max_price,
            ..
        } => simulate_remote(
            &file,
            &vars,
            gcad::remote::Limits {
                minutes: max_minutes,
                price_cents: max_price,
            },
            quiet,
        ),
        Command::Remote { action } => remote(action),
        Command::Log { action } => log_command(action),
        Command::Config { action } => config_command(action),
        Command::GpuBench => {
            let bench = gcad::flow::bench::run(&gcad::flow::gpu::open()?)?;
            println!(
                "{}",
                serde_json::to_string(&gcad_sims_proto::GpuBench {
                    gpu: bench.gpu,
                    tflops: (bench.tflops * 10.0).round() / 10.0,
                    bandwidth_gbs: bench.bandwidth.round(),
                })?
            );
            Ok(())
        }
        Command::SimJob { job, out, quiet } => {
            let _listening = (!quiet).then(progress_on_stderr);
            gcad::remote::run_job(std::path::Path::new(&job), std::path::Path::new(&out))
        }
        Command::Sim {
            file,
            dry_run,
            quiet,
            ..
        } => {
            let _listening = (!quiet).then(progress_on_stderr);
            simulate(&file, &vars, dry_run)
        }
        Command::Materials { file } => {
            println!(
                "{}",
                gcad::model::materials::table(file.as_deref().map(std::path::Path::new))?
            );
            Ok(())
        }
        Command::Nest {
            file,
            stock,
            gap,
            trim,
            thickness,
            grain,
            parts,
            edged,
            edge,
        } => {
            let run = load(&file, None, &vars)?;
            finished(&run)?;
            let names = gcad::nest::pick(&run.model, &parts)?;
            let mut pieces = gcad::nest::panels(&run.model, &names, thickness)?;
            gcad::nest::mark_edges(&mut pieces, &edge)?;
            let layout = gcad::nest::nest(
                pieces,
                gcad::nest::Options {
                    stocks: gcad::nest::stock_sizes(&stock)?,
                    gap,
                    trim,
                    grain,
                    edged,
                },
            )?;
            print!("{}", layout.report());
            Ok(())
        }
        Command::Schedule {
            file,
            kind,
            csv: _,
            json,
            svg,
            rates,
        } => {
            let run = load(&file, None, &vars)?;
            finished(&run)?;
            let rates = rates
                .map(|path| {
                    gcad::model::arch::Rates::parse(&std::fs::read_to_string(&path)?)
                })
                .transpose()?;
            let table = run.model.schedule(&kind, rates.as_ref())?;
            if json {
                print!("{}", table.json());
            } else if svg {
                print!("{}", gcad::drafting::table_svg(&kind, &table));
            } else {
                print!("{}", table.csv());
            }
            Ok(())
        }
        Command::Bom { file, csv } => {
            let run = load(&file, None, &vars)?;
            finished(&run)?;
            let items = gcad::bom::items(&run.model, std::path::Path::new(&file));
            if csv {
                print!("{}", gcad::bom::csv(&items));
            } else {
                println!("{}", gcad::bom::table(&items));
            }
            Ok(())
        }
        Command::Render {
            file,
            output,
            explode,
            flow,
            sun,
            lines,
            turns,
            clip,
            times,
        } => {
            if gcad::sim::is_sim(std::path::Path::new(&file)) {
                let run = load(&file, None, &vars)?;
                finished(&run)?;
                let spec = gcad::sim::spec(&run.model).expect("a .gsim file runs as a simulation");
                if flow {
                    let result = gcad::sim::result_path(std::path::Path::new(&file));
                    let outcome = gcad::sim::Outcome::read(&result)?;
                    return gcad::plot::flow(&outcome.slices, &output);
                }
                let result = gcad::sim::result_path(std::path::Path::new(&file));
                if lines {
                    return gcad::sim::render_lines(spec, &result, &output);
                }
                return gcad::sim::render(spec, &result, &output);
            }
            let run = load(&file, None, &vars)?;
            finished(&run)?;
            if !run.model.clouds.is_empty()
                && (run.model.clouds.iter().any(|(_, c)| c.deviation.is_some())
                    || (run.model.solids().is_empty() && run.model.meshes().is_empty()))
            {
                return gcad::cloud_render::render_clouds(&run.model, &output);
            }
            let parts = run.model.exploded_parts(if explode { 1.0 } else { 0.0 });
            let parts: Vec<_> = parts.iter().map(|(s, c)| (s, *c)).collect();
            let mut meshes = run.model.mesh_shading();
            meshes.extend(run.model.fur_shading());
            meshes.extend(run.model.underlay_shading());
            if let Some(turns) = turns {
                let times = if times.is_empty() { vec![0.0] } else { times };
                let rows = render::posed_rows(&run.model, clip.as_deref(), &times)?;
                return render::render_sheet(&parts, &rows, turns, &output);
            }
            if sun {
                let direction = run
                    .model
                    .sun_direction()
                    .ok_or_else(|| anyhow!("`--sun` needs a `sun lat= date= time=` line in the file"))?;
                return render::render_with_sun(&parts, &meshes, direction, &output);
            }
            render::render_with_meshes(&parts, &meshes, &output)
        }
        #[cfg(feature = "view")]
        Command::View { file, select, line } => {
            gcad::view::run(file.map(Into::into), select, line, vars)
                .map_err(|error| anyhow!("{error}"))
        }
        #[cfg(not(feature = "view"))]
        Command::View { .. } => {
            bail!("this gcad was built without the viewer; rebuild with the `view` feature")
        }
    }
}
