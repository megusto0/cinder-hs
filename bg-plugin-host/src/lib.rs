mod storage;

use sha2::{Digest, Sha256};
use std::path::PathBuf;
use storage::Storage;
use wasmtime::{
    Config, Engine, Result, Store, StoreLimits, StoreLimitsBuilder,
    component::{Component, HasSelf, Linker},
    ensure,
    error::Context,
};

mod bindings {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "tracker-plugin",
    });
}

use bindings::tavern_trace::battlegrounds::storage::{Host, StorageError};
pub use bindings::{Badge, EventKind, MatchPhase, Observation};

pub const MAX_COMPONENT_BYTES: usize = 1024 * 1024;
const MAX_MEMORY_BYTES: usize = 16 * 1024 * 1024;
const FUEL_PER_EVENT: u64 = 1_000_000;

/// Each guest lives in a separate store with a binary-scoped storage capability.
pub struct PluginHost {
    engine: Engine,
    database: Option<PathBuf>,
}

pub struct Plugin {
    guest: bindings::TrackerPlugin,
    store: Store<GuestState>,
    disabled: bool,
}

struct GuestState {
    limits: StoreLimits,
    storage: Storage,
}

impl Host for GuestState {
    fn get(&mut self, key: String) -> std::result::Result<Option<Vec<u8>>, StorageError> {
        self.storage.get(&key)
    }

    fn put(&mut self, key: String, value: Vec<u8>) -> std::result::Result<(), StorageError> {
        self.storage.put(&key, &value)
    }

    fn remove(&mut self, key: String) -> std::result::Result<bool, StorageError> {
        self.storage.remove(&key)
    }
}

impl PluginHost {
    pub fn new() -> Result<Self> {
        Self::create(None)
    }

    pub fn with_storage(database: PathBuf) -> Result<Self> {
        Self::create(Some(database))
    }

    fn create(database: Option<PathBuf>) -> Result<Self> {
        let mut config = Config::new();
        config.consume_fuel(true).wasm_component_model(true);
        let engine = Engine::new(&config).context("initialize the WebAssembly engine")?;
        Ok(Self { engine, database })
    }

    pub fn load(&self, component_binary: &[u8]) -> Result<Plugin> {
        ensure!(
            component_binary.len() <= MAX_COMPONENT_BYTES,
            "WebAssembly component exceeds 1 MiB"
        );
        let program = Component::from_binary(&self.engine, component_binary)
            .context("compile the WebAssembly component")?;
        let limits = StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY_BYTES)
            .memories(1)
            .instances(8)
            .table_elements(2048)
            .tables(2)
            .build();
        let storage = Storage::new(
            self.database.clone(),
            Sha256::digest(component_binary).into(),
        );
        let mut store = Store::new(&self.engine, GuestState { limits, storage });
        store.limiter(|state| &mut state.limits);
        store.set_fuel(FUEL_PER_EVENT)?;
        let mut linker = Linker::new(&self.engine);
        bindings::TrackerPlugin::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state)?;
        let guest = bindings::TrackerPlugin::instantiate(&mut store, &program, &linker)
            .context("instantiate plugin with the tracker storage capability")?;
        Ok(Plugin {
            guest,
            store,
            disabled: false,
        })
    }
}

impl Plugin {
    pub fn dispatch(&mut self, observation: Observation) -> Result<Vec<Badge>> {
        ensure!(!self.disabled, "Plugin disabled after its previous error");
        let outcome = self.dispatch_once(observation);
        if outcome.is_err() {
            self.disabled = true;
        }
        outcome
    }

    fn dispatch_once(&mut self, observation: Observation) -> Result<Vec<Badge>> {
        self.store.set_fuel(FUEL_PER_EVENT)?;
        self.store.data_mut().storage.begin_callback();
        let outcome = self.call_guest(observation);
        let transaction = self
            .store
            .data_mut()
            .storage
            .finish_callback(outcome.is_ok());
        let badges = outcome?;
        transaction
            .map_err(|error| wasmtime::format_err!("could not commit plugin storage: {error}"))?;
        Ok(badges)
    }

    fn call_guest(&mut self, observation: Observation) -> Result<Vec<Badge>> {
        // Lift owned badges before the guest's canonical post-return cleanup.
        // Wasmtime charges fuel for canonical ABI copies as well as guest execution.
        let badges = self
            .guest
            .call_on_event(&mut self.store, observation)
            .context("plugin event trapped")?;
        ensure!(badges.len() <= 16, "Plugin returned more than 16 badges");
        ensure!(badges.iter().all(|badge| badge.label.len() <= 128 && !badge.label.chars().any(char::is_control)),
            "Plugin returned an invalid badge label");
        Ok(badges)
    }
}
