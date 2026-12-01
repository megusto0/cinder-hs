#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[allow(dead_code)]
#[path = "../hdt_overlay/mod.rs"]
mod hdt_overlay;
#[path = "../i18n.rs"]
mod i18n;
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../windows.rs"]
mod windows;

mod analytics;
mod assets;
mod config;
mod match_overview;
mod matches;
mod models;
mod patch_notes;
mod report;
mod settings;
mod simulator;
mod theme;
mod updater;
mod workers;

mod app;

use app::CinderApp;
use config::{CinderConfig, CliOptions};
use eframe::egui::ViewportBuilder;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const APP_GIT_SHA: &str = match option_env!("CINDER_GIT_SHA") {
    Some(sha) => sha,
    None => "dev",
};

fn crash_log_path() -> PathBuf {
    CinderConfig::app_data_dir().join("cinder_crash.log")
}

fn write_crash_log(message: &str) {
    let path = crash_log_path();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    if fs::metadata(&path).is_ok_and(|m| m.len() >= 256 * 1024) {
        let old = path.with_extension("log.old");
        let _ = fs::rename(&path, old);
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let line = format!("[{ts}] cinder v{APP_VERSION} ({APP_GIT_SHA}): {message}\n");
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
    eprintln!("{message}");
}

fn install_crash_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("unknown panic");
        let location = info
            .location()
            .map_or_else(|| "unknown location".to_owned(), |loc| format!("{loc}"));
        write_crash_log(&format!("cinder panic at {location}: {payload}"));
        default_hook(info);
    }));
}

fn build_native_options(prefer_dx12_visual: bool, initial_size: [f32; 2]) -> eframe::NativeOptions {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut wgpu_setup = eframe::egui_wgpu::WgpuSetupCreateNew {
        device_descriptor: std::sync::Arc::new(|adapter| {
            let base_limits = if adapter.get_info().backend == eframe::wgpu::Backend::Gl {
                eframe::wgpu::Limits::downlevel_webgl2_defaults()
            } else {
                eframe::wgpu::Limits::default()
            };
            eframe::wgpu::DeviceDescriptor {
                label: Some("egui wgpu device"),
                required_limits: eframe::wgpu::Limits {
                    max_texture_dimension_2d: 8192,
                    ..base_limits
                },
                memory_hints: eframe::wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            }
        }),
        ..Default::default()
    };
    #[cfg(windows)]
    if prefer_dx12_visual {
        wgpu_setup.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
        wgpu_setup
            .instance_descriptor
            .backend_options
            .dx12
            .presentation_system = eframe::wgpu::wgt::Dx12SwapchainKind::DxgiFromVisual;
    }
    #[cfg(not(windows))]
    let _ = prefer_dx12_visual;
    let wgpu_options = eframe::egui_wgpu::WgpuConfiguration {
        wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(wgpu_setup),
        ..Default::default()
    };

    eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("cinder")
            .with_decorations(false)
            // eframe 0.33 forwards root `viewport.transparent` globally into `Painter::new`,
            // so `false` forces the deferred `cinder-overlay` swapchain to opaque black.
            .with_transparent(true)
            .with_resizable(true)
            .with_inner_size(initial_size)
            .with_min_inner_size([860.0, 560.0])
            .with_icon(std::sync::Arc::new(theme::cinder_window_icon())),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        ..Default::default()
    }
}

fn run_with_options(
    cli: CliOptions,
    config: config::CinderConfig,
    prefer_dx12_visual: bool,
) -> eframe::Result<()> {
    let initial_size = [
        f32::from(config.window_width),
        f32::from(config.window_height),
    ];
    eframe::run_native(
        "cinder",
        build_native_options(prefer_dx12_visual, initial_size),
        Box::new(move |cc| {
            Ok(Box::new(CinderApp::new_with_config(
                cc.egui_ctx.clone(),
                cli,
                config,
            )))
        }),
    )
}

fn main() -> anyhow::Result<()> {
    install_crash_hook();

    let cli = CliOptions::parse();
    if cli.show_help {
        println!("{}", CliOptions::help_text());
        return Ok(());
    }

    #[cfg(windows)]
    let _single_instance = if !cli.demo && cli.db_path.is_none() {
        let Some(guard) = windows::acquire_single_instance_or_focus(
            "Local\\TavernTraceCinderSingleInstance",
            "cinder",
        ) else {
            return Ok(());
        };
        Some(guard)
    } else {
        None
    };

    let initial_config = config::CinderConfig::load();
    let launch_res = match run_with_options(cli.clone(), initial_config.clone(), cfg!(windows)) {
        Ok(()) => Ok(()),
        Err(primary_err) if cfg!(windows) => {
            write_crash_log(&format!(
                "DX12/DxgiFromVisual launch failed ({primary_err}); retrying default WGPU backend"
            ));
            run_with_options(cli, initial_config, false)
        }
        Err(err) => Err(err),
    };

    if let Err(error) = launch_res {
        let msg = format!("Failed to launch cinder: {error}");
        write_crash_log(&msg);
        #[cfg(windows)]
        windows::show_error_titled(
            "cinder",
            &format!(
                "Failed to launch cinder.\n\n{error}\n\nDetails were saved to:\n{}",
                crash_log_path().display()
            ),
        );
        return Err(anyhow::anyhow!(msg));
    }
    Ok(())
}
