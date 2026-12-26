//! Technology-mapped connectivity (IR_SPEC §7.2). Library-aware validation
//! lives in techlib so the IR remains independent of the Liberty reader.
use crate::{Bit, BitId, BitPort, SourceSpan, IR_VERSION};
use std::collections::BTreeMap;

pub const MAPPED_KIND: &str = "mapped_netlist";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InstanceId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    pub id: InstanceId,
    pub cell: String,
    /// Every logic pin, including each output. Supplies are implicit.
    pub pins: BTreeMap<String, BitId>,
    pub span: Option<SourceSpan>,
    pub origin: Option<SourceSpan>,
}

pub type MappedPort = BitPort;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MappedModule {
    pub name: String,
    pub ports: Vec<MappedPort>,
    pub bits: Vec<Bit>,
    pub instances: Vec<Instance>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedNetlist {
    pub ir_version: String,
    pub kind: String,
    pub library: String,
    pub module: MappedModule,
}

impl Default for MappedNetlist {
    fn default() -> Self {
        Self {
            ir_version: IR_VERSION.into(),
            kind: MAPPED_KIND.into(),
            library: String::new(),
            module: MappedModule::default(),
        }
    }
}
