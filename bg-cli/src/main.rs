use anyhow::{Context, Result, bail};
mod audit;
mod bench;
mod coverage;
use bg_log_watcher::Update;
use bg_state_engine::{Change, Phase, Snapshot, Tracker};
use std::{
    env, fs,
    fs::File,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

const USAGE: &str = "tavern-trace-bg replay <Power.log>
tavern-trace-bg follow [Logs directory]
tavern-trace-bg configure-logging [log.config path]
tavern-trace-bg compile-cards <cards.json> <cards.bin>
tavern-trace-bg sync-cards [--locale <enUS|ruRU>] [cards.bin]
tavern-trace-bg list-cards <cards.bin> [filter]
tavern-trace-bg sim-coverage <cards_snapshot.json>
tavern-trace-bg sim-bench
tavern-trace-bg sim-audit <cards.bin|cards.json> <Power.log or Logs directory>... [--iterations N]
tavern-trace-bg simulate <scenario.json> [iterations]
tavern-trace-bg simulate-duos <duos-scenario.json> [iterations]
tavern-trace-bg verify-combat <Power.log> [cards.bin]
tavern-trace-bg audit-combat <cards.bin|cards.json> <Power.log or Logs directory>... [--iterations N]
tavern-trace-bg import-log <Power.log> [matches.sqlite3]
tavern-trace-bg history [matches.sqlite3]
tavern-trace-bg match <id> [matches.sqlite3]";

fn load_cards(path: &Path) -> Result<Vec<bg_card_db::Card>> {
    if path
        .extension()
        .is_some_and(|extension| extension == "json")
    {
        bg_card_db::import(BufReader::new(File::open(path)?))
    } else {
        bg_card_db::decode(&fs::read(path)?)
    }
}

fn parse_audit_args<'a>(inputs: &[&'a Path]) -> Result<(u32, Vec<&'a Path>)> {
    let mut iterations = audit::DEFAULT_ITERATIONS;
    let mut paths = Vec::new();
    let mut iter = inputs.iter();
    while let Some(&input) = iter.next() {
        if input == Path::new("--iterations") {
            iterations = iter
                .next()
                .context("--iterations needs a number")?
                .to_string_lossy()
                .parse()
                .context("Invalid iteration count")?;
        } else {
            paths.push(input);
        }
    }
    Ok((iterations, paths))
}

fn main() -> Result<()> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let values: Vec<_> = arguments.iter().map(Path::new).collect();
    match values.as_slice() {
        [command, path] if *command == Path::new("sim-coverage") => {
            coverage::write_report(BufReader::new(File::open(path)?), io::stdout().lock())
        }
        [command] if *command == Path::new("sim-bench") => bench::run(&mut io::stdout().lock()),
        [command, path] if *command == Path::new("replay") => {
            serde_json::to_writer_pretty(io::stdout().lock(), &replay(path)?)?;
            Ok(())
        }
        [command, cards, inputs @ ..]
            if *command == Path::new("audit-combat") && !inputs.is_empty() =>
        {
            let (iterations, paths) = parse_audit_args(inputs)?;
            let cards = load_cards(cards)?;
            let logs = audit::collect_logs(&paths)?;
            let mut report = String::new();
            let summary = audit::run(&cards, &logs, iterations, &mut report)?;
            io::stdout().write_all(report.as_bytes())?;
            if !summary.passed() {
                std::process::exit(1);
            }
            Ok(())
        }
        [command, cards, inputs @ ..]
            if *command == Path::new("sim-audit") && !inputs.is_empty() =>
        {
            let (iterations, paths) = parse_audit_args(inputs)?;
            let cards = load_cards(cards)?;
            let logs = audit::collect_logs(&paths)?;
            let mut report = String::new();
            audit::run_calibration(&cards, &logs, iterations, &mut report)?;
            io::stdout().write_all(report.as_bytes())?;
            Ok(())
        }
        [command, path, rest @ ..] if *command == Path::new("verify-combat") && rest.len() <= 1 => {
            let cards = rest
                .first()
                .map(|&path| bg_card_db::decode(&fs::read(path)?))
                .transpose()?
                .unwrap_or_default();
            verify_combat(path, &cards)
        }
        [command, log, rest @ ..] if *command == Path::new("import-log") && rest.len() <= 1 => {
            let store = open_history(rest.first().copied())?;
            let snapshots = replay(log)?;
            let mut imported = 0;
            for snapshot in &snapshots {
                if snapshot.phase == Phase::GameOver {
                    store.save(log, snapshot)?;
                    imported += 1;
                }
            }
            eprintln!("Saved {imported} completed matches.");
            Ok(())
        }
        [command, rest @ ..] if *command == Path::new("history") && rest.len() <= 1 => {
            let store = open_history(rest.first().copied())?;
            let history =
                serde_json::json!({ "totals": store.totals()?, "recent": store.latest(100)? });
            serde_json::to_writer_pretty(io::stdout().lock(), &history)?;
            Ok(())
        }
        [command, id, rest @ ..] if *command == Path::new("match") && rest.len() <= 1 => {
            let id = id.to_string_lossy().parse().context("Invalid match ID")?;
            let store = open_history(rest.first().copied())?;
            serde_json::to_writer_pretty(io::stdout().lock(), &store.load(id)?)?;
            Ok(())
        }
        [command, path, rest @ ..]
            if (*command == Path::new("simulate") || *command == Path::new("simulate-duos"))
                && rest.len() <= 1 =>
        {
            let mut settings = bg_sim_core::Settings::default();
            if let Some(iterations) = rest.first() {
                settings.iterations = iterations
                    .to_string_lossy()
                    .parse()
                    .context("Invalid iteration count")?;
            }
            let input = BufReader::new(File::open(path)?);
            let result = if *command == Path::new("simulate-duos") {
                let scenario = serde_json::from_reader(input)?;
                bg_sim_core::simulate_duos(&scenario, settings)?
            } else {
                let scenario = serde_json::from_reader(input)?;
                bg_sim_core::simulate(&scenario, settings)?
            };
            serde_json::to_writer_pretty(io::stdout().lock(), &result)?;
            Ok(())
        }
        [command, rest @ ..] if *command == Path::new("follow") && rest.len() <= 1 => {
            let directory = rest
                .first()
                .map(|path| path.to_path_buf())
                .or_else(bg_log_watcher::discover_logs)
                .context("Hearthstone logs not found. Supply the Logs directory.")?;
            follow(&directory)
        }
        [command, rest @ ..] if *command == Path::new("configure-logging") && rest.len() <= 1 => {
            let path = rest
                .first()
                .map(|path| path.to_path_buf())
                .or_else(bg_log_watcher::default_log_config)
                .context("Supply the Hearthstone log.config path.")?;
            let result = bg_log_watcher::configure_logging(&path)?;
            println!("{} · {result:?}", path.display());
            Ok(())
        }
        [command, source, target] if *command == Path::new("compile-cards") => {
            compile_cards(source, target)
        }
        [command, rest @ ..] if *command == Path::new("sync-cards") => {
            let mut locale = "enUS".to_owned();
            let mut target: Option<PathBuf> = None;
            let mut i = 0;
            while i < rest.len() {
                let arg = rest[i].to_string_lossy();
                if let Some(val) = arg.strip_prefix("--locale=") {
                    locale = val.to_owned();
                } else if arg == "--locale" {
                    let next = rest
                        .get(i + 1)
                        .context("Missing value after --locale")?
                        .to_string_lossy()
                        .into_owned();
                    locale = next;
                    i += 1;
                } else if target.is_none() {
                    target = Some(rest[i].to_path_buf());
                } else {
                    bail!("Unexpected argument to sync-cards: {arg}");
                }
                i += 1;
            }
            let target = target
                .or_else(|| {
                    env::var_os("LOCALAPPDATA")
                        .map(|root| PathBuf::from(root).join("TavernTrace/bg-cards.bin"))
                })
                .context("Supply the card database output path")?;
            sync_cards(&target, &locale)
        }
        [command, source, rest @ ..] if *command == Path::new("list-cards") && rest.len() <= 1 => {
            let filter = rest
                .first()
                .map_or_else(String::new, |term| term.to_string_lossy().to_lowercase());
            let cards = bg_card_db::decode(&fs::read(source)?)?;
            let filtered: Vec<_> = cards
                .iter()
                .filter(|card| {
                    filter.is_empty()
                        || card.id.to_lowercase().contains(&filter)
                        || card.name.to_lowercase().contains(&filter)
                })
                .collect();
            serde_json::to_writer_pretty(io::stdout().lock(), &filtered)?;
            Ok(())
        }
        [] | [_]
            if values
                .first()
                .is_none_or(|option| *option == Path::new("--help")) =>
        {
            println!("{USAGE}");
            Ok(())
        }
        _ => bail!("{USAGE}"),
    }
}

fn open_history(location: Option<&Path>) -> Result<bg_storage::Store> {
    let path = location
        .map(Path::to_path_buf)
        .or_else(bg_storage::default_path)
        .context("Supply a database path")?;
    bg_storage::Store::open(&path)
}

fn verify_combat(path: &Path, cards: &[bg_card_db::Card]) -> Result<()> {
    let mut rounds = Vec::new();
    let mut estimated = 0;
    let mut compared = 0;
    let mut matching_outcome = 0;
    let mut matching_damage = 0;
    for snapshot in replay(path)?
        .into_iter()
        .filter(|snapshot| !snapshot.mode.contains("DUO"))
    {
        for fight in snapshot.fights {
            let result = match bg_sim_core::observed::estimate(
                &fight,
                cards,
                bg_sim_core::Settings::default(),
            ) {
                Ok(estimate) => {
                    estimated += 1;
                    let distribution = &estimate.simulation.damage.distribution;
                    let comparison = fight
                        .observed_damage
                        .filter(|_| !distribution.is_empty())
                        .map(|damage| {
                            compared += 1;
                            let outcome_trials: u32 = distribution
                                .iter()
                                .filter(|bin| bin.damage.signum() == damage.signum())
                                .map(|bin| bin.trials)
                                .sum();
                            let damage_trials = distribution
                                .iter()
                                .find(|bin| bin.damage == damage)
                                .map_or(0, |bin| bin.trials);
                            matching_outcome += usize::from(outcome_trials > 0);
                            matching_damage += usize::from(damage_trials > 0);
                            let resolved = f64::from(estimate.simulation.completed);
                            serde_json::json!({
                                "outcome_in_trials": outcome_trials > 0,
                                "damage_in_trials": damage_trials > 0,
                                "outcome_trial_count": outcome_trials,
                                "damage_trial_count": damage_trials,
                                "outcome_trial_fraction": f64::from(outcome_trials) / resolved,
                                "damage_trial_fraction": f64::from(damage_trials) / resolved,
                            })
                        });
                    let status = match (fight.observed_damage, comparison.is_some()) {
                        (_, true) => "compared",
                        (None, false) => "no_observed_damage",
                        (Some(_), false) => "no_resolved_trials",
                    };
                    serde_json::json!({ "status": status, "estimate": estimate, "comparison": comparison })
                }
                Err(error) => serde_json::json!({
                    "status": "estimate_unavailable",
                    "unavailable": error.to_string(),
                }),
            };
            rounds.push(serde_json::json!({
                "match_number": snapshot.match_number, "round": fight.round,
                "observed_damage": fight.observed_damage, "result": result,
            }));
        }
    }
    serde_json::to_writer_pretty(
        io::stdout().lock(),
        &serde_json::json!({
            "solo_fights": rounds.len(), "estimated": estimated, "compared": compared,
            "matching_outcome": matching_outcome, "matching_damage": matching_damage, "rounds": rounds,
        }),
    )?;
    Ok(())
}

fn replay(path: &Path) -> Result<Vec<Snapshot>> {
    let file = File::open(path).with_context(|| format!("Could not open {}", path.display()))?;
    let mut reader = BufReader::with_capacity(128 * 1024, file);
    let mut tracker = Tracker::default();
    let mut line = Vec::new();
    let mut bytes = 0_u64;
    let mut count = 0_u64;
    let started = Instant::now();
    let mut completed = Vec::new();
    while let size @ 1.. = reader.read_until(b'\n', &mut line)? {
        bytes += size as u64;
        count += 1;
        if tracker.ingest(&line) == Change::Phase
            && let Some(snapshot) = tracker.snapshot()
            && snapshot.phase == Phase::GameOver
        {
            completed.push(snapshot);
        }
        line.clear();
    }
    if let Some(snapshot) = tracker.snapshot()
        && completed
            .last()
            .is_none_or(|last: &Snapshot| last.match_number != snapshot.match_number)
    {
        completed.push(snapshot);
    }
    let seconds = started.elapsed().as_secs_f64();
    eprintln!(
        "Read {count} lines, {:.1} MiB in {seconds:.3}s ({:.1} MiB/s); {} matches",
        bytes as f64 / 1048576.0,
        bytes as f64 / 1048576.0 / seconds.max(f64::EPSILON),
        completed.len()
    );
    Ok(completed)
}

fn follow(directory: &Path) -> Result<()> {
    eprintln!("Watching {} for Hearthstone Power.log", directory.display());
    let mut tracker = Tracker::default();
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    let mut output = Ok(());
    let result = bg_log_watcher::follow(directory, |event| {
        if output.is_err() {
            return;
        }
        match event {
            Update::Opened(path) => {
                eprintln!("Reading {}", path.display());
                tracker = Tracker::default();
            }
            Update::Line { bytes: line, .. } => {
                let change = tracker.ingest(line);
                if change != Change::None
                    && let Some(snapshot) = tracker.snapshot()
                {
                    output = serde_json::to_writer(&mut stdout, &snapshot)
                        .map_err(io::Error::other)
                        .and_then(|_| stdout.write_all(b"\n"))
                        .and_then(|_| stdout.flush());
                    if let Err(error) = &output {
                        eprintln!("Output closed: {error}");
                        std::process::exit(if error.kind() == io::ErrorKind::BrokenPipe {
                            0
                        } else {
                            1
                        });
                    }
                }
            }
            Update::CaughtUp => {}
        }
    });
    result.context("could not watch Hearthstone log directory")
}

fn compile_cards(source: &Path, target: &Path) -> Result<()> {
    let cards = bg_card_db::import(BufReader::new(File::open(source)?))?;
    let bytes = bg_card_db::encode(&cards)?;
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    fs::create_dir_all(&parent)?;
    let mut output = tempfile::NamedTempFile::new_in(parent)?;
    output.write_all(&bytes)?;
    output.as_file().sync_all()?;
    output.persist(target)?;
    eprintln!("Compiled {} cards into {} bytes.", cards.len(), bytes.len());
    Ok(())
}

fn sync_cards(target: &Path, locale: &str) -> Result<()> {
    let url = format!("https://api.hearthstonejson.com/v1/latest/{locale}/cards.json");
    let temporary = tempfile::NamedTempFile::new()?;
    let downloader = if cfg!(windows) { "curl.exe" } else { "curl" };
    let status = Command::new(downloader)
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--max-time",
            "60",
            "--max-filesize",
            "100000000",
            "--output",
        ])
        .arg(temporary.path())
        .arg(&url)
        .status()
        .context("Could not start curl")?;
    if !status.success() {
        bail!("HearthstoneJSON download failed with {status}");
    }
    compile_cards(temporary.path(), target)
}
