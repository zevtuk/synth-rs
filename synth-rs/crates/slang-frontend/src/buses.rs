//! Collapse connected nets into a directed readback and a tree of contributions.
use super::*;
use std::collections::BTreeMap;

fn is_net(node: &Node) -> bool {
    matches!(node.tag.as_str(), "net" | "wand" | "wor")
}

fn leaf(node: &Node, tag: &str) -> Node {
    Node {
        tag: tag.into(),
        children: vec![],
        ..node.clone()
    }
}

struct Bus {
    decl: Node,
    actual: Option<Node>,
    drives: Vec<Node>,
}

impl Import {
    pub(super) fn buses(
        &mut self,
        module: &mut Node,
        parent: &BTreeMap<String, Node>,
    ) -> Result<()> {
        let nets: BTreeMap<_, _> = module
            .children
            .iter()
            .filter(|n| is_net(n))
            .map(|n| (n.text.clone(), leaf(n, &n.tag)))
            .collect();
        let inputs: HashSet<_> = module
            .children
            .iter()
            .filter(|n| n.tag == "in")
            .map(|n| n.text.clone())
            .collect();
        let mut buses = BTreeMap::new();
        for decl in nets.values().filter(|d| d.tag != "net") {
            buses.insert(
                decl.text.clone(),
                Bus {
                    decl: decl.clone(),
                    actual: None,
                    drives: vec![],
                },
            );
        }
        for item in &mut module.children {
            match item.tag.as_str() {
                "instance" => {
                    // A plain wire touched by an inout must also have exactly one driver.
                    for p in item.children.iter().filter(|p| p.tag == "inout") {
                        let actual = &p.children[0];
                        let d = nets
                            .get(&actual.text)
                            .ok_or_else(|| self.unsupported(actual))?;
                        buses.entry(d.text.clone()).or_insert_with(|| Bus {
                            decl: d.clone(),
                            actual: None,
                            drives: vec![],
                        });
                    }
                    self.buses(item, &nets)?;
                }
                "inout" => {
                    let actual = &item.children[0];
                    let d = nets.get(&item.text).ok_or_else(|| self.unsupported(item))?;
                    let owner = parent
                        .get(&actual.text)
                        .ok_or_else(|| self.unsupported(actual))?;
                    if actual.tag != "ref"
                        || d.tag != owner.tag
                        || d.width != owner.width
                        || d.unpacked != 0
                        || owner.unpacked != 0
                    {
                        return Err(self.unsupported(item));
                    }
                    buses.insert(
                        d.text.clone(),
                        Bus {
                            decl: d.clone(),
                            actual: Some(actual.clone()),
                            drives: vec![],
                        },
                    );
                    item.tag = "in".into();
                }
                _ => {}
            }
        }
        if buses.is_empty() {
            return Ok(());
        }
        let mut extra = Vec::new();
        for item in &mut module.children {
            if is_net(item) {
                let Some(bus) = buses.get_mut(&item.text) else {
                    continue;
                };
                if item.unpacked != 0 {
                    return Err(self.unsupported(item));
                }
                item.tag = "net".into();
                bus.drives.append(&mut item.children);
                continue;
            }
            // Preserve assignment sizing by redirecting whole-net writes to
            // distinct single-driver nets of the original declared type.
            let mut redirect = |target: &mut Node| -> Result<()> {
                if target.tag != "ref" {
                    if touches(target, &buses) {
                        return Err(self.unsupported(target));
                    }
                    return Ok(());
                }
                if let Some(bus) = buses.get_mut(&target.text) {
                    if self.expansions >= 16_384 {
                        let mut err = self.unsupported(target);
                        err.code = "E_LIMIT";
                        err.message = "bus driver expansion limit".into();
                        return Err(err);
                    }
                    self.expansions += 1;
                    let mut wire = leaf(&bus.decl, "net");
                    wire.text = format!("{}$driver${}", wire.text, bus.drives.len());
                    target.text = wire.text.clone();
                    bus.drives.push(leaf(&wire, "ref"));
                    extra.push(wire);
                }
                Ok(())
            };
            match item.tag.as_str() {
                "instance" => {
                    for p in &mut item.children {
                        if p.tag == "out" {
                            redirect(&mut p.children[0])?
                        }
                    }
                }
                "gate" | "assign" => redirect(&mut item.children[0])?,
                _ => {}
            }
        }
        for (_, bus) in buses {
            let d = &bus.decl;
            if bus.drives.is_empty() {
                if bus.actual.is_some() || inputs.contains(&d.text) {
                    continue;
                }
                let mut err = self.unsupported(d);
                err.message = "floating bus has no binary driver".into();
                return Err(err);
            }
            if inputs.contains(&d.text) || (d.tag == "net" && bus.drives.len() != 1) {
                let mut err = self.unsupported(d);
                err.code = "E_MULTIDRIVER";
                err.message = format!("conflicting drivers on {}", d.text);
                return Err(err);
            }
            let mut target = leaf(d, "ref");
            if let Some(actual) = bus.actual {
                target.text.push_str("$drive");
                let mut port = leaf(&target, "out");
                port.children.push(actual);
                extra.extend([leaf(&target, "net"), port]);
            }
            let mut assign = leaf(d, "assign");
            assign.children = vec![target, resolve(d, bus.drives)];
            extra.push(assign);
        }
        module.children.extend(extra);
        Ok(())
    }
}

fn touches(n: &Node, buses: &BTreeMap<String, Bus>) -> bool {
    (n.tag == "ref" && buses.contains_key(&n.text)) || n.children.iter().any(|c| touches(c, buses))
}

fn resolve(d: &Node, mut drives: Vec<Node>) -> Node {
    if drives.len() == 1 {
        return drives.pop().unwrap();
    }
    let right = drives.split_off(drives.len() / 2);
    let mut op = leaf(d, "binary");
    op.text = if d.tag == "wand" {
        "BinaryAnd"
    } else {
        "BinaryOr"
    }
    .into();
    op.children = vec![resolve(d, drives), resolve(d, right)];
    op
}
