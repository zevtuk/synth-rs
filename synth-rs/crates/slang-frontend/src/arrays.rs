//! Normalize fixed data arrays, retaining indexed clocked storage for M7.
use super::*;
use std::collections::HashSet;

fn memory_targets(n: &Node, names: &mut HashSet<String>) {
    if n.tag == "nba" {
        let mut target = &n.children[0];
        while matches!(target.tag.as_str(), "index" | "range" | "field") {
            let parent = &target.children[0];
            if parent.tag == "ref" && parent.unpacked == 1 {
                names.insert(parent.text.clone());
            }
            target = parent;
        }
    }
    for child in &n.children {
        memory_targets(child, names);
    }
}

impl Import {
    pub(super) fn normalize_arrays(&mut self, root: &mut Node) -> Result<()> {
        let mut memories = HashSet::new();
        memory_targets(root, &mut memories);
        // Preserve the narrow M7 wrapper and its mandatory independent miter.
        // Other fixed stores use the ordered packed-register path.
        let processes: Vec<_> = root
            .children
            .iter()
            .filter(|n| n.tag == "process")
            .collect();
        let mut body = Vec::new();
        for p in processes {
            let mut stmt = p.children.last().unwrap();
            while stmt.tag == "block" && stmt.children.len() == 1 {
                stmt = &stmt.children[0];
            }
            if stmt.tag == "block" {
                body.extend(stmt.children.iter())
            } else {
                body.push(stmt)
            }
        }
        let m7 = memories.len() == 1
            && body.len() == 2
            && !root
                .children
                .iter()
                .any(|n| matches!(n.tag.as_str(), "assign" | "instance"))
            && body.iter().any(|n| {
                n.tag == "if"
                    && n.children.len() == 2
                    && n.children[1].tag == "nba"
                    && n.children[1].children[0].tag == "index"
                    && n.children[1].children[0].children[0].unpacked == 1
            })
            && body.iter().any(|n| {
                n.tag == "nba"
                    && n.children[1].tag == "index"
                    && n.children[1].children[0].unpacked == 1
            });
        if !m7 {
            fn check(import: &mut Import, n: &Node, names: &HashSet<String>) -> Result<()> {
                if n.tag == "var" && names.contains(&n.text) {
                    let (l, r) = n.ranges[0];
                    if (u64::from(l.abs_diff(r)) + 1) * u64::from(n.width) > 4096 {
                        let mut err = import.unsupported(n);
                        err.code = "E_LIMIT";
                        err.message = "register memory exceeds 4096 bits".into();
                        return Err(err);
                    }
                }
                for item in &n.children {
                    check(import, item, names)?
                }
                Ok(())
            }
            check(self, root, &memories)?;
            memories.clear();
        }
        self.flatten(root, &memories)
    }

    fn flatten(&mut self, n: &mut Node, memories: &HashSet<String>) -> Result<()> {
        for child in &mut n.children {
            self.flatten(child, memories)?;
        }
        if n.unpacked == 0 {
            return Ok(());
        }
        if n.unpacked == 1 && matches!(n.tag.as_str(), "var" | "ref") && memories.contains(&n.text)
        {
            return Ok(());
        }
        // A fixed array's leftmost element is the most significant group.
        // Preserve the original ranges for subsequent selects. A full array
        // is unsigned storage; the final select restores the element sign.
        if n.ranges.len() == n.unpacked && n.width > 1 {
            n.ranges.push((n.width as i32 - 1, 0));
        }
        for &(l, r) in &n.ranges[..n.unpacked] {
            let count = u64::from(l.abs_diff(r)) + 1;
            let width = count * u64::from(n.width);
            if width > u64::from(MAX_WIDTH) {
                let mut e = self.unsupported(n);
                e.code = "E_LIMIT";
                e.message = format!("fixed array exceeds {MAX_WIDTH} bits");
                return Err(e);
            }
            n.width = width as u32;
        }
        n.unpacked = 0;
        n.signed = false;
        Ok(())
    }
}
