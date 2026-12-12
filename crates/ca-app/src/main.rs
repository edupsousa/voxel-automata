// Release builds enable `windowed` so double-clicking the .exe opens no console window.
// Without it (dev builds, `make windows`) the console stays, so --help and --frames print.
#![cfg_attr(all(windows, feature = "windowed"), windows_subsystem = "windows")]

mod app;
mod render;
mod sim_worker;
mod ui;

use anyhow::Result;
use winit::event_loop::{ControlFlow, EventLoop};

const USAGE: &str = "\
ca-workbench (Phase 3 viewer)

USAGE: ca-app [--frames N] [--play] [--ghosts] [--load FILE] [--save FILE]
               [--config FILE] [--save-config FILE] [--screenshot FILE]
               [--record DIR [--record-every K] [--orbit DEG]]

  --frames N   render N frames, print a summary line, and exit (smoke test)
  --play       start with the simulation running
  --ghosts     start with the toroidal ghost layer shown
  --load FILE  load a .casnap at startup
  --save FILE  write a .casnap when --frames completes
  --config FILE       load a .caconf (full workbench setup) at startup
  --save-config FILE  write a .caconf when --frames completes
  --screenshot FILE   save a PNG of the window after --frames N (default 120), then exit
  --record DIR        save frame_NNNN.png files into DIR while running --frames N
  --record-every K    capture every Kth rendered frame (default 3)
  --orbit DEG         rotate the camera DEG degrees after each captured frame

KEYS: 1 isometric  2 front (XY)  3 top (XZ)  4 side (ZY)  F frame
      Space play/pause  N single step  R reset to initial state
MOUSE: left-drag orbit  right/middle-drag pan  wheel zoom";

fn parse_args() -> Result<app::Options, String> {
    let mut opts = app::Options {
        record_every: 3,
        ..Default::default()
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--frames" => {
                let n = args.next().ok_or("--frames needs a value")?;
                opts.max_frames = Some(n.parse().map_err(|_| format!("bad frame count: {n}"))?);
            }
            "--screenshot" => {
                opts.screenshot = Some(args.next().ok_or("--screenshot needs a path")?.into());
            }
            "--record" => {
                let dir: std::path::PathBuf =
                    args.next().ok_or("--record needs a directory")?.into();
                std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                opts.record = Some(dir);
            }
            "--record-every" => {
                let n = args.next().ok_or("--record-every needs a value")?;
                opts.record_every = n.parse().map_err(|_| format!("bad value: {n}"))?;
            }
            "--orbit" => {
                let n = args
                    .next()
                    .ok_or("--orbit needs degrees per captured frame")?;
                opts.orbit_deg = n.parse().map_err(|_| format!("bad value: {n}"))?;
            }
            "--play" => opts.start_playing = true,
            "--ghosts" => opts.show_ghosts = true,
            "--load" => opts.load = Some(args.next().ok_or("--load needs a path")?.into()),
            "--config" => opts.config = Some(args.next().ok_or("--config needs a path")?.into()),
            "--save-config" => {
                opts.save_config = Some(args.next().ok_or("--save-config needs a path")?.into());
            }
            "--save" => opts.save = Some(args.next().ok_or("--save needs a path")?.into()),
            "-h" | "--help" => return Err(USAGE.to_string()),
            other => return Err(format!("unknown argument: {other}\n\n{USAGE}")),
        }
    }
    Ok(opts)
}

fn main() -> Result<()> {
    let opts = match parse_args() {
        Ok(o) => o,
        Err(msg) => {
            eprintln!("{msg}");
            std::process::exit(2);
        }
    };
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = app::App::new(opts);
    event_loop.run_app(&mut app)?;
    let result = match app.take_error() {
        Some(e) => Err(e),
        None => Ok(()),
    };
    // Dropping the app stops egui's clipboard thread (smithay-clipboard), which
    // then races the Wayland connection teardown and can segfault. The process
    // is about to exit, so skip the drop and let the OS reclaim everything.
    std::mem::forget(app);
    result
}
