//! Placement is opt-in and independent of priority. The OS keeps choosing
//! individual cores within each pool, including which SMT sibling to use.
use super::{Cpu, Role, Topology};
use std::{
    collections::{HashMap, HashSet},
    io,
};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Pool {
    Game,
    Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Strategy {
    Hybrid,
    SharedL3,
}

#[derive(Debug)]
pub(super) struct Placement {
    pub(super) strategy: Strategy,
    pub(super) allowed: Vec<u32>,
    pub(super) game: Vec<u32>,
    pub(super) background: Vec<u32>,
}

impl Placement {
    pub(super) fn detect(topology: &Topology) -> Option<Self> {
        let cpus = &topology.cpus;

        // A NUMA policy would also need to account for memory placement.
        if topology.nodes != 1 || cpus.iter().any(|c| c.node.is_none()) {
            return None;
        }

        // A hybrid CPU may itself have multiple L3 domains. Classify cores
        // first, so a large cache cannot accidentally select E-cores.
        let classes: HashSet<_> = cpus.iter().map(|cpu| cpu.capacity).collect();
        match classes.len() {
            1 if topology.caches >= 2 => Self::cache_domains(cpus),
            2 if !classes.contains(&None) => {
                let fast = classes.into_iter().max()?;
                Self::split(cpus, |c| c.capacity == fast, Strategy::Hybrid)
            }
            _ => None,
        }
    }

    fn cache_domains(cpus: &[Cpu]) -> Option<Self> {
        let mut caches = HashMap::new();
        for cpu in cpus {
            let size = cpu.l3_bytes?;
            let entry = caches
                .entry(cpu.cache?)
                .or_insert((size, HashSet::new(), cpu.id));

            if size == 0 || size != entry.0 {
                return None;
            }

            entry.1.insert(cpu.core);
            entry.2 = entry.2.min(cpu.id);
        }

        // Choose by cache size, then available physical cores, then stable ID.
        let (&chosen, _) = caches
            .iter()
            .max_by_key(|(_, (size, cores, id))| (*size, cores.len(), std::cmp::Reverse(*id)))?;

        Self::split(cpus, |c| c.cache == Some(chosen), Strategy::SharedL3)
    }

    fn split(cpus: &[Cpu], game: impl Fn(&Cpu) -> bool, strategy: Strategy) -> Option<Self> {
        let min_cores = match strategy {
            Strategy::Hybrid => 2,
            Strategy::SharedL3 => 4,
        };
        let mut foreground = HashSet::new();
        let mut other = HashSet::new();
        let mut result = Self {
            strategy,
            allowed: Vec::new(),
            game: Vec::new(),
            background: Vec::new(),
        };

        for cpu in cpus {
            result.allowed.push(cpu.id);

            if game(cpu) {
                foreground.insert(cpu.core);
                result.game.push(cpu.id);
            } else {
                other.insert(cpu.core);
                result.background.push(cpu.id);
            }
        }

        if foreground.len() < min_cores
            || other.len() < min_cores
            || !foreground.is_disjoint(&other)
        {
            return None;
        }

        result.allowed.sort_unstable();

        if result.allowed.windows(2).any(|w| w[0] == w[1]) {
            return None;
        }

        result.game.sort_unstable();
        result.background.sort_unstable();

        Some(result)
    }

    pub(super) fn background_ids(&self) -> Option<&[u32]> {
        (self.strategy == Strategy::Hybrid).then_some(&self.background)
    }

    fn ids(&self, pool: Pool) -> &[u32] {
        match pool {
            Pool::Game => &self.game,
            Pool::Background => &self.background,
        }
    }
}

#[derive(Default)]
pub(super) struct Bindings {
    pub(super) ready: bool,
    pub(super) applied: usize,
    pub(super) restored: usize,
    pub(super) skipped: usize,
    pub(super) failed: usize,
    // Keep skipped threads too: don't keep fighting a user or mod's placement.
    active: HashMap<u32, (u64, Pool, bool)>,
}

impl Bindings {
    pub(super) fn reap(&mut self, live: &HashSet<u32>) {
        self.active.retain(|tid, _| live.contains(tid));
    }

    #[cfg(windows)]
    pub(super) fn tracks(&self, tid: u32) -> bool {
        self.active.contains_key(&tid)
    }

    pub(super) fn visit(
        &mut self,
        plan: &Placement,
        tid: u32,
        born: u64,
        role: Option<Role>,
        update: impl FnOnce(Option<&[u32]>, Option<&[u32]>) -> io::Result<bool>,
    ) {
        if !self.ready {
            return;
        }

        let target = match role {
            Some(Role::Render | Role::Server) => Some(Pool::Game),
            // A second CCD isn't a lower performance class. Leave non-game
            // threads to the OS on homogeneous multi-cache systems.
            Some(Role::Compiler | Role::Io) if plan.background_ids().is_some() => {
                Some(Pool::Background)
            }
            // Chunk builders can use both pools. Never bind GC or VM threads.
            _ => None,
        };
        let previous = self
            .active
            .get(&tid)
            .copied()
            .filter(|(start, _, _)| *start == born);

        if previous.map(|(_, pool, _)| pool) == target {
            return;
        }

        let old = previous.and_then(|(_, pool, owned)| owned.then_some(pool));

        // When a thread is renamed, only undo a mask we actually set.
        let owned = if old.is_none() && target.is_none() {
            false
        } else {
            match update(old.map(|p| plan.ids(p)), target.map(|p| plan.ids(p))) {
                Ok(true) => {
                    if target.is_some() {
                        self.applied += 1;
                    } else {
                        self.restored += 1;
                    }

                    true
                }
                Ok(false) => {
                    self.skipped += 1;
                    false
                }
                Err(_) => {
                    self.failed += 1;
                    false
                }
            }
        };

        if let Some(pool) = target {
            self.active.insert(tid, (born, pool, owned));
        } else {
            self.active.remove(&tid);
        }
    }
}
