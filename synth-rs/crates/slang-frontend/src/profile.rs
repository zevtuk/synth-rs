//! Bounded data images and two-state wildcard expressions.
use super::*;

impl Import {
    pub(super) fn images(&mut self, n: &mut Node, files: &[(String, Vec<u8>)]) -> Result<()> {
        use std::path::Path;
        for item in &mut n.children {
            if item.tag == "instance" {
                self.images(item, files)?;
            }
            if item.tag != "rom" {
                continue;
            }
            let mut fail = || {
                let mut e = self.unsupported(item);
                e.code = "E_MEMORY";
                e.message = "expected a complete source-relative hex ROM image".into();
                e
            };
            let dst = &item.children[0];
            if dst.tag != "ref"
                || dst.unpacked != 1
                || dst.width > 64
                || !item.text.ends_with(".hex")
                || !item
                    .text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
            {
                return Err(fail());
            }
            let (l, r) = dst.ranges[0];
            let rows = l.abs_diff(r) as u64 + 1;
            if l != 0 || r < 0 || rows * u64::from(dst.width) > 4096 {
                return Err(fail());
            }
            let path = Path::new(&files[item.file].0).with_file_name(&item.text);
            let info = path.symlink_metadata().map_err(|_| fail())?;
            if !info.is_file() || info.len() > 65536 {
                return Err(fail());
            }
            let data = std::fs::read_to_string(path).map_err(|_| fail())?;
            let mut text = String::new();
            for token in data.split_whitespace() {
                if !token.bytes().all(|c| c.is_ascii_hexdigit()) {
                    return Err(fail());
                }
                let word = u64::from_str_radix(token, 16).map_err(|_| fail())?;
                if word.checked_shr(dst.width).unwrap_or(0) != 0 {
                    return Err(fail());
                }
                text.push_str(&format!("{word:0width$b}", width = dst.width as usize));
            }
            if text.len() != rows as usize * dst.width as usize {
                return Err(fail());
            }
            let mut bits = dst.clone();
            bits.tag = "bits".into();
            bits.text = text;
            item.tag = "assign".into();
            item.children.push(bits);
        }
        Ok(())
    }

    pub(super) fn masked_labels(
        &mut self,
        n: &Node,
        ty: TypeId,
        out: &mut Vec<ExprId>,
    ) -> Result<()> {
        let count = n.text.matches('?').count();
        if count > 14
            || self.expansions + (1 << count) > 16384
            || (1usize << count) * n.text.len() > 1048576
        {
            let mut e = self.unsupported(n);
            e.code = "E_LIMIT";
            return Err(e);
        }
        self.expansions += 1 << count;
        let span = self.span(n)?;
        for mut index in 0usize..1 << count {
            let bits = n
                .text
                .chars()
                .map(|b| {
                    if b == '?' {
                        let v = if index & 1 == 1 { '1' } else { '0' };
                        index >>= 1;
                        v
                    } else {
                        b
                    }
                })
                .collect::<String>();
            let c = self.d.add_constant(ty, &bits, span)?;
            out.push(self.d.add_expr(ty, ExprKind::Bits(c), span)?);
        }
        Ok(())
    }

    pub(super) fn wildcard(&mut self, n: &Node, s: SpanId) -> Result<ExprKind> {
        let lhs = self.expr(&n.children[0])?;
        let op = if n.text == "WildcardEquality" {
            CompareOp::Eq
        } else {
            CompareOp::Ne
        };
        self.pattern_compare(lhs, &n.children[1], op, s)
    }

    pub(super) fn pattern_compare(
        &mut self,
        mut lhs: ExprId,
        rhs: &Node,
        op: CompareOp,
        s: SpanId,
    ) -> Result<ExprKind> {
        let ty = self.d.expr(lhs)?.ty;
        let b = if rhs.tag == "mask" {
            let mask = rhs
                .text
                .chars()
                .map(|c| if c == '?' { '0' } else { '1' })
                .collect::<String>();
            let c = self.d.add_constant(ty, &mask, s)?;
            let m = self.d.add_expr(ty, ExprKind::Bits(c), s)?;
            lhs = self
                .d
                .add_expr(ty, ExprKind::Binary(BinaryOp::And, lhs, m), s)?;
            let bits = self.d.add_constant(ty, &rhs.text.replace('?', "0"), s)?;
            self.d.add_expr(ty, ExprKind::Bits(bits), s)?
        } else {
            self.expr(rhs)?
        };
        Ok(ExprKind::Compare(op, lhs, b))
    }
}

// A rejected marker can belong to a branch skipped by slang. Consult the
// preprocessor lazily and reuse its ranges for the remaining direct buffers.
pub(super) fn guarded_sources(
    sources: &[(&str, &str)],
    options: &Options<'_>,
) -> Result<Vec<String>> {
    let mut skipped = None;
    let mut clean = Vec::with_capacity(sources.len());
    for (i, &(path, src)) in sources.iter().enumerate() {
        let check = |ranges| guards(path, src, options.settled, ranges);
        let masked = match &skipped {
            None => match check(&slang_sys::SourceRanges::default()) {
                Ok(text) => text,
                Err(error) => {
                    let ranges = slang_sys::source_ranges(sources, options).map_err(|_| error)?;
                    let text = check(&ranges[i])?;
                    skipped = Some(ranges);
                    text
                }
            },
            Some(ranges) => check(&ranges[i])?,
        };
        clean.push(masked);
    }
    Ok(clean)
}

// Admit only complete, independently parsed diagnostics. No text from
// macro definitions, partial statements or uncovered tokens can disappear.
fn assertion_guard(
    src: &str,
    start: usize,
    ranges: &slang_sys::SourceRanges,
) -> Option<(usize, String)> {
    let mut end = start;
    let mut wrapper = false;
    let mut finished = false;
    let mut body = String::new();
    let mut covered = start;
    let mut count = 0;
    let mut inactive = false;
    for line in src[start..].split_inclusive('\n') {
        let pos = end;
        end += line.len();
        let text = line.trim();
        if text == "// pragma translate_on" {
            return ((count > 0 || inactive) && covered <= pos && !wrapper).then_some((pos, body));
        }
        if text.contains("translate_")
            || text.contains("full_case")
            || text.contains("parallel_case")
            || line.contains("/*")
            || line.contains("*/")
            || line.contains('\\')
        {
            return None;
        }
        if text == "`ifndef VERILATOR" && !wrapper && count == 0 && !finished {
            wrapper = true;
        } else if text == "`endif" && wrapper && covered <= pos {
            finished = true;
            wrapper = false;
        } else if line.contains('`') || finished && !text.is_empty() {
            return None;
        } else if wrapper
            && ranges
                .skipped
                .get(ranges.skipped.partition_point(|r| r.end <= pos))
                .is_some_and(|r| r.start <= pos && end <= r.end)
        {
            inactive = true;
        } else if !text.is_empty() && !text.starts_with("//") {
            let first = pos + line.len() - line.trim_start().len();
            if covered <= first {
                let next = ranges.diagnostics.partition_point(|(r, _)| r.start < first);
                let (range, statement) = ranges.diagnostics.get(next)?;
                if range.start != first {
                    return None;
                }
                covered = range.end;
                count += 1;
                // Preserve control flow when the guard is the body of an if.
                if *statement {
                    body.push(';');
                }
            }
            if covered < end && !src[covered..end].trim().is_empty() {
                return None;
            }
        }
        let written = body.len() - (pos - start);
        body.extend(
            line.bytes()
                .skip(written)
                .map(|b| if b == b'\n' { '\n' } else { ' ' }),
        );
    }
    None
}

// Keep byte offsets. The older display-only guards stay independent of the
// ordinary two-state assertion profile.
fn guards(
    path: &str,
    src: &str,
    settled: bool,
    ranges: &slang_sys::SourceRanges,
) -> Result<String> {
    let skipped = &ranges.skipped;
    let mut masked = String::with_capacity(src.len());
    let mut lines = src.split_inclusive('\n').enumerate();
    let mut close = None;
    while let Some((i, line)) = lines.next() {
        let start = masked.len();
        let index = skipped.partition_point(|r| r.end <= start);
        if skipped
            .get(index)
            .is_some_and(|r| r.start <= start && start + line.len() <= r.end)
        {
            masked.push_str(line);
            continue;
        }
        let text = line.trim();
        let error = || IrError {
            code: "E_UNSUPPORTED",
            layer: "slang",
            message: "unsupported synthesis directive or guarded hardware".into(),
            notes: vec![],
            span: Some(SourceSpan {
                file: path.into(),
                start: masked.len() as u64,
                end: (masked.len() + line.len()) as u64,
                line: i as u32 + 1,
                column: 1,
            }),
        };
        match text {
            "// synthesis translate_off" if close.is_none() => {
                close = Some("// synthesis translate_on")
            }
            "// synopsys translate_off" if settled && close.is_none() => {
                close = Some("// synopsys translate_on")
            }
            "// pragma translate_off" if !settled && close.is_none() => {
                let (end, body) =
                    assertion_guard(src, start + line.len(), ranges).ok_or_else(error)?;
                masked.push_str(line);
                masked.push_str(&body);
                for (_, next) in lines.by_ref() {
                    if next.trim() == "// pragma translate_on" {
                        debug_assert_eq!(masked.len(), end);
                        masked.push_str(next);
                        break;
                    }
                }
                continue;
            }
            "// pragma translate_off" if settled && close.is_none() => {
                close = Some("// pragma translate_on")
            }
            _ if close == Some(text) => close = None,
            _ if close.is_some() => {
                let msg = text
                    .strip_prefix("initial $display(\"")
                    .and_then(|x| x.strip_suffix("\");"));
                if masked.len() + line.len() == src.len()
                    || !text.is_empty()
                        && !msg.is_some_and(|x| {
                            x.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ')
                        })
                {
                    return Err(error());
                }
                masked.extend(line.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }));
                continue;
            }
            _ if text.contains("translate_off")
                || text.contains("translate_on")
                || text.contains("full_case")
                || text.contains("parallel_case") =>
            {
                return Err(error())
            }
            _ => {}
        }
        if close.is_some() && masked.len() + line.len() == src.len() {
            return Err(error());
        }
        masked.push_str(line);
    }
    Ok(masked)
}

impl Import {
    /// A true bit is proven irrelevant by a controlling constant in
    /// this expression. Never propagate that fact across other operators.
    pub(super) fn observe(&mut self, n: &mut Node, hidden: &[bool]) -> Result<()> {
        match n.tag.as_str() {
            "four_state" => {
                if n.text
                    .bytes()
                    .enumerate()
                    .any(|(i, b)| b == b'?' && !hidden.get(i).copied().unwrap_or(false))
                {
                    let mut err = self.unsupported(n);
                    err.message = "observable X/Z bit in settled expression".into();
                    return Err(err);
                }
                n.tag = "bits".into();
                n.text = n.text.replace('?', "0");
            }
            "wand" | "wor" | "inout" | "process" | "unknown" => return Err(self.unsupported(n)),
            "binary" if matches!(n.text.as_str(), "BinaryAnd" | "BinaryOr") => {
                let width = n.width as usize;
                if width > 65536 || n.children.iter().any(|c| c.width != n.width) {
                    return Err(self.unsupported(n));
                }
                let control = if n.text == "BinaryAnd" { b'0' } else { b'1' };
                // Compute both masks before replacing any unknown digit.
                let mask = |other: &Node| {
                    (0..width)
                        .map(|i| {
                            hidden.get(i) == Some(&true)
                                || (matches!(other.tag.as_str(), "bits" | "four_state")
                                    && other.text.as_bytes().get(i) == Some(&control))
                        })
                        .collect::<Vec<_>>()
                };
                let left = mask(&n.children[1]);
                let right = mask(&n.children[0]);
                self.observe(&mut n.children[0], &left)?;
                self.observe(&mut n.children[1], &right)?;
            }
            _ => {
                for child in &mut n.children {
                    self.observe(child, &[])?;
                }
            }
        }
        Ok(())
    }
}
