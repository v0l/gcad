# Changelog

All notable changes to gcad are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.10.0] - 2026-12-30

### Added
- Logging: every run except `lsp`, `log` and `config` writes a rotating log with a startup block, command durations, failure causes and panic backtraces; `gcad log path|level|tail|export`.
- Settings: `gcad config` reads and writes one versioned TOML store, which the viewer also uses.
- Releases ship a `.deb`, publish it to the apt repository, and include an AUR `PKGBUILD`.

### Changed
- The remote simulation token is kept in the system credential store.
- Linux builds no longer need `libdbus`.
- `gcad2glb` reports whether it used the cache on stderr.
- Updated `egui_bench`.

### Fixed
- Operations refuse NaN sizes and tolerances instead of accepting them.

## [0.9.0] - 2026-11-25

### Added
- Standard parts and bearings: a parts catalogue with sources, `gcad bearing` calculator, bearing parts with SKF shoulders, o-ring groove scoring, and `gcad check --strict`. New checks warn about a bearing seat without a shoulder, thread engagement by material, a screw in a hole under its tap drill, non-standard screw lengths, and unknown standards or nut sizes.
- IFC: `gcad export house.gcad house.ifc` writes IFC4 with fire ratings, grids and curtain wall quantities, prism bodies as extruded solids, and assemblies with part transforms. A vendor IFC imports as a part and its outlines and underlays draw in views.
- Drawings: `.gdwg` sheets with plans, elevations, sections, hatches, tags, auto dimensions, viewports and a drawing list, exported to DXF with layers, and contours in plans.
- Meshes: mesh-only architecture (walls with openings, doors, windows, slabs, roofs, stairs, railings and columns) without the B-rep kernel.
- `repeat of=<building>` places building instances.
### Added
- Buildings, stage F (#353), more: `check sunhours`, `check solargain`, `check route`, `check escape`, `check driveway`, `gcad render --sun`, `terrain contour file.dxf`, `plan L0 contours=500`; a failed check now fails `gcad check` unless the line says `warn`.
- Buildings, stage F (#353): `terrain` from points or a grid, `pad`, `cut_fill`, `site_boundary` with setbacks, `road`, `retaining`, `tree`, `sun lat= date= time=`, and `check uvalue|heatloss|bridges|daylight|stairs|ramps|doors|egress|rooms|compartments|shadow`.
- Buildings, stage D (#351): `plan`, `rcp`, `elevation`, `section a-a x,y x,y`, `hatch`, `tag`, `dim auto`, `northarrow`, `scalebar`, `viewport`, `drawinglist` and `sheet number=` in `.gdwg`, DXF export with layers by element class, and `examples/architecture/house.gdwg`.
- Buildings, stage E (#352): `gcad export house.gcad house.ifc` writes IFC4 (project, site, building, storeys, walls with material layer sets and `Pset_WallCommon`, slabs, roofs, stairs and flights, railings, columns, beams, doors and windows with openings that void and fill, spaces with `NetFloorArea`, `GrossFloorArea`, `Height` and `NetVolume`, colours, stable GlobalIds); `import model.ifc` reads the geometry as an underlay; `gcad check model.ifc` checks references, storeys and openings; `underlay plan.png scale=1:100 dpi=100` sizes an image reference.
- Buildings, stage C (#350): `room` with name, number and finishes, `room_separator`, `zone`, `area_scheme`, and `gcad schedule file doors|windows|rooms|areas|zones|finishes|walls|slabs|roofs|stairs|columns|materials|members --csv|--json|--svg [--rates rates.toml]` with net wall areas after openings, quantities per material and layer, and cost columns; `schedule doors place=x,y` draws the table in a `.gdwg`.
- Point clouds, part 2 of 6 (gcad #445): `crop`, `downsample`, `denoise`, `normals`, `move`, `rotate`, `scale`, `transform`, `merge`, `colour` and `info` on clouds, and `examples/clouds/clean.gcad`.
- Point clouds, part 5 and 6 (gcad #448): `mesh scan poisson|pivot`, `fill`, `clean`, `smooth m taubin`, `decimate m to=|ratio=`, `points`, `sample`, PLY meshes with vertex colours, and `examples/clouds/reconstruct.gcad`.

## [0.8.0] - 2026-11-16

### Added
- Point clouds, part 1 of 6 (gcad #444): the `gcad-cloud` crate (`Cloud`, a kd-tree, uniform sampling, PLY, XYZ, PTS, CSV, E57 and LAS/LAZ import, PLY, XYZ, E57 and LAS/LAZ export, builds for wasm32), the `cloud` op (`scan: cloud file.laz max_points=1000000`, `scan=N` for an E57 scan), `scan.points` and bounds as values, `gcad check` and `gcad export` for clouds, and a point cloud viewer with colour by rgb, intensity, height, normal or class. The rest of the point cloud operations are `missing` rows in `docs/ops.md` with their tests written.
- Buildings, stage A (#348): `units`, `building`, `level` and `grid` datums usable as heights and points (`top=L1-300`, `A1+0,500`), `gridfile`, layered `wall_type`s and `wall`s (straight, polyline, closed, arc, from a profile, justified, offset, sloped, battered, with pilasters, stacked types) with one body per layer, automatic L and T joins and `wall_join`, `wall_sweep`, `wall_cut`, and hosted `opening`, `door`, `window` and `garage_door` that cut every layer, move with their wall and can come from a part file. Wall faces work as selectors. See `examples/architecture/house.gcad`.
- Buildings, stage B1 (#384): layered and sloped `slab`s with `slab_opening`s, strip and pad `foundation`s, `ground_slab`s inside a wall loop, rectangular `room`s found from the walls with `ceiling`s and `floor_finish`es, and structure from `member` sections: `column`, `column_grid`, `beam`, `joist` and king, queen and fink `truss`es. The example house has its first floor slab.
- The material library has `block`, `plaster` and `tile`; `air` in a wall type is a cavity with no body.
- `gcad check-mesh file.gcad [--bound 0.03]` builds a file with the kernel and with gcad-mesh and reports each body's volume, bounding box and colour difference, failing above the bound.
- The kernel runs `extrude d open=1` (a wall without caps, as its own body), `torus d tube at=` and `extrude d scale=0` (a cone), so files using them build the same through `gcad export` and the mesh-only path.

- Buildings, stage B2: `stair`s (straight and shaped, risers and treads worked out, stringers, `stair_cut`), `ramp`s and `ladder`s, `roof`s (gable, hip, shed, flat, mansard, gambrel, barrel), per-edge pitch and roof edge selectors, joined and extruded roofs, walls built up to the roof underside, `chimney`s, dormers and skylights, gutters, downpipes and parapets, railings, glass balustrades and handrails, curtain walls, louvres, fins and balconies. The example house now has a first floor, a stair, a balcony, a roof and a chimney.
- `gcad lsp` is a language server for `.gcad` and `.gasm` files, so editors and agents get diagnostics and completions (#510). Game-asset files are included in the default build.
- Mesh bodies: `plate` thickens a surface patch with a smoothed rim (armour), `fur` grows hair cards on a body (#466), the `metal` material, and part selection falloff that fades across the seam, with a relaxed seam after `pinch`.

### Fixed
- Wall prisms build the same bytes every run.
- `repeat` with many copies no longer blows up memory.
- Clouds draw around their centre and keep their colour mode in the viewer.
- gcad-mesh flat solid bodies without a `color` are the kernel's grey (0.7) instead of the sculpt blue, so the two GLBs match.
- gcad-mesh refuses `extrude scale=0` on a profile with holes, as the kernel does.

## [0.7.0] - 2026-11-09

### Added
- gcad-mesh `extrude d open=1` leaves the end caps off: a single-sided wall (glass tubes).
- gcad-mesh `torus d tube at= around= sides=` makes a ring in the current plane (rims, tyres, handles) as its own part.
- gcad-mesh runs `ngon`, `ellipse` and `extrude ... scale=` (frustums and cones) without the kernel, and `blob ... mode=shell segments=N` makes a low-poly UV ellipsoid shell (`N*N` triangles) for game props.
- The plan for buildings: `docs/architecture.md` (levels, grids, layered walls, hosted doors and windows, slabs, roofs, stairs, rooms, schedules, plans, IFC, site checks, and the mesh subset for games) and the operations in `docs/ops.md` as `missing`, each with its test already written and ignored in `tests/arch.rs`.
- `gcad2glb` is a library a game links to build `.gcad` and `.gasm` files at runtime: `gcad2glb::Assets::from_source` and `from_path` give bodies, parts, skins, clips, morph targets with per-clip weights, LODs and baked normal maps for mesh and solid files alike, plus `bounds`, `fit`, `to_glb` (the same bytes as `gcad export`) and a stable `cache_key`. The mesh-only build (`default-features = false`) adds about 1 MB to a game and builds for wasm32; `brep` adds solids and assemblies. The `gcad2glb` command is now a thin wrapper over it and also writes `.gasm` assemblies, one mesh per placed part. See `docs/gcad2glb.md`.
- `gcad2glb` writes files that mix solid and mesh bodies, through the new `gcad-brep` crate, byte for byte the same GLB as `gcad export` (`examples/mesh/bracket_mascot.gcad`). `cargo build -p gcad2glb --no-default-features` keeps the mesh-only tool.
- `cargo build -p gcad --no-default-features` builds the CLI without the viewer (no egui or wgpu).
- `gcad2glb` keeps a content-addressed asset cache: `Sources::key` covers the text, its includes, the files it names, the options and the gcad version. `AssetCache` stores `<key>.glb` with a sidecar and prunes by size and age, `gcad2glb --cache DIR` copies a hit instead of building, `gcad2glb key` prints the key, `gcad2glb bake SRC OUT` builds a whole asset folder with an `index.json`, and `bake --check` lists stale entries. See `docs/gcad2glb.md`.
- The `gcad-mesh` crate builds mesh and rig models from gcad text with no CAD kernel, egui or wgpu, for games to run at startup. It builds for wasm32, iOS and Android, has a C ABI (`crates/gcad-mesh/include/gcad_mesh.h`), and `crates/gcad-mesh-viewer` is a macroquad example. See `docs/gcad-mesh.md`.
- Sculpting with brushes: `brush` (draw, clay, inflate, smooth, pinch, crease, slash, flatten, trim, polish, move, snake hook, nudge, stamp) with falloff profiles, `dab`, `stroke`, `mask`, `level`, `layer`, `remesh dynamesh` and `finish decimate= max_error= focus=` to decimate once at the end.
- `block ... round=` makes a rounded box for mesh blockouts.
- `corrective NAME bone= axis= from= to=` records a sculpt that blends in as a bone turns, written to the GLB as a morph target with weights in every clip. `refine joints` adds rings at the joints before `skin auto`.
- `bake normals size=N` writes a tangent-space normal map of the full-detail sculpt into the GLB, and `lod` writes lower-detail meshes beside it.
- `gcad export --tris N` or `--max-error E` (and `gcad2glb --tris N`) decimate unskinned bodies on export. Solid part files and solid bodies export to GLB too.
- `gcad inspect --zoom x,y,z,r --wire --path x,y,z` frames a close-up, draws triangle edges and previews where a stroke lands.
- The viewer draws mesh vertex colours, gloss and textures, has an animation card with a skeleton overlay and one timeline for mesh and asset clips, and drops to a lower detail mesh while editing dense meshes.
- `gcad calc oring`, `gcad calc thread`, `gcad calc fit` and `gcad calc material` work out o-ring glands, thread sizes, tap drills, clearance holes, torques, ISO 286 fits and material data, each with its sources. The `oring_groove` op cuts the groove `gcad calc oring` works out.

### Fixed
- `gcad2glb` wrote flat-solid files (`rect`, `circle`, `extrude` only, like the kids-free-games props) through gcad-mesh's flat extruder, so its GLB differed from `gcad export`; it now runs them through gcad-brep and the bytes match.

### Changed
- gcad is split into a workspace of crates: gcad-parse, gcad-calc, gcad-host, gcad-geom, gcad-plot, gcad-brep, gcad-drafting, gcad-render, gcad-sim, gcad-remote, gcad-view and gcad2glb. Every output is byte-identical and the `gcad::` paths are kept. A change in the viewer rebuilds in 6 s instead of 29 s. See `docs/gcad-crates.md`.
- `gcad skincheck f.gcad` scores a skin: weight jumps across edges, contested and unrelated weights, rigid cores, slivers in joint zones, and triangles that flip, squash or stretch over every clip key. See `docs/skinning.md`.
- `skin smooth bone= sphere= r= passes=` smooths the weights already bound; `skin paint` takes a stroke of points, negative strength and `mirror=x`; `skin mirror` and `skin normalize`.
- The viewer's weights card colours the mesh by one bone's weight, by influence count or by skincheck problems, and its weight brush (add, remove, smooth, mirror) writes `skin paint` and `skin smooth` lines to the file.
- `bone ... twist=N` splits a limb bone into segments that share the roll of the next bone, baked into GLB clips; `skin blend dq=` poses with dual quaternion skinning in gcad's own views.
- A `.gasset` `source` can be a mesh body: its `bone`, `skin` and `clip` lines become a skin and clips, so sculpted characters get joint pruning, weight quantisation, collision, LOD and FBX. See `examples/game-assets/creature.gasset`.
- Wixely's game-assets fork, merged with its history, behind the `game-assets` cargo feature:
  `.gasset` files, the `gcad asset-*` commands, the asset viewer, sprite sheets, collision
  shapes, LODs and experimental FBX. Default builds are unchanged. See
  `docs/game-assets-overview.md`.
- `gcad export f.gcad f.glb --height H` (or `--scale K`) and `--centre` fit a GLB to a game's
  units under one `model` root node; `gcad2glb` takes the same flags.
- `gcad render f.gcad sheet.png --turns N --clip C --times a,b,c` draws a turntable sheet, one
  row per pose.
- `tools/bvh-retarget` turns BVH mocap takes into `clip` and `key` lines for a gcad rig.
- Rigging for mesh bodies: `bone`, `skin auto|part|paint`, `pose`, `clip` and `key`, linear blend skinning, and GLB export with skin and animations.
- `collision NODE shape=box|sphere|capsule|hull|mesh` in `.gasset` files declares a physics
  shape for a mesh node without naming an engine. gcad fits boxes, spheres, capsules and
  capped convex hulls to the node's mesh and writes them to the node's
  `extras.gcad_collision` in the GLB. Declared nodes are collision only unless they say
  `render=yes`. Scale clips and skinned meshes are refused because a physics shape cannot
  follow them. See `docs/game-assets-collision.md`.
- The asset viewer has Visual, Both and Collision views. Fitted shapes draw as solid
  surfaces, and clicking one selects its node, with the shape added to the copied reference.
- Brush `alpha=file.png` greyscale stamps (relative to the part file) and `size=40px` radii in pixels of the last `gcad inspect` view, recorded in a `<file>.view` sidecar.

### Changed
- `skin auto` now uses bone heat weights (the method behind Blender's automatic weights), solved in-crate with a block conjugate gradient: weights follow the surface, the middle of every bone stays rigid, and a vertex takes weight only from a bone's parent and children. The creature's hind legs no longer fold into spikes. `method=smooth` smooths distance weights instead, and `skin auto method=distance power=4` gives the old weights; rigged GLBs made from `skin auto` change.

## [0.6.1] - 2026-11-03

### Added
- OBJ export writes per-vertex colours, so soft colour borders survive in other renderers.

### Fixed
- Release build: `Cargo.lock` now locks `egui_bench` from crates.io.

## [0.6.0] - 2026-11-03

### Added
- Mesh bodies with blob, limb and remesh ops, and sculpt ops: refine, crease, pinch, flatten, noise, relax and decimate.
- A fox example built from mesh bodies, with part colours and a mouth placed from picks.
- `gcad inspect` has a normal view with a grid, marks and picks.
- Simulation errors show as a toast in the viewer.
- Soft colour borders in the viewer.
- `history` in the viewer opens the part or assembly as it was at any earlier commit, read from git into memory, with no checkout. Saving is blocked while viewing a revision. `working copy` goes back.

### Changed
- Cuts that fail retry with a nudged tool, using the kernel's own nudge retry instead of gcad's merge retry (closes #138).

## [0.5.3] - 2026-11-01

### Fixed
- Copy and paste work again and links open in the browser, which the egui 0.37 bump had broken.

## [0.5.2] - 2026-10-31

### Fixed
- The web build compiles again on egui 0.37, and dropping a file on it reads the file asynchronously.

## [0.5.1] - 2026-10-31

### Added
- `gcad nest` packs flat parts onto stock sheets with guillotine cuts, with mixed stock sizes, edged stock and a waste report, and a `.gdwg` operation for it.

### Changed
- egui and eframe 0.37, which keeps the window running on Wayland when its workspace is hidden.

## [0.5.0] - 2026-10-19

### Added
- Drawings: `label` points at faces, holes, edges or points and gcad places the text in a column
  beside the view where it overlaps nothing; hole labels write their own size, count and tap.

### Changed
- Drawing PDFs are written with lopdf and their content streams are compressed.
- Drawing notes keep off the views.

## [0.4.0] - 2026-10-14

### Added
- The viewer shows the sims server: a `run on server` button, the balance and running jobs on
  a `server` toggle, and a `sims server` card with the account, runners on this build, the run
  limits, recent runs and cancel. `make account`, `buy credit` and `copy id` work from it. Buying credit opens
  https://apexstrata.ie/shop/gcad-sim-credit/ when the server names no shop.
- The skill offers the sims server on slow hardware and tells an agent to ask before spending.
- Remote runs pair a gcad with any runner of the same major and minor version, not the same
  commit, so a runner no longer goes stale with every code change. A test decodes stored jobs
  and fails when the job layout changes without a minor bump.
- A standard material library of about 210 metals, plastics, 3D printing materials, rubbers,
  timbers, boards, construction materials, stone, ground, insulation, glass and composites.
  Every entry states density, stiffness, Poisson's ratio, strength, conductivity, expansion,
  specific heat, colour, roughness, metallic and a texture, and a test fails if one does not. A
  project table named like one keeps every key it does not give.
- Specific heat: `cp` in `materials.toml` and `material ... cp=`, J/kg·K, also read from MatML
  and FreeCAD cards and shown by `gcad materials`.
- Material textures: `texture` (`wood`, `osb`, `concrete`, `stone`, `brick`, `sand`, `fabric`,
  `foam`, `rubber`, `brushed`, `carbon-fibre`, `polished`, `cast`, `plaster`, `granulate`,
  `marble`, `asphalt`, or `none`), `texture_scale`, `texture_rotation`,
  and `color_map`, `normal_map`, `roughness_map`, `metallic_map` image files, drawn in the
  viewer.
- `member ... material=c24` assigns a material to every generated member. `count=N
  step=x,y,z` lays a row of members in one line, `end_step=` moves only the last point (studs
  under a sloping roof) and `when=expr` skips instances, with `k` the index (openings);
  `count=N angle=360 axis=hub` makes a circular array. `pattern` also takes `count=1` and
  reports large patterns as a count.
- `materials.toml` sets how a material looks: `color`, `roughness`, `metallic`, `specular`,
  `clearcoat`, `transmission`, `ior` and `emission`, used by the viewer and its ray tracer. A
  table named like a built-in material with no `density` adds to the built-in one.
- `sim frame`: every body is a beam member, joined where ends meet, with `fix`, `pin`, `slide`,
  `release`, `load`, `gravity`, `combine`, `modes` and `buckling`; reads displacement, stress,
  safety, reactions and the deflected shape (`examples/frame/portal.gsim`).
- `sim conduction`: steady 3D conduction on a graded grid for thermal bridges, reading the
  coupling coefficient, heat flow per side, the coolest surface point and fRsi
  (`examples/conduction/tie.gsim`).
- `sim acoustics`: room acoustics by ray tracing with `absorb`, `speaker` and listener probes,
  reading T30, T20, EDT, C80, D50 and STI against Sabine and Eyring
  (`examples/acoustics/room.gsim`).
- Built-in materials `concrete`, `brick`, `glass`, `gypsum`, `eps` and `wool`.
- `.gdwg` drawing files: sheets with title blocks, views, sections and detail crops of named
  parts, dimension chains and setting-out, levels, callouts, notes and member cut lists,
  exported as a multi-page PDF or SVG sheets.
- Viewer: opening with no file shows a short help (what gcad is for, how to open a file,
  how the live view works), with a `?` toggle and `?` key to bring it back.
  The browser page shows it too instead of defaulting to an example.
- `color ... opacity=` on a body or an assembly part: the viewer draws it see-through, so
  glass can be glass.
- Sheet metal from a flat blank: `tab` takes any outline with holes, `bend a,b c,d angle=` folds
  it along a line, keeping every label made on the blank, and `unfold` and the DXF give back the
  blank. `dart bend at ... l= w=` presses stiffening darts into a bend.
- `measure box`, `measure clearance a b` and `measure space at=x,y,z` in parts and assemblies:
  bounding boxes, the nearest gap between two bodies, and the free box inside a case with what
  bounds each side. `gcad measure file ...` runs one without adding it to the file.
- Viewer: measure snaps to corners, edge midpoints, arc centres and edges, with a marker under
  the cursor; a unit picker (mm, cm, m, in) labels every length, area, volume and mass; the
  ortho toggle sits with the view presets.
- `spin joint rpm=` in `sim flow`: a fan or propeller turns through the lattice and reads its
  torque, shaft power, thrust and flow (`examples/flow/fan.gsim`).
- `sim magnetic`: a 2D slice through a motor with `magnet`, `iron` (M-19 and 1010 B-H curves) and
  `coil` lines, swept with `turn joint sweep= steps=` for torque, cogging, ripple and back-EMF
  (`examples/magnetic/cogging.gsim`).
- Sub-assemblies move as one: `move az 0,0,10` and `rotate az ...` take a sub-assembly's name
  (or a multi-body part's) and move all its parts, and its axes come in as `az.axis` for joints
  in the parent.
- Remote simulations: `gcad sim x.gsim --remote` builds the model locally, sends the built
  bodies, materials and selected faces to a paid GPU worker at sims.gcad.sh and writes the
  result beside the spec. `gcad remote signup|login|account|runners|jobs|cancel` manage the
  account; runners set their own price an hour and `--max-price` caps it.
- `bearing housing:bore shaft` in a static simulation joins two parts on a ball bearing: radial
  force at the ball row, free to turn and tilt, thrust with `axial`, stiffness from
  `stiffness=`, and the load against the static rating with `C0=`.
- Gear drives in `sim torque`: `couple ... module= face= teeth= pressure= gear= pinion=` reads
  each mesh's efficiency, torque, tangential, radial and axial forces, Lewis bending and Hertz
  contact stress and bending safety; `speed joint rpm` adds each joint's power, each mesh's
  friction heat and a worm's sliding speed; and a motor's torque splits into the ideal load,
  mesh friction and drag. The viewer shows readings with more than four values per part as a
  block of figures for each.
- Progress for every simulation: `gcad sim` reports each stage on stderr (model and part files,
  meshing, bonding, assembly, solver iterations and residual, eigen solves, flow steps with the
  running drag, torque poses, writing) with counts and time left, and `-q` turns it off. The
  viewer's simulation card shows one row per stage with its time, and a bar, the time left
  and one line of detail for the running stage; work inside a stage (part files, per-part
  meshing, interference) feeds that line instead of adding rows. The old result and its stale
  warning are hidden while it runs.
- The simulation card lays readings out as figures three to a row, x/y/z readings on one line,
  and per-part or per-probe readings as a table (the 8 largest, with a button for the rest); a
  reading named after a part fills its `value` column. Checks show as ok/fail lines, notes fold
  behind a button, and the stale warning is one line naming what changed.
- Opening or rebuilding a file in the viewer shows the same progress panel over the viewport.
- Viewer simulation card with readings, `expect` checks, notes, sweep traces and a run button.
- Viewer draws a simulation's setup before it has a result: the mesh with loads and supports,
  or for flow the parts in their duct or air box, the wind and the heated faces.
- `bearing faces axial`: a round band held sideways at one ring, free to turn and tilt, so it carries
  force and no moment. `pin` on a short band suggests it.
- `support_stress` reading: the peak von Mises stress within one element size of supports and bonds.
- `torque axis=` and `wind toward=` take `x`, `y`, `z` and `-z`.
- Gear and worm losses on couples: `efficiency=` and `back=`, or a worm's `lead=` and `friction=`,
  with `joint.back` readings and worms that lock.
- `tools/fluidx3d/`: the cube, sphere and tube flow benchmarks set up in FluidX3D, for speed and
  accuracy comparisons with `sim flow`.
- `torque joint value` in `sim torque`: a steady torque on a joint, like wind.
- `joint ... drag=`: bearing and seal friction on a joint, added to the torque to drive it.
- A boss glued onto a face, including twisted faces and over an edge; twisted extrudes with holes.

### Changed
- `interference none` lets a coupled gear and pinion share up to `module`³ where their teeth meet,
  so a sweep through a meshing pair fails only on a real clash.
- The viewer's run button simulates the model it has already built instead of building the file
  again, and after the run only redraws the scene to pick up the result instead of reloading.
- Simulation meshes are only refined again when an element is flatter than half a degree
  (was 2 degrees). Elements between the two solve fine, and parts that never reached 2 degrees
  were meshed far finer than asked: the rotator's electronics box at `mesh 3` made 15.7 million
  nodes instead of 78 thousand.
- Simulation meshes have far fewer flat elements: points on the surface slide along their face
  or edge to raise the worst element, and shedding flat elements no longer folds the surface.
  The worst element across the example parts went from 0.27 to 5.2 degrees.
- Booleans and part loading are faster: the truck example checks in under 4 s (was 23 s) on half
  the CPU, and its wheel part builds in 1 s (was 2.5 s). Faces of a boolean operand far from the
  other one are meshed coarsely. The viewer keeps loaded parts between rebuilds, so saving
  an assembly rebuilds only what changed.
- The viewer rebuilds only the parts whose files changed, and the sub-assemblies holding them; the
  rest of an assembly is reused. Saving one part of the truck example rebuilds it in 1.7 s (was 4.2 s).
  It also watches every file a build read, so parts and sub-assemblies in other folders rebuild on save.
- Built part files are kept in `~/.cache/gcad/parts` and read back while none of the files they
  read has changed, so opening or checking an assembly again skips building its parts: the truck
  example's parts load in 1 s instead of 4.4 s. `GCAD_NO_PART_CACHE=1` turns it off. Sub-assemblies
  are kept too, and `interference` meshes each part once per build instead of once per line: checking
  the rotator again takes 7.6 s instead of 24 s.
- Simulation results are binary: `x.result.bin` replaces `x.result.json` (the bracket example's
  result is 1.7 MB instead of 7.1 MB), and `gcad check x.gsim` prints the readings of an up to date
  result. Old `.result.json` files are not read; rerun `gcad sim`. Remote jobs and the part and mesh
  caches are written with bitcode instead of CBOR.
- Simulation meshes are kept in `~/.cache/gcad/meshes`, so opening a result in the viewer no longer
  meshes the part again to draw it: the rotator yoke at `mesh 1` opens in 4 s instead of 66 s.
- A save during a build stops it and starts again with the new files, after a quarter second without
  further saves, so an agent editing many parts no longer queues a build per file.
- An assembly builds every part file below it, through all its sub-assemblies, in one parallel
  batch, and a part used by several sub-assemblies with the same variables is built once.
- Simulations give the same answer every run; the solver's dot products no longer depend on how
  threads split the work.
- `stress` and `safety` leave out one element size of each part around its supports and bonds,
  where a rigid hold is singular. A part smaller than the `mesh` size uses a sixth of its own
  diagonal, so a key or pin in a large assembly still counts towards `safety`.
- A probe just outside a coarse curved face reads on the mesh surface with a note, instead of failing.
- A `let` in an included file carries over to the file that includes it.
- Viewer shows a stale simulation result with a warning instead of hiding it.
- Viewer reloads when a result is written.

### Fixed
- After opening another file the viewer stopped following the old file's parts; it used to rebuild
  the new file whenever one of them changed.
- `split` failed on many solids, a plate split on `YZ` among them; it now cuts the other side
  away, and its `cut` group names the new face.
- Assemblies that hold each other stop at 16 levels with an error instead of crashing.
- The wind setup's air box is drawn in the wind colour and labelled with its size; it was a
  black line on the dark background. Viewer labels stay inside the view.
- STEP imports read each solid in its own length unit; inch vendor models came in 25.4 times too
  small.
- STEP surfaces of revolution with a circle profile, like the groove on KiCad electrolytic
  capacitors, import as tori, and curves on surfaces the kernel cannot convert import as cubic
  fits, instead of the solid becoming a box.
- STEP solids whose void shells lie outside them, as some vendor models write separate bodies,
  come in as one solid per body instead of a box. A cavity that cannot be read is left solid
  and counted in the line's summary.
- STEP assemblies that monstertruck cannot walk, like KiCad and agentee board exports, come in with
  every part in place instead of all at the origin. Faceted breps and surface models are built
  from their polygons, and a solid that still cannot be read becomes a box and is named in the
  line's summary, instead of failing the import.
- Parts with a face narrower than the kernel's chord tolerance, like a 0.01 mm step where two
  bores meet, mesh for simulation. The surface came out open at most sizes; it is now rebuilt
  with finer boundary polylines until it closes.
- A shaft extruded in several pieces of one radius meshes at the size asked. Its seams left
  flat elements, so the mesher retried down to a fraction of a millimetre (1.2 million
  elements and two minutes for a 190 mm shaft).
- Revolved parts whose profile runs along the axis mesh for simulation; the zero-area faces
  the axis edge leaves are skipped.
- Smooth lofts between sections with more than 240 matching edges.

## [0.3.1] - 2026-10-12

### Added
- Heat transfer in flow simulations, and ducts.
- Early stop for flow runs that have settled.
- OpenFOAM heatsink comparison.
- Wind example, with CFD pictures in the README.

### Changed
- Flow results are read asynchronously and stored as f16.
- Finer meshes for clash checks.

### Fixed
- Release artifact path.

## [0.3.0] - 2026-10-12

### Added
- Simulations: static stress, steady heat, natural frequencies, linear buckling,
  thermal expansion, torque, frictionless and Coulomb friction contact.
- Tetrahedral mesher with a mesh convergence check and per-part mesh sizes.
- Bonded assemblies in simulations, with ties that carry moment, pin supports
  and torque loads. Parts can be left out of a simulation.
- GPU lattice Boltzmann flow solver (`sim flow`) with inlets, outlets, forces,
  curved walls, sponge layers and Smagorinsky turbulence.
- Wind loads on parts and assemblies, static loads from a flow result, and an
  OpenFOAM runner that exports a simulation's parts.
- Viewer: results coloured by field, value under the cursor, loads and supports,
  3D streamlines, flow slices with playback of unsteady results, animated
  particles, part opacity.
- Browser build of the viewer, deployed to Cloudflare Pages.
- Material libraries, with MatML and FreeCAD imports.
- Sheet metal tabs, flanges, hems and flat patterns.
- Structural members and cut lists.
- Bosses, lips, grooves, vents and snap hooks.
- Bearings, dowels, standoffs, screw holes, standard parts and gear extras.
- Angle measurement and two-distance chamfers.
- `solid=` to pick a solid from a STEP import.
- Parts with shared sizes may share a part file.

### Changed
- Viewer is built on the egui_bench 3D viewer, with part selection, ghosting,
  zoom and orbit about the cursor and screen-width edges.
- Coplanar faces are fused after booleans.
- Faster interference sweeps and part prefetch.
- Models build on web worker threads in the browser.

### Fixed
- Cuts only remove material below the sketch plane (#1).
- Overlap is estimated when a boolean fails (#2).
- Concentric circles are fitted about their mean (#3).
- Cuts grow off round walls (#5).
- STEP imports are healed (#6).

## [0.2.0] - 2026-10-08

### Added
- Modelled ISO metric threads that run out into chamfers and countersinks.

### Changed
- Fillets at corners and hole rims are built together, with exact end arcs and
  finer round fillets.
- Shells follow fillets.
- Exact lines and circles on boolean edges, and smooth STEP intersection curves.

### Fixed
- Inside corners where three edges meet are rounded.
- Fillets that leave the solid unchanged fail instead of passing silently.
- Edge gaps are checked in STEP output.

## [0.1.0] - 2026-10-08

First release.

### Added
- Line-per-operation part files (`.gcad`) with sketches, constraints, extrudes,
  revolves, sweeps, lofts, shells, drafts, ribs, holes, fillets, chamfers,
  patterns, mirrors, booleans, include, `if` and `--set`.
- Involute spur and internal gears.
- Assemblies (`.gasm`) with mates, joints, closed joint loops, couples,
  patterns, poses, exploded views and interference checks.
- Materials, mass and bills of materials.
- Export to STEP (with colours and assembly structure), STL, 3MF, OBJ and SVG
  drawings with section views, dimensions, parts lists and balloons.
- DXF and SVG import.
- egui viewer with a view cube, measuring, section plane, orthographic camera
  and joint sliders.
- Release builds, install script and agent skill.

[Unreleased]: https://github.com/v0l/gcad/compare/v0.10.0...HEAD
[0.10.0]: https://github.com/v0l/gcad/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/v0l/gcad/compare/v0.8.0...v0.9.0
[0.5.0]: https://github.com/v0l/gcad/compare/v0.3.1...v0.5.0
[0.4.0]: https://github.com/v0l/gcad/compare/v0.3.1...2cb7d8f
[0.3.1]: https://github.com/v0l/gcad/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/v0l/gcad/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/v0l/gcad/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/v0l/gcad/releases/tag/v0.1.0
