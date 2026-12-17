use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::BTreeMap,
    env, fs, io,
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixListener,
    time::timeout,
};

const FAMILIES: [&str; 6] = ["red", "orange", "yellow", "green", "blue", "purple"];
pub const COLORS: [[f32; 4]; 6] = [
    [0.8, 0.776, 0.459, 1.0],
    [0.235, 0.635, 0.651, 1.0],
    [0.831, 0.98, 0.82, 1.0],
    [0.902, 0.659, 0.659, 1.0],
    [0.69, 0.584, 0.82, 1.0],
    [0.902, 0.722, 0.522, 1.0],
];

#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub struct State {
    pub global_speed: f32,
    pub matrix: BTreeMap<String, f32>,
    pub colors: Option<[[f32; 4]; 6]>,
    #[serde(default = "default_sizes")]
    pub sizes: [f32; 6],
    #[serde(default = "default_softness")]
    pub softness: f32,
}
fn default_sizes() -> [f32; 6] {
    [1.0; 6]
}
fn default_softness() -> f32 {
    0.5
}

impl Default for State {
    fn default() -> Self {
        let mut matrix = BTreeMap::new();
        for (i, from) in FAMILIES.iter().enumerate() {
            for (j, to) in FAMILIES.iter().enumerate() {
                let k = i * 6 + j;
                matrix.insert(
                    format!("{from}_to_{to}"),
                    ((k / 4) as f32 * 0.5 + (k % 4) as f32 * 0.2).sin(),
                );
            }
        }
        Self {
            global_speed: 0.2,
            matrix,
            colors: Some(COLORS),
            sizes: default_sizes(),
            softness: default_softness(),
        }
    }
}

impl State {
    fn validate(&self) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.softness)
            || self.sizes.iter().any(|n| !(0.25..=4.0).contains(n))
            || self
                .colors
                .iter()
                .flatten()
                .flatten()
                .any(|n| !(0.0..=1.0).contains(n))
        {
            return Err("softness and RGBA channels must be 0..1; size must be 0.25..4".into());
        }
        if !(0.0..=2.0).contains(&self.global_speed) {
            return Err("speed must be between 0 and 2".into());
        }
        if self.matrix.len() != 36
            || !FAMILIES.iter().all(|a| {
                FAMILIES.iter().all(|b| {
                    self.matrix
                        .get(&format!("{a}_to_{b}"))
                        .is_some_and(|v| (-1.0..=1.0).contains(v))
                })
            })
        {
            return Err("matrix must contain 36 family pairs in [-1, 1]".into());
        }
        Ok(())
    }
    pub fn packed_matrix(&self) -> [[f32; 4]; 9] {
        let mut packed = [[0.0; 4]; 9];
        for (i, a) in FAMILIES.iter().enumerate() {
            for (j, b) in FAMILIES.iter().enumerate() {
                let k = i * 6 + j;
                packed[k / 4][k % 4] = self.matrix[&format!("{a}_to_{b}")];
            }
        }
        packed
    }
}

pub fn config_dir() -> Result<PathBuf, String> {
    let root = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or("set HOME or XDG_CONFIG_HOME to store wallpaper settings")?;
    Ok(root.join("particular"))
}

pub fn load(path: &Path) -> Result<State, String> {
    match fs::read(path) {
        Ok(data) => decode_state(path, &data),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn decode_state(path: &Path, data: &[u8]) -> Result<State, String> {
    let mut state: State =
        serde_json::from_slice(data).map_err(|e| format!("{}: {e}", path.display()))?;
    state.colors.get_or_insert(COLORS);
    state
        .validate()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_state_gains_neutral_appearance() {
        let current = State::default();
        let legacy = json!({"global_speed":0.4,"matrix":current.matrix,"colors":COLORS});
        let upgraded: State = serde_json::from_value(legacy).unwrap();
        upgraded.validate().unwrap();
        assert_eq!(upgraded.sizes, [1.0; 6]);
        assert_eq!(upgraded.softness, 0.5);
        assert_eq!(upgraded.global_speed, 0.4);
    }

    #[test]
    fn drag_is_one_undo_step_even_after_a_rejected_edit() {
        let config = env::temp_dir().join(format!("particular-drag-{}", std::process::id()));
        let mut state = State::default();
        let pending = Mutex::new(None);
        let mut history = History::default();
        let original = state.clone();
        for (speed, accepted) in [(0.8, true), (1.2, true), (3.0, false)] {
            let req = serde_json::from_value(
                json!({"command":"update", "speed":speed, "edit_group":"drag"}),
            )
            .unwrap();
            assert_eq!(
                apply(req, &mut state, &config, &pending, &mut history).is_ok(),
                accepted
            );
        }
        assert_eq!(state.global_speed, 1.2);
        apply(Request::Undo, &mut state, &config, &pending, &mut history).unwrap();
        assert!(state == original && load(&config.join("state.json")).unwrap() == original);
        assert!(history.previous.is_none());
        fs::remove_dir_all(config).unwrap();
    }
}

fn save(path: &Path, state: &State) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, serde_json::to_vec_pretty(state)?)?;
    fs::rename(temp, path)
}

// Publish only complete snapshots, without replacing an existing scene even
// when two login sessions share the same config directory.
fn save_new_scene(path: &Path, state: &State) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, serde_json::to_vec_pretty(state)?)?;
    let result = fs::hard_link(&temp, path);
    let _ = fs::remove_file(temp);
    result
}

// Holding the advisory lock through unlink prevents simultaneous starts from stealing a live socket.
pub struct Endpoint {
    path: PathBuf,
    _lock: fs::File,
    listener: UnixListener,
}
impl Endpoint {
    pub fn bind() -> Result<Self, Box<dyn std::error::Error>> {
        let dir = env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or("set XDG_RUNTIME_DIR by starting Particular inside your Wayland session")?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("particular.lock"))?;
        lock.try_lock()
            .map_err(|e| format!("cannot acquire Particular lock (already running?): {e}"))?;
        let path = dir.join("particular.sock");
        if let Ok(meta) = path.symlink_metadata() {
            if !meta.file_type().is_socket() {
                return Err(format!("refusing to replace non-socket {}", path.display()).into());
            }
            fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path)?;
        Ok(Self {
            path,
            _lock: lock,
            listener,
        })
    }
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Appearance {
    size: Option<f32>,
    red: Option<f32>,
    green: Option<f32>,
    blue: Option<f32>,
    opacity: Option<f32>,
}

#[derive(Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    GetState,
    ListScenes,
    SaveScene {
        name: String,
    },
    LoadScene {
        name: String,
    },
    Undo,
    Stop,
    SaveDefault,
    ResetDefault,
    Update {
        edit_group: Option<String>,
        speed: Option<f32>,
        softness: Option<f32>,
        #[serde(default)]
        families: BTreeMap<String, Appearance>,
        #[serde(default)]
        matrix: BTreeMap<String, f32>,
    },
}

const STARTERS: [&str; 3] = ["quiet-drift", "clusters", "chase"];

fn starter(name: &str) -> Option<State> {
    let (speed, softness) = match name {
        "quiet-drift" => (0.12, 0.85),
        "clusters" => (0.55, 0.35),
        "chase" => (0.9, 0.5),
        _ => return None,
    };
    let mut scene = State {
        global_speed: speed,
        softness,
        ..State::default()
    };
    for (i, from) in FAMILIES.iter().enumerate() {
        for (j, to) in FAMILIES.iter().enumerate() {
            let force = match name {
                "quiet-drift" => 0.06,
                "clusters" if i == j => 0.9,
                "clusters" => -0.35,
                _ if (i + 1) % 6 == j => 0.95,
                _ if (j + 1) % 6 == i => -0.75,
                _ => 0.0,
            };
            scene.matrix.insert(format!("{from}_to_{to}"), force);
        }
    }
    Some(scene)
}

fn valid_name(name: &str) -> bool {
    (1..=48).contains(&name.len())
        && name
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_lowercase() || b.is_ascii_digit() || (i != 0 && b == b'-'))
}

fn scene_path(config: &Path, name: &str) -> Result<PathBuf, String> {
    if !valid_name(name) {
        return Err(
            "Use 1–48 lowercase letters, digits or hyphens; start with a letter or digit.".into(),
        );
    }
    Ok(config.join("scenes").join(format!("{name}.json")))
}

fn list_scenes(config: &Path) -> Result<Vec<String>, String> {
    let mut names: Vec<_> = STARTERS.iter().map(|s| s.to_string()).collect();
    let entries = match fs::read_dir(config.join("scenes")) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(names),
        Err(e) => return Err(format!("cannot list scenes: {e}")),
    };
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
            continue;
        }
        if let Some(name) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
        {
            if valid_name(name) && !STARTERS.contains(&name) {
                names.push(name.into());
            }
        }
    }
    names[STARTERS.len()..].sort();
    Ok(names)
}

#[derive(Default)]
struct History {
    previous: Option<State>,
    group: Option<String>,
}

fn apply(
    request: Request,
    current: &mut State,
    config: &Path,
    pending: &Mutex<Option<State>>,
    history: &mut History,
) -> Result<(), String> {
    let undoing = matches!(request, Request::Undo);
    let mut group = None;
    let next = match request {
        Request::GetState => return Ok(()),
        Request::ListScenes => unreachable!(),
        Request::SaveScene { name } => {
            let path = scene_path(config, &name)?;
            if STARTERS.contains(&name.as_str()) {
                return Err(format!("Scene '{name}' already exists; choose a new name."));
            }
            save_new_scene(&path, current).map_err(|e| match e.kind() {
                io::ErrorKind::AlreadyExists => {
                    format!("Scene '{name}' already exists; choose a new name.")
                }
                _ => format!("cannot save scene: {e}"),
            })?;
            return Ok(());
        }
        Request::LoadScene { name } => match starter(&name) {
            Some(scene) => scene,
            None => {
                let path = scene_path(config, &name)?;
                let data =
                    fs::read(&path).map_err(|e| format!("cannot load scene '{name}': {e}"))?;
                decode_state(&path, &data)?
            }
        },
        Request::Undo => history.previous.clone().ok_or("Nothing to undo.")?,
        Request::SaveDefault => {
            save(&config.join("default.json"), current).map_err(|e| e.to_string())?;
            return Ok(());
        }
        Request::ResetDefault => load(&config.join("default.json"))?,
        Request::Update {
            edit_group,
            speed,
            matrix,
            softness,
            families,
        } => {
            group = edit_group;
            let mut next = current.clone();
            if let Some(speed) = speed {
                next.global_speed = speed;
            }
            next.matrix.extend(matrix);
            if let Some(s) = softness {
                next.softness = s;
            }
            for (name, family) in families {
                let i = FAMILIES
                    .iter()
                    .position(|f| f == &name)
                    .ok_or_else(|| format!("unknown family: {name}"))?;
                if let Some(size) = family.size {
                    next.sizes[i] = size;
                }
                let color = &mut next.colors.get_or_insert(COLORS)[i];
                for (channel, update) in
                    color
                        .iter_mut()
                        .zip([family.red, family.green, family.blue, family.opacity])
                {
                    if let Some(v) = update {
                        *channel = v;
                    }
                }
            }
            next
        }
        Request::Stop => unreachable!(),
    };
    next.validate()?;
    if &next == current {
        return Ok(());
    }
    save(&config.join("state.json"), &next).map_err(|e| format!("cannot save settings: {e}"))?;
    if undoing {
        history.previous = None;
    } else if group.is_none() || history.group != group {
        history.previous = Some(current.clone());
    }
    history.group = group;
    if history.previous.as_ref() == Some(&next) {
        *history = History::default();
    }
    *pending.lock().unwrap() = Some(next.clone());
    *current = next;
    Ok(())
}

#[derive(Serialize)]
struct Accepted<'a> {
    ok: bool,
    can_undo: bool,
    state: &'a State,
}

pub async fn serve(
    endpoint: Endpoint,
    config: PathBuf,
    mut current: State,
    pending: Arc<Mutex<Option<State>>>,
    signal: calloop::LoopSignal,
) {
    let limit = Duration::from_secs(2);
    let mut history = History::default();
    while let Ok((mut stream, _)) = endpoint.listener.accept().await {
        // One EOF-framed request per connection. Bound both its size and its lifetime.
        let mut data = Vec::new();
        let reply = match timeout(limit, (&mut stream).take(16385).read_to_end(&mut data)).await {
            Ok(Ok(n)) if n <= 16384 => match serde_json::from_slice(&data) {
                Ok(Request::Stop) => {
                    drop(endpoint);
                    let _ = stream.write_all(b"{\"ok\":true}").await;
                    signal.stop();
                    signal.wakeup();
                    return;
                }
                Ok(Request::ListScenes) => list_scenes(&config).map(Some),
                Ok(req) => apply(req, &mut current, &config, &pending, &mut history).map(|_| {
                    if pending.lock().unwrap().is_some() { signal.wakeup(); }
                    None
                }),
                Err(e) => Err(format!("invalid command: {e}")),
            },
            _ => Err("incomplete or oversized command".into()),
        };
        let response = match reply {
            Ok(Some(scenes)) => json!({"ok": true, "scenes": scenes}).to_string(),
            Ok(None) => serde_json::to_string(&Accepted {
                ok: true,
                can_undo: history.previous.is_some(),
                state: &current,
            })
            .unwrap(),
            Err(e) => json!({"ok":false,"error":e}).to_string(),
        };
        let _ = timeout(limit, stream.write_all(response.as_bytes())).await;
    }
    tracing::error!("control socket listener failed");
    signal.stop();
    signal.wakeup();
}
