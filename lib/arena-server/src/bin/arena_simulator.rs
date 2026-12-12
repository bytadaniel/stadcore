//! Fast multi-image DatsEscape tournament runner. Uses the real Rust world and
//! persistent Python planner workers and a compact gzip tick journal.
use arena_server::registry::WorldRegistry;
use arena_server::world::PlayerId;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const TICK_LOG_INTERVAL: u64 = 30;
const TOURNAMENT_POINTS: [u64; 50] = [
    150, 114, 89, 69, 58, 50, 44, 43, 42, 41, 40, 39, 38, 37, 36, 35, 34, 33, 32, 31, 30, 29, 28,
    27, 26, 25, 24, 23, 22, 21, 20, 19, 18, 17, 16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2,
    0,
];

#[derive(Debug)]
struct Config {
    world: String,
    db: PathBuf,
    images: Vec<(String, usize)>,
    bots: Vec<(PathBuf, usize)>,
    epochs: usize,
    workers: Option<usize>,
    cluster_spawns: bool,
    seed: String,
    report: Option<PathBuf>,
    compile_journal: Option<PathBuf>,
    replay_dir: Option<PathBuf>,
    python: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ImageProfile {
    id: String,
    image_name: String,
    team_name: String,
    entrypoint: String,
    script_path: String,
    extra_args: String,
}

#[derive(Debug, Clone)]
struct Contestant {
    id: String,
    image_id: String,
    image_label: String,
    label: String,
    entrypoint: PathBuf,
    extra_args: String,
}

#[derive(Debug, Clone, Serialize)]
struct Row {
    place: usize,
    image_id: String,
    image: String,
    team: String,
    score: u64,
    kills: u64,
    losses: u64,
    distance: u64,
    coins: u64,
    evacuated: u64,
    traps: u64,
    tournament_points: u64,
    rejected_commands: u64,
}

#[derive(Debug, Clone)]
struct Epoch {
    number: usize,
    seed: String,
    top_player_id: String,
    ticks_per_sec: f64,
    rows: Vec<Row>,
    journal_path: PathBuf,
}

struct Worker {
    contestants: Vec<Contestant>,
    _child: Child,
    input: BufWriter<ChildStdin>,
    output: BufReader<ChildStdout>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self._child.kill();
        let _ = self._child.wait();
    }
}

struct TickJournal {
    path: PathBuf,
    encoder: Option<GzEncoder<BufWriter<File>>>,
    finished: bool,
}

impl TickJournal {
    fn create(path: PathBuf) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let file = File::create(&path).map_err(|e| e.to_string())?;
        Ok(Self {
            path,
            encoder: Some(GzEncoder::new(BufWriter::new(file), Compression::fast())),
            finished: false,
        })
    }

    fn record(&mut self, value: &Value) -> Result<(), String> {
        let encoder = self.encoder.as_mut().ok_or("journal already finalized")?;
        serde_json::to_writer(&mut *encoder, value).map_err(|e| e.to_string())?;
        encoder.write_all(b"\n").map_err(|e| e.to_string())
    }

    fn finish(mut self) -> Result<PathBuf, String> {
        let encoder = self.encoder.take().ok_or("journal already finalized")?;
        let mut writer = encoder.finish().map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
        self.finished = true;
        Ok(self.path.clone())
    }
}

impl Drop for TickJournal {
    fn drop(&mut self) {
        if !self.finished {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn usage() -> &'static str {
    "Usage: arena-simulator [--world stadescape] [--bot PATH=COUNT ...] [--image IMAGE_ID=COUNT ...] \\
     [--epochs N] [--workers N] [--cluster-spawns] [--seed S] [--report FILE.md] [--python python3]\n       arena-simulator --compile-journal FILE.ticks.jsonl.gz [--replay-dir DIR]"
}

fn parse_args() -> Result<Config, String> {
    let root = Path::new(ROOT).parent().unwrap().parent().unwrap();
    let default_db = std::env::var_os("BOT_CONSOLE_DB_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("console/data/console.db"));
    let mut cfg = Config {
        world: "stadescape".into(),
        db: default_db,
        images: Vec::new(),
        bots: Vec::new(),
        epochs: 1,
        workers: None,
        cluster_spawns: false,
        seed: "arena-sim".into(),
        report: None,
        compile_journal: None,
        replay_dir: None,
        python: "python3".into(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--world" => cfg.world = args.next().ok_or("missing --world value")?,
            "--db" => cfg.db = PathBuf::from(args.next().ok_or("missing --db value")?),
            "--image" => {
                let value = args.next().ok_or("missing --image value")?;
                let (id, count) = value
                    .split_once('=')
                    .ok_or("--image format is IMAGE_ID=COUNT")?;
                let count = count.parse::<usize>().map_err(|_| "invalid image count")?;
                if id.trim().is_empty() || count == 0 {
                    return Err("image id and count must be non-empty/positive".into());
                }
                cfg.images.push((id.into(), count));
            }
            "--bot" => {
                let value = args.next().ok_or("missing --bot value")?;
                let (path, count) = value.rsplit_once('=').ok_or("--bot format is PATH=COUNT")?;
                let count = count.parse::<usize>().map_err(|_| "invalid bot count")?;
                if path.trim().is_empty() || count == 0 {
                    return Err("bot path and count must be non-empty/positive".into());
                }
                cfg.bots.push((PathBuf::from(path), count));
            }
            "--epochs" => {
                cfg.epochs = args
                    .next()
                    .ok_or("missing --epochs value")?
                    .parse()
                    .map_err(|_| "invalid epochs")?;
                if cfg.epochs == 0 || cfg.epochs > 10_000 {
                    return Err("epochs must be in 1..=10000".into());
                }
            }
            "--workers" => {
                let count = args
                    .next()
                    .ok_or("missing --workers value")?
                    .parse::<usize>()
                    .map_err(|_| "invalid worker count")?;
                if count == 0 || count > 256 {
                    return Err("workers must be in 1..=256".into());
                }
                cfg.workers = Some(count);
            }
            "--cluster-spawns" => cfg.cluster_spawns = true,
            "--seed" => cfg.seed = args.next().ok_or("missing --seed value")?,
            "--report" => {
                cfg.report = Some(PathBuf::from(args.next().ok_or("missing --report value")?))
            }
            "--compile-journal" => {
                cfg.compile_journal = Some(PathBuf::from(
                    args.next().ok_or("missing --compile-journal value")?,
                ))
            }
            "--replay-dir" => {
                cfg.replay_dir = Some(PathBuf::from(
                    args.next().ok_or("missing --replay-dir value")?,
                ))
            }
            "--python" => cfg.python = args.next().ok_or("missing --python value")?,
            "-h" | "--help" => return Err(usage().into()),
            other => return Err(format!("unknown argument {other}\n{}", usage())),
        }
    }
    if cfg.world != "stadescape" {
        return Err("only --world stadescape is currently supported".into());
    }
    if !cfg.bots.is_empty() && !cfg.images.is_empty() {
        return Err("use either --bot PATH=COUNT or --image ID=COUNT, not both".into());
    }
    if cfg.compile_journal.is_some() && (!cfg.bots.is_empty() || !cfg.images.is_empty()) {
        return Err("--compile-journal cannot be combined with --bot/--image".into());
    }
    if cfg.compile_journal.is_some() && cfg.cluster_spawns {
        return Err("--cluster-spawns cannot be combined with --compile-journal".into());
    }
    if cfg.replay_dir.is_some() && cfg.compile_journal.is_none() {
        return Err("--replay-dir requires --compile-journal".into());
    }
    Ok(cfg)
}

fn root() -> PathBuf {
    Path::new(ROOT)
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn list_images(cfg: &Config) -> Result<Vec<ImageProfile>, String> {
    let helper = root().join("scripts/arena_simulator_worker.py");
    let output = Command::new(&cfg.python)
        .arg(helper)
        .args(["--list-images", "--db"])
        .arg(&cfg.db)
        .arg("--world")
        .arg(&cfg.world)
        .output()
        .map_err(|e| format!("could not start Python image loader: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "could not load console images from {}: {}",
            cfg.db.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    serde_json::from_slice(&output.stdout).map_err(|e| format!("invalid image list: {e}"))
}

fn contestants(cfg: &Config) -> Result<Vec<Contestant>, String> {
    if !cfg.bots.is_empty() {
        let mut result = Vec::new();
        for (bot_index, (bot_path, count)) in cfg.bots.iter().enumerate() {
            let mut path = if bot_path.is_relative() {
                root().join(bot_path)
            } else {
                bot_path.clone()
            };
            if path.is_dir() {
                path.push("bot.py");
            }
            let path = path
                .canonicalize()
                .map_err(|e| format!("bot source {} is unavailable: {e}", path.display()))?;
            let name = path
                .parent()
                .and_then(Path::file_name)
                .or_else(|| path.file_stem())
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            for replica in 1..=*count {
                result.push(Contestant {
                    id: format!("bot{bot_index:03}_r{replica:03}"),
                    image_id: format!("code:{bot_index}"),
                    image_label: name.clone(),
                    label: format!("{name} #{replica}"),
                    entrypoint: path.clone(),
                    extra_args: String::new(),
                });
            }
        }
        if result.len() > 128 {
            return Err(format!(
                "{} instances exceed the 128 spawn-zone limit per epoch",
                result.len()
            ));
        }
        return Ok(result);
    }

    let profiles = list_images(cfg)?;
    let selections: Vec<(ImageProfile, usize)> = if cfg.images.is_empty() {
        profiles.into_iter().map(|p| (p, 1)).collect()
    } else {
        let mut selected = Vec::new();
        for (id, count) in &cfg.images {
            let profile = profiles
                .iter()
                .find(|p| p.id == *id)
                .ok_or_else(|| format!("image id {id:?} not found for world {}", cfg.world))?
                .clone();
            selected.push((profile, *count));
        }
        selected
    };
    if selections.is_empty() {
        return Err(format!(
            "no bot images found for world {} in {}",
            cfg.world,
            cfg.db.display()
        ));
    }
    let mut result = Vec::new();
    for (profile, count) in selections {
        let entrypoint = if profile.entrypoint.trim().is_empty() {
            &profile.script_path
        } else {
            &profile.entrypoint
        };
        let mut path = PathBuf::from(entrypoint);
        if path.is_relative() {
            path = root().join(path);
        }
        let path = path.canonicalize().map_err(|e| {
            format!(
                "entrypoint {} for image {} is unavailable: {e}",
                path.display(),
                profile.id
            )
        })?;
        let image_label = format!("{} / {}", profile.team_name, profile.image_name);
        for replica in 1..=count {
            result.push(Contestant {
                id: format!(
                    "img{}_{}_r{replica:03}",
                    profile
                        .id
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .collect::<String>(),
                    result.len()
                ),
                image_id: profile.id.clone(),
                image_label: image_label.clone(),
                label: format!("{image_label} #{replica}"),
                entrypoint: path.clone(),
                extra_args: profile.extra_args.clone(),
            });
        }
    }
    if result.len() > 128 {
        return Err(format!(
            "{} instances exceed the 128 spawn-zone limit per epoch",
            result.len()
        ));
    }
    Ok(result)
}

fn start_workers(
    contestants: &[Contestant],
    python: &str,
    requested_workers: Option<usize>,
) -> Result<(Vec<Worker>, HashMap<String, usize>), String> {
    let helper = root().join("scripts/arena_simulator_worker.py");
    let mut groups: BTreeMap<(PathBuf, String), Vec<Contestant>> = BTreeMap::new();
    for contestant in contestants {
        groups
            .entry((contestant.entrypoint.clone(), contestant.extra_args.clone()))
            .or_default()
            .push(contestant.clone());
    }
    let groups: Vec<_> = groups.into_iter().collect();
    let cpu_count = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
        .max(1);
    // A small amount of oversubscription keeps the pool busy when planners have
    // uneven workloads, while avoiding one memory-heavy interpreter per player.
    let default_workers = cpu_count.saturating_mul(2).min(32);
    let worker_budget = requested_workers
        .unwrap_or(default_workers)
        .max(groups.len())
        .min(contestants.len());
    let mut slots = vec![1usize; groups.len()];
    for _ in groups.len()..worker_budget {
        let next = (0..groups.len())
            .filter(|&i| slots[i] < groups[i].1.len())
            .max_by(|&a, &b| {
                (groups[a].1.len() as f64 / slots[a] as f64)
                    .total_cmp(&(groups[b].1.len() as f64 / slots[b] as f64))
            });
        if let Some(i) = next {
            slots[i] += 1;
        }
    }
    let mut plans = Vec::new();
    let mut assignments: HashMap<String, usize> = HashMap::new();
    for (group_index, ((entrypoint, extra_args), members)) in groups.iter().enumerate() {
        let count = slots[group_index];
        let mut partitions = vec![Vec::new(); count];
        for (i, contestant) in members.iter().enumerate() {
            let worker_index = plans.len() + (i % count);
            assignments.insert(contestant.id.clone(), worker_index);
            partitions[i % count].push(contestant.clone());
        }
        for partition in partitions {
            plans.push((entrypoint.clone(), extra_args.clone(), partition));
        }
    }
    eprintln!(
        "Пул планировщиков: {} Python-процессов для {} инстансов",
        plans.len(),
        contestants.len()
    );
    plans
        .into_iter()
        .map(|(entrypoint, extra_args, assigned)| {
            let mut child = Command::new(python)
                .arg("-u")
                .arg(&helper)
                .arg("--entrypoint")
                .arg(&entrypoint)
                .arg("--extra-args")
                .arg(&extra_args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .map_err(|e| format!("start worker {}: {e}", assigned[0].label))?;
            let input = BufWriter::new(child.stdin.take().ok_or("worker stdin unavailable")?);
            let output = BufReader::new(child.stdout.take().ok_or("worker stdout unavailable")?);
            Ok(Worker {
                contestants: assigned,
                _child: child,
                input,
                output,
            })
        })
        .collect::<Result<Vec<_>, String>>()
        .map(|workers| (workers, assignments))
}

fn run_epoch(
    cfg: &Config,
    contestants: &[Contestant],
    number: usize,
    workers: &mut [Worker],
    worker_assignments: &HashMap<String, usize>,
) -> Result<Epoch, String> {
    let seed = if number == 1 {
        cfg.seed.clone()
    } else {
        format!("{}-epoch-{number}", cfg.seed)
    };
    let registry = WorldRegistry::with_builtin_worlds();
    let mut world = registry.create(&cfg.world).map_err(|e| e.to_string())?;
    let spawn_count = if cfg.cluster_spawns {
        contestants.len()
    } else {
        contestants.len().max(32)
    };
    world.init_json(Some(json!({"size":900,"round_ticks":900,"round_seconds":1200,"spawn_count":spawn_count,"cluster_spawns":cfg.cluster_spawns})), &seed).map_err(|e| e.to_string())?;
    for c in contestants {
        world.on_player_join(&c.id).map_err(|e| e.to_string())?;
    }
    let mut journal = TickJournal::create(journal_temp_path(&cfg.seed, number))?;
    journal.record(&json!({
        "type": "meta",
        "game": "datsescape",
        "epoch": number,
        "seed": seed,
        "tick_ms": ms_per_tick(900, 1_200_000),
        "config": {"size":900,"round_ticks":900,"round_seconds":1200,"spawn_count":spawn_count,"cluster_spawns":cfg.cluster_spawns},
        "players": contestants.iter().map(|c| json!({"id":c.id,"label":c.label,"image":c.image_label})).collect::<Vec<_>>(),
    }))?;
    let initial_checkpoint = world.checkpoint_json().map_err(|e| e.to_string())?;
    journal.record(&json!({
        "type":"tick",
        "tick":0,
        "checkpoint":initial_checkpoint["_checkpoint"],
        "requests":[]
    }))?;
    let (ticks, ms) = world.round_clock().unwrap_or((900, 1_200_000));
    let dt = ms as f64 / ticks as f64 / 1000.0;
    let started = Instant::now();
    for tick in 1..=900u64 {
        let tick_started = Instant::now();
        let state_started = Instant::now();
        let mut commands: HashMap<PlayerId, Value> = HashMap::new();
        let mut bot_requests: HashMap<PlayerId, Value> = HashMap::new();
        for (worker_index, worker) in workers.iter_mut().enumerate() {
            for contestant in &worker.contestants {
                let state = world
                    .snapshot_json(Some(&contestant.id))
                    .map_err(|e| e.to_string())?;
                serde_json::to_writer(
                    &mut worker.input,
                    &json!({
                        "player_id": contestant.id,
                        "state": state,
                    }),
                )
                .map_err(|e| e.to_string())?;
                worker.input.write_all(b"\n").map_err(|e| e.to_string())?;
            }
            debug_assert!(worker
                .contestants
                .iter()
                .all(|c| worker_assignments.get(&c.id) == Some(&worker_index)));
        }
        for worker in workers.iter_mut() {
            worker.input.flush().map_err(|e| e.to_string())?;
        }
        let state_ms = state_started.elapsed().as_secs_f64() * 1000.0;
        let planner_started = Instant::now();
        let mut planner_sum_ms = 0.0f64;
        let mut planner_max_ms = 0.0f64;
        for worker in workers.iter_mut() {
            for contestant in &worker.contestants {
                let mut line = String::new();
                worker
                    .output
                    .read_line(&mut line)
                    .map_err(|e| format!("read planner {}: {e}", contestant.label))?;
                if line.is_empty() {
                    return Err(format!(
                        "planner {} exited at tick {tick}",
                        contestant.label
                    ));
                }
                let response: Value = serde_json::from_str(&line).map_err(|e| {
                    format!("planner {} returned invalid JSON: {e}", contestant.label)
                })?;
                if let Some(error) = response.get("error") {
                    return Err(format!(
                        "planner {} failed at tick {tick}: {error}",
                        contestant.label
                    ));
                }
                if response.get("player_id").and_then(Value::as_str) != Some(&contestant.id) {
                    return Err(format!(
                        "planner response order mismatch for {}",
                        contestant.label
                    ));
                }
                let command = response
                    .get("command")
                    .cloned()
                    .ok_or_else(|| format!("planner {} returned no command", contestant.label))?;
                bot_requests.insert(contestant.id.clone(), command.clone());
                let planner_ms = response["planner_ms"].as_f64().unwrap_or(0.0);
                planner_sum_ms += planner_ms;
                planner_max_ms = planner_max_ms.max(planner_ms);
                if !command
                    .get("mice")
                    .and_then(Value::as_array)
                    .is_some_and(Vec::is_empty)
                    || command.get("recall").and_then(Value::as_bool) == Some(true)
                {
                    commands.insert(contestant.id.clone(), command);
                }
            }
        }
        let planner_wall_ms = planner_started.elapsed().as_secs_f64() * 1000.0;
        let world_started = Instant::now();
        world
            .step_json(tick, &commands, dt)
            .map_err(|e| e.to_string())?;
        let world_ms = world_started.elapsed().as_secs_f64() * 1000.0;
        let journal_started = Instant::now();
        let checkpoint = world.checkpoint_json().map_err(|e| e.to_string())?;
        let command_count = commands.len();
        let ordered_requests: Vec<_> = contestants
            .iter()
            .map(|c| {
                json!({
                    "player_id": c.id,
                    "command": bot_requests.get(&c.id).cloned().unwrap_or_else(|| json!({"mice":[]}))
                })
            })
            .collect();
        journal.record(&json!({
            "type":"tick",
            "tick":tick,
            "checkpoint":checkpoint["_checkpoint"],
            "requests":ordered_requests
        }))?;
        let journal_ms = journal_started.elapsed().as_secs_f64() * 1000.0;
        let total_ms = tick_started.elapsed().as_secs_f64() * 1000.0;
        if tick.is_multiple_of(TICK_LOG_INTERVAL) {
            eprintln!(
                "[epoch {number:02}/{:02} tick {tick:03}/900] state={state_ms:.1}ms planner_wait={planner_wall_ms:.1}ms planner_sum={planner_sum_ms:.1}ms planner_max={planner_max_ms:.1}ms world={world_ms:.1}ms journal={journal_ms:.1}ms total={total_ms:.1}ms commands={command_count} responses={}",
                cfg.epochs,
                bot_requests.len()
            );
        }
    }
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let summary = world.summary_json().map_err(|e| e.to_string())?;
    let stats: HashMap<String, &Contestant> =
        contestants.iter().map(|c| (c.id.clone(), c)).collect();
    let mut rows: Vec<Row> = summary["players"]
        .as_array()
        .ok_or("server summary has no players")?
        .iter()
        .map(|p| {
            let id = p["id"].as_str().unwrap_or_default();
            let c = stats
                .get(id)
                .ok_or_else(|| format!("summary returned unknown player {id}"))?;
            Ok(Row {
                place: 0,
                image_id: c.image_id.clone(),
                image: c.image_label.clone(),
                team: c.label.clone(),
                score: p["score"].as_u64().unwrap_or(0),
                kills: p["kills"].as_u64().unwrap_or(0),
                losses: p["losses"].as_u64().unwrap_or(0),
                distance: p["distance"].as_u64().unwrap_or(0),
                coins: p["coins"].as_u64().unwrap_or(0),
                evacuated: p["evacuated"].as_u64().unwrap_or(0),
                traps: p["traps"].as_u64().unwrap_or(0),
                tournament_points: 0,
                rejected_commands: p["rejected_commands"].as_u64().unwrap_or(0),
            })
        })
        .collect::<Result<_, String>>()?;
    rows.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.kills.cmp(&a.kills))
            .then(a.losses.cmp(&b.losses))
            .then(a.distance.cmp(&b.distance))
            .then(a.team.cmp(&b.team))
    });
    for (i, row) in rows.iter_mut().enumerate() {
        row.place = i + 1;
        row.tournament_points = if row.score == 0 {
            0
        } else {
            TOURNAMENT_POINTS.get(i).copied().unwrap_or(0)
        };
    }
    let top_player_id = contestants
        .iter()
        .find(|c| c.label == rows[0].team)
        .map(|c| c.id.clone())
        .ok_or_else(|| "could not map top leaderboard row to player".to_string())?;
    journal.record(&json!({
        "type":"result",
        "winner":top_player_id.clone(),
        "top_row":rows[0],
        "summary":summary
    }))?;
    let journal_path = journal.finish()?;
    Ok(Epoch {
        number,
        seed,
        top_player_id,
        ticks_per_sec: 900.0 / (elapsed_ms / 1000.0),
        rows,
        journal_path,
    })
}

fn ms_per_tick(ticks: u64, round_ms: u64) -> u64 {
    (round_ms / ticks.max(1)).max(1)
}

fn write_jsonl_line(writer: &mut BufWriter<File>, value: &Value) -> Result<(), String> {
    serde_json::to_writer(&mut *writer, value).map_err(|e| e.to_string())?;
    writer.write_all(b"\n").map_err(|e| e.to_string())
}

fn write_replay_tick(
    writer: &mut BufWriter<File>,
    tick: u64,
    player_id: &str,
    world_state: &Value,
    command: &Value,
    seed: &str,
    round_elapsed_ms: u64,
) -> Result<(), String> {
    let envelope = json!({
        "phase": if tick >= 900 { "finished" } else { "running" },
        "game": "datsescape",
        "seed": seed,
        "tick": tick,
        "round_elapsed_ms": round_elapsed_ms,
        "world_state": world_state,
        "summary": null
    });
    write_jsonl_line(
        writer,
        &json!({
            "type": "tick",
            "tick": tick,
            "commands": {player_id: command},
            "snapshot": envelope
        }),
    )
}

fn command_for_player(requests: &Value, player_id: &str) -> Value {
    requests
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|item| item["player_id"].as_str() == Some(player_id))
        })
        .and_then(|item| item.get("command"))
        .cloned()
        .unwrap_or_else(|| json!({"mice":[]}))
}

fn command_paths(command: &Value, state: &Value) -> Value {
    let positions: HashMap<String, Value> = state["mice"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|mouse| Some((mouse["id"].as_str()?.to_string(), mouse["position"].clone())))
        .collect();
    let mut paths = serde_json::Map::new();
    for action in command["mice"].as_array().into_iter().flatten() {
        let Some(id) = action["id"].as_str() else {
            continue;
        };
        let Some(path) = action["path"].as_array().filter(|path| !path.is_empty()) else {
            continue;
        };
        let mut points = Vec::with_capacity(path.len() + 1);
        if let Some(position) = positions.get(id) {
            points.push(position.clone());
        }
        points.extend(path.iter().cloned());
        paths.insert(id.to_string(), Value::Array(points));
    }
    Value::Object(paths)
}

fn safe_component(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Compile one ordinary visualizer recording per player from the shared archive.
/// Each checkpoint is restored once, then used to produce every player's view.
fn compile_epoch_replays(
    journal_path: &Path,
    output_dir: &Path,
    world_slug: &str,
) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(output_dir).map_err(|e| e.to_string())?;
    let file = File::open(journal_path).map_err(|e| e.to_string())?;
    let decoder = GzDecoder::new(BufReader::new(file));
    let registry = WorldRegistry::with_builtin_worlds();
    let mut world = registry.create(world_slug).map_err(|e| e.to_string())?;
    let mut seed = String::new();
    let mut tick_ms = 1_333u64;
    let mut players: Vec<String> = Vec::new();
    let mut outputs: BTreeMap<String, BufWriter<File>> = BTreeMap::new();
    let mut output_paths: Vec<PathBuf> = Vec::new();
    let mut previous_checkpoint: Option<Value> = None;
    let mut previous_tick = None;
    let mut final_summary = Value::Null;

    for line in BufReader::new(decoder).lines() {
        let line = line.map_err(|e| e.to_string())?;
        let record: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        match record["type"].as_str().unwrap_or_default() {
            "meta" => {
                seed = record["seed"].as_str().unwrap_or_default().to_string();
                let epoch = record["epoch"].as_u64().unwrap_or_default();
                tick_ms = record["tick_ms"].as_u64().unwrap_or(tick_ms);
                let safe_seed = safe_component(&seed);
                let descriptors = record["players"]
                    .as_array()
                    .ok_or("journal metadata has no players")?;
                for descriptor in descriptors {
                    let id = descriptor["id"]
                        .as_str()
                        .ok_or("journal player has no id")?
                        .to_string();
                    let label = descriptor["label"].as_str().unwrap_or(&id);
                    let path = output_dir.join(format!(
                        "{safe_seed}-epoch-{epoch:03}-{}-{}.jsonl",
                        safe_component(&id),
                        safe_component(label)
                    ));
                    let mut output = BufWriter::new(
                        File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?,
                    );
                    write_jsonl_line(
                        &mut output,
                        &json!({"type":"meta","game":"datsescape","seed":seed,"tick_ms":tick_ms,"started_at_unix_ms":0}),
                    )?;
                    players.push(id.clone());
                    outputs.insert(id, output);
                    output_paths.push(path);
                }
            }
            "tick" => {
                let tick = record["tick"].as_u64().ok_or("journal tick missing")?;
                if let Some(checkpoint) = previous_checkpoint.take() {
                    world
                        .restore_snapshot_json(json!({"_checkpoint":checkpoint}))
                        .map_err(|e| e.to_string())?;
                    for player_id in &players {
                        let output = outputs.get_mut(player_id).unwrap();
                        let mut state = world
                            .snapshot_json(Some(player_id))
                            .map_err(|e| e.to_string())?;
                        let command = command_for_player(&record["requests"], player_id);
                        state["bot_paths"] = command_paths(&command, &state);
                        write_replay_tick(
                            output,
                            tick.saturating_sub(1),
                            player_id,
                            &state,
                            &command,
                            &seed,
                            tick.saturating_sub(1) * tick_ms,
                        )?;
                    }
                }
                previous_checkpoint = Some(record["checkpoint"].clone());
                previous_tick = Some(tick);
            }
            "result" => final_summary = record["summary"].clone(),
            _ => {}
        }
    }
    if previous_tick != Some(900) {
        return Err(format!(
            "journal ended at tick {:?}, expected 900",
            previous_tick
        ));
    }
    let final_checkpoint = previous_checkpoint.ok_or("final checkpoint missing")?;
    world
        .restore_snapshot_json(json!({"_checkpoint":final_checkpoint}))
        .map_err(|e| e.to_string())?;
    for player_id in &players {
        let output = outputs.get_mut(player_id).unwrap();
        let final_state = world
            .snapshot_json(Some(player_id))
            .map_err(|e| e.to_string())?;
        write_replay_tick(
            output,
            900,
            player_id,
            &final_state,
            &json!({"mice":[]}),
            &seed,
            900 * tick_ms,
        )?;
        let player_summary = final_summary["players"]
            .as_array()
            .and_then(|items| {
                items
                    .iter()
                    .find(|item| item["id"].as_str() == Some(player_id))
            })
            .cloned()
            .unwrap_or_else(|| json!({"id":player_id}));
        write_jsonl_line(
            output,
            &json!({
                "type":"summary",
                "final_tick":900,
                "summary":{
                    "turn":900,
                    "scores":{player_id:player_summary["score"]},
                    "kills":{player_id:player_summary["kills"]},
                    "players":[player_summary]
                }
            }),
        )?;
        output.flush().map_err(|e| e.to_string())?;
    }
    Ok(output_paths)
}

fn md_row(r: &Row) -> String {
    format!(
        "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
        r.place,
        r.team,
        r.score,
        r.kills,
        r.losses,
        r.distance,
        r.coins,
        r.evacuated,
        r.traps,
        r.tournament_points,
        r.rejected_commands
    )
}

fn report(cfg: &Config, epochs: &[Epoch], contestants: &[Contestant]) -> String {
    let spawn_layout = if cfg.cluster_spawns {
        "сгруппированные"
    } else {
        "распределённые"
    };
    let mut out = format!(
        "# Arena Simulator: {}\n\nSeed: `{}` · эпох: {} · ходов: 900 · игроков в лобби: {} · спавны: {}\n\n",
        cfg.world,
        cfg.seed,
        epochs.len(),
        contestants.len(),
        spawn_layout
    );
    for e in epochs {
        out += &format!("## Эпоха {} — seed `{}`\n\nСкорость: {:.1} ходов/с\n\n| Место | Команда / инстанс | Счёт | Уничтожено | Потеряно мышей | Пройдено | Монеты | Эвакуировано | Ловушки | Баллы | Отказано команд |\n|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n", e.number,e.seed,e.ticks_per_sec);
        for r in &e.rows {
            out += &md_row(r);
        }
        out += "\n";
    }
    let mut grouped: BTreeMap<(String, String), Vec<&Row>> = BTreeMap::new();
    for e in epochs {
        for r in &e.rows {
            grouped
                .entry((r.image_id.clone(), r.image.clone()))
                .or_default()
                .push(r);
        }
    }
    out += "## Распределение по образам\n\n| Образ | Инстансов | Среднее место | Распределение мест | Победы | Счёт среднее (мин–макс) | Уничтожено | Потеряно | Пройдено | Монеты | Эвакуации | Ловушки | Баллы среднее | Отказано команд |\n|---|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n";
    for ((image_id, image), rows) in grouped {
        let avg = |f: fn(&Row) -> u64| -> f64 {
            rows.iter().map(|r| f(r) as f64).sum::<f64>() / rows.len() as f64
        };
        let wins = rows.iter().filter(|r| r.place == 1).count();
        let mut places: BTreeMap<usize, usize> = BTreeMap::new();
        for r in &rows {
            *places.entry(r.place).or_default() += 1;
        }
        let place_distribution = places
            .iter()
            .map(|(place, count)| format!("{place}:{count}"))
            .collect::<Vec<_>>()
            .join(", ");
        let instances = contestants
            .iter()
            .filter(|c| c.image_id == image_id)
            .count();
        out += &format!("| {} | {} | {:.2} | {} | {} | {:.1} ({}–{}) | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} |\n",
            format!("{image} [{image_id}]"), instances, rows.iter().map(|r|r.place as f64).sum::<f64>()/rows.len() as f64, place_distribution, wins,
            avg(|r|r.score), rows.iter().map(|r|r.score).min().unwrap_or(0), rows.iter().map(|r|r.score).max().unwrap_or(0),
            avg(|r|r.kills),avg(|r|r.losses),avg(|r|r.distance),avg(|r|r.coins),avg(|r|r.evacuated),avg(|r|r.traps),avg(|r|r.tournament_points),avg(|r|r.rejected_commands));
    }
    out += "\n`Баллы` — турнирные очки за место по таблице DR-006; при нулевом счёте начисляется 0. `Ловушки` — число срабатываний ям, телепортов и попаданий шаров по команде.\n";
    out
}

fn replay_player_path(seed: &str, epoch: usize, player_id: &str, label: &str) -> PathBuf {
    root().join(format!(
        "samples/recordings/arena-simulator/{}-epoch-{epoch:03}-{}-{}.jsonl",
        safe_component(seed),
        safe_component(player_id),
        safe_component(label)
    ))
}

fn journal_output_path(epoch: &Epoch) -> PathBuf {
    let safe_seed: String = epoch
        .seed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    root().join(format!(
        "samples/recordings/arena-simulator/{safe_seed}-epoch-{:03}-top1.ticks.jsonl.gz",
        epoch.number
    ))
}

fn journal_temp_path(seed: &str, epoch: usize) -> PathBuf {
    let safe_seed: String = seed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    std::env::temp_dir().join(format!(
        "arena-simulator-{}-{safe_seed}-epoch-{epoch}.ticks.jsonl.gz",
        std::process::id()
    ))
}

fn main() {
    let cfg = match parse_args() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    if let Some(journal_path) = cfg.compile_journal.as_ref() {
        let replay_dir = cfg.replay_dir.clone().unwrap_or_else(|| {
            journal_path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf()
        });
        match compile_epoch_replays(journal_path, &replay_dir, &cfg.world) {
            Ok(paths) => println!(
                "Собрано JSONL игроков: {} (каталог {})",
                paths.len(),
                replay_dir.display()
            ),
            Err(error) => {
                eprintln!("Не удалось собрать JSONL игроков: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    let contestants = match contestants(&cfg) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    eprintln!(
        "Старт: {} образов, {} инстансов в лобби, {} эпох, seed {}, спавны {}",
        cfg.images.len().max(cfg.bots.len()).max(1),
        contestants.len(),
        cfg.epochs,
        cfg.seed,
        if cfg.cluster_spawns {
            "кластерные"
        } else {
            "распределённые"
        }
    );
    let (mut workers, worker_assignments) =
        match start_workers(&contestants, &cfg.python, cfg.workers) {
            Ok(pool) => pool,
            Err(error) => {
                eprintln!("Не удалось запустить пул планировщиков: {error}");
                std::process::exit(1);
            }
        };
    let mut epochs = Vec::new();
    let mut best_epoch: Option<Epoch> = None;
    for n in 1..=cfg.epochs {
        match run_epoch(&cfg, &contestants, n, &mut workers, &worker_assignments) {
            Ok(e) => {
                eprintln!("Эпоха {n}: {:.1} ходов/с", e.ticks_per_sec);
                let replay_dir = root().join("samples/recordings/arena-simulator");
                match compile_epoch_replays(&e.journal_path, &replay_dir, &cfg.world) {
                    Ok(paths) => {
                        eprintln!("Эпоха {n}: JSONL сохранены для {} игроков", paths.len())
                    }
                    Err(error) => {
                        eprintln!("Не удалось собрать JSONL игроков эпохи {n}: {error}");
                        std::process::exit(1);
                    }
                }
                let is_better = best_epoch.as_ref().is_none_or(|best| {
                    let a = &e.rows[0];
                    let b = &best.rows[0];
                    a.score
                        .cmp(&b.score)
                        .then(a.kills.cmp(&b.kills))
                        .then(b.losses.cmp(&a.losses))
                        .then(b.distance.cmp(&a.distance))
                        .is_gt()
                });
                if is_better {
                    if let Some(previous) = best_epoch.replace(e.clone()) {
                        let _ = fs::remove_file(previous.journal_path);
                    }
                } else {
                    let _ = fs::remove_file(&e.journal_path);
                }
                epochs.push(e);
            }
            Err(e) => {
                eprintln!("Симуляция остановлена: {e}");
                std::process::exit(1);
            }
        }
    }
    let best_epoch = best_epoch.expect("at least one epoch was run");
    let archive_path = journal_output_path(&best_epoch);
    if let Some(parent) = archive_path.parent() {
        if let Err(error) = fs::create_dir_all(parent) {
            eprintln!("Не удалось создать каталог журнала: {error}");
            std::process::exit(1);
        }
    }
    if let Err(error) = fs::copy(&best_epoch.journal_path, &archive_path) {
        eprintln!("Не удалось сохранить сжатый журнал: {error}");
        std::process::exit(1);
    }
    let _ = fs::remove_file(&best_epoch.journal_path);
    let winner = contestants
        .iter()
        .find(|c| c.id == best_epoch.top_player_id)
        .map(|c| c.label.as_str())
        .unwrap_or(&best_epoch.top_player_id);
    eprintln!("Сжатый журнал: {}", archive_path.display());
    let winner_jsonl = replay_player_path(
        &best_epoch.seed,
        best_epoch.number,
        &best_epoch.top_player_id,
        winner,
    );
    eprintln!("JSONL топ-1: {}", winner_jsonl.display());
    let markdown = report(&cfg, &epochs, &contestants);
    let path = cfg.report.unwrap_or_else(|| {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        root().join(format!(
            "reports/arena-simulator-{}-{now}.md",
            cfg.seed
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                })
                .collect::<String>()
        ))
    });
    if let Some(parent) = path.parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            eprintln!("create report dir: {e}");
            std::process::exit(1);
        }
    }
    if let Err(e) = fs::write(&path, markdown) {
        eprintln!("write report {}: {e}", path.display());
        std::process::exit(1);
    }
    println!("Отчёт: {}", path.display());
}
