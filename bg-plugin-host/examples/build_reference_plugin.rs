use bg_plugin_host::{EventKind, MatchPhase, Observation, PluginHost};
use std::{env, error::Error, fs, io, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let target = PathBuf::from(env::args_os().nth(1).ok_or("Supply an output directory")?);
    fs::create_dir_all(&target)?;
    let template = include_str!("action-counter.wat");
    let warband = template
        .replace("\"Actions\"", "\"Minions\"")
        .replace("(local.get 4)", "(local.get 3)");
    let pace = template
        .replace("\"Actions\"", "\"Actions/round\"")
        .replace("\\07\\00\\00\\00", "\\0d\\00\\00\\00")
        .replace("(local.get 4)", "(i32.div_u (local.get 4) (select (i32.const 1) (local.get 2) (i32.eqz (local.get 2))))");
    let host = PluginHost::new().map_err(plugin_error)?;
    for (name, source, label, expected) in [
        ("action-counter.wasm", template, "Actions", 12),
        ("warband-size.wasm", &warband, "Minions", 5),
        ("match-pace.wasm", &pace, "Actions/round", 4),
        (
            "storage-counter.wasm",
            include_str!("storage-counter.wat"),
            "Events",
            1,
        ),
    ] {
        let binary = wat::parse_str(source)?;
        let mut plugin = host.load(&binary).map_err(plugin_error)?;
        let badges = plugin
            .dispatch(Observation {
                kind: EventKind::ActionSubmitted,
                match_number: 1,
                round: 3,
                friendly_minions: 5,
                action_count: 12,
                phase: MatchPhase::Recruit,
            })
            .map_err(plugin_error)?;
        if !matches!(badges.as_slice(), [badge] if badge.label == label && badge.value == expected)
        {
            return Err(format!("Unexpected badge from {name}").into());
        }
        fs::write(target.join(name), binary)?;
        println!("{name}: {label} {expected}");
    }
    Ok(())
}

fn plugin_error(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}
