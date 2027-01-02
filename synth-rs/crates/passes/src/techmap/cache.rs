//! Persistent hints for the reverse cover search only. Every hit resolves
//! into this invocation's candidate objects and goes through normal proofs.
use super::{
    cover::{self, Choices, Gate},
    TimingGoal,
};
use crate::equiv::sat::Limits;
use ir::{Aig, IrError, Literal, NodeId};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
use techlib::{TechLibrary, TimingConstraints};

pub struct CoverCache {
    dir: PathBuf,
    context: Sha256,
}

impl CoverCache {
    pub fn new(dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let mut exe = File::open(std::env::current_exe()?)?;
        let mut tool = Sha256::new();
        io::copy(&mut exe, &mut tool)?;
        let context = Sha256::new()
            .chain_update(b"synth-rs/cover/v1")
            .chain_update(tool.finalize());
        Ok(Self { dir, context })
    }

    /// Fingerprint the actual buffers consumed, in command order.
    pub fn observe(&mut self, kind: &str, bytes: &[u8]) {
        for data in [kind.as_bytes(), bytes] {
            self.context.update((data.len() as u64).to_le_bytes());
            self.context.update(data);
        }
    }

    pub(super) fn entry(
        &self,
        g: &Aig,
        lib: &TechLibrary,
        k: usize,
        limits: Limits,
        goal: Option<(&TimingConstraints, TimingGoal)>,
    ) -> Entry {
        // These owned models contain ordered vectors and BTreeMaps. Debug
        // formatting is scoped to the exact executable, never a portable ABI.
        let mut hash = self.context.clone();
        write!(hash, "{k}:{limits:?}:{goal:?}:{lib:?}:{g:?}").unwrap();
        let digest = hash.finalize();
        Entry {
            file: self.dir.join(format!("{digest:x}.cover")),
            key: digest.into(),
        }
    }
}

pub(super) struct Entry {
    file: PathBuf,
    key: [u8; 32],
}

pub(super) struct Pending<'a>(&'a Entry, Vec<u8>);

impl Pending<'_> {
    pub(super) fn publish(self) {
        if self.0.store(&self.1).is_err() {
            drop(ir::trace::enter("cover.cache.write_failed", self.1.len()));
        }
    }
}

const RECORD: usize = 9;
type Plan<'s, 'a> = (Vec<&'s Gate<'a>>, bool);

impl Entry {
    fn read(&self, nodes: usize) -> Option<Vec<u8>> {
        let limit = nodes.checked_mul(2 * RECORD)?.checked_add(33)?;
        if !self.file.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let file = File::open(&self.file).ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        let mut data = vec![];
        file.take(limit as u64 + 1).read_to_end(&mut data).ok()?;
        if data.len() < 33 || data.len() > limit {
            return None;
        }
        let n = data.len() - 32;
        let expected = Sha256::new()
            .chain_update(self.key)
            .chain_update(&data[..n])
            .finalize();
        if expected[..] != data[n..] {
            return None;
        }
        data.truncate(n);
        Some(data)
    }

    fn store(&self, bytes: &[u8]) -> io::Result<()> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let tmp = self.file.with_extension(format!(
            "{}.{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut f = File::create_new(&tmp)?;
        let result = (|| {
            f.write_all(bytes)?;
            f.write_all(
                &Sha256::new()
                    .chain_update(self.key)
                    .chain_update(bytes)
                    .finalize(),
            )?;
            drop(f);
            fs::rename(&tmp, &self.file)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}

fn encode(choices: &Choices, gates: &[&Gate], pruned: bool) -> Option<Vec<u8>> {
    let mut bytes = vec![u8::from(pruned)];
    for gate in gates {
        let index = choices
            .get(&gate.target)?
            .iter()
            .position(|c| std::ptr::eq(c, *gate))?;
        bytes.extend(gate.target.node.0.to_le_bytes());
        bytes.push(u8::from(gate.target.neg));
        bytes.extend(u32::try_from(index).ok()?.to_le_bytes());
    }
    Some(bytes)
}

fn decode<'s, 'a>(data: &[u8], g: &Aig, choices: &'s Choices<'a>) -> Option<Plan<'s, 'a>> {
    let (&pruned, rest) = data.split_first()?;
    let (records, remainder) = rest.as_chunks::<RECORD>();
    if pruned > 1 || !remainder.is_empty() {
        return None;
    }
    let mut ready: BTreeSet<_> = g.inputs.iter().map(|i| Literal::positive(i.node)).collect();
    let mut gates = Vec::new();
    for record in records {
        let node = NodeId(u32::from_le_bytes(record[..4].try_into().ok()?));
        let target = Literal {
            node,
            neg: match record[4] {
                0 => false,
                1 => true,
                _ => return None,
            },
        };
        let index = u32::from_le_bytes(record[5..].try_into().ok()?) as usize;
        let gate = choices.get(&target)?.get(index)?;
        if !gate.inputs.iter().all(|l| ready.contains(l)) || !ready.insert(target) {
            return None;
        }
        gates.push(gate);
    }
    if !g.roots().all(|l| ready.contains(&l)) {
        return None;
    }
    // The selected cover must contain only gates demanded by the roots.
    let mut live: BTreeSet<_> = g.roots().collect();
    for gate in gates.iter().rev() {
        if !live.remove(&gate.target) {
            return None;
        }
        live.extend(gate.inputs.iter().copied());
    }
    Some((gates, pruned != 0))
}

pub(super) fn select<'c, 's, 'a>(
    entry: Option<&'c Entry>,
    g: &Aig,
    choices: &'s Choices<'a>,
    cost: &BTreeMap<Literal, f64>,
    k: usize,
) -> Result<(Plan<'s, 'a>, Option<Pending<'c>>), IrError> {
    let Some(entry) = entry else {
        return Ok((cover::select(g, choices, cost, k)?, None));
    };
    if let Some(plan) = entry
        .read(g.node_count())
        .and_then(|data| decode(&data, g, choices))
    {
        drop(ir::trace::enter("cover.cache.hit", plan.0.len()));
        return Ok((plan, None));
    }
    drop(ir::trace::enter("cover.cache.miss", g.node_count()));
    let plan = cover::select(g, choices, cost, k)?;
    let pending = encode(choices, &plan.0, plan.1).map(|bytes| Pending(entry, bytes));
    Ok((plan, pending))
}
