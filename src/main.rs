#![windows_subsystem = "windows"]

// Punto de entrada de AI Quota Bar (Etapa 1: núcleo de datos y comandos de línea).
// La interfaz entra en la Etapa 2; mientras tanto las piezas del núcleo quedan sin llamarse desde main.
#[allow(dead_code)]
mod app;
#[allow(dead_code)]
mod claude;
#[allow(dead_code)]
mod config;
#[allow(dead_code)]
mod gemini;
#[allow(dead_code)]
mod gfx;
#[allow(dead_code)]
mod model;
#[allow(dead_code)]
mod plan;
#[allow(dead_code)]
mod settings_ui;
#[allow(dead_code)]
mod util;

use std::path::PathBuf;

use claude::Claude;
use config::{Consent, Paths, Startup};
use gemini::Gemini;

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if let Some(pos) = args.iter().position(|a| a == "--gfx-test") {
        let out_dir = match args.get(pos + 1) {
            Some(d) => PathBuf::from(d),
            None => std::process::exit(1),
        };
        if gfx::run_gfx_test(&out_dir).is_err() {
            std::process::exit(1);
        }
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--inicio") {
        let val = args.get(pos + 1).map(|s| s.as_str());
        match val {
            Some("si") => {
                if Startup::set_enabled(true).is_err() {
                    std::process::exit(1);
                }
            }
            Some("no") => {
                if Startup::set_enabled(false).is_err() {
                    std::process::exit(1);
                }
            }
            _ => std::process::exit(1),
        }
        return;
    }

    if let Some(pos) = args.iter().position(|a| a == "--dump") {
        let out_file = match args.get(pos + 1) {
            Some(f) => PathBuf::from(f),
            None => std::process::exit(1),
        };
        let paths = Paths::resolve();
        let consent = Consent::load(&paths);
        if !consent.usage {
            std::process::exit(1);
        }
        let mut claude = Claude::new(&paths);
        let mut gemini = Gemini::new(&paths);
        if model::dump(&mut claude, &mut gemini, &consent, &out_file).is_err() {
            std::process::exit(1);
        }
    }
}
