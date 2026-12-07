pub fn hunk_start(header: &str) -> (usize, usize) {
    let mut ranges = header.split_whitespace();
    let mut next = || {
        ranges
            .next()
            .and_then(|range| range.get(1..)?.split(',').next()?.parse().ok())
            .unwrap_or(1)
    };
    (next(), next())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Removed,
    Added,
    Hunk,
    Padding,
}

#[derive(PartialEq, Eq)]
pub struct DiffLine {
    pub number: Option<usize>,
    pub text: String,
    pub kind: LineKind,
}

impl DiffLine {
    fn new(number: Option<usize>, text: &str, kind: LineKind) -> Self {
        Self {
            number,
            text: text.into(),
            kind,
        }
    }
}

#[derive(Default, PartialEq, Eq)]
pub struct SplitDiff {
    pub rows: Vec<[DiffLine; 2]>,
    pub widths: [usize; 2],
}

impl SplitDiff {
    pub fn parse(patch: &str) -> Self {
        let mut rows = Vec::new();
        let mut removed = Vec::new();
        let mut added = Vec::new();
        let mut old = 1;
        let mut new = 1;
        let mut in_hunk = false;
        let mut saw_header = false;
        let flush = |rows: &mut Vec<[DiffLine; 2]>,
                     removed: &mut Vec<DiffLine>,
                     added: &mut Vec<DiffLine>| {
            let count = removed.len().max(added.len());
            let mut left = removed.drain(..);
            let mut right = added.drain(..);
            for _ in 0..count {
                rows.push([
                    left.next()
                        .unwrap_or_else(|| DiffLine::new(None, "", LineKind::Padding)),
                    right
                        .next()
                        .unwrap_or_else(|| DiffLine::new(None, "", LineKind::Padding)),
                ]);
            }
        };
        let mut lines = patch.lines();
        if patch.starts_with("+++ ") {
            lines.next();
            in_hunk = true;
        }
        for line in lines {
            if let Some(header) = line.strip_prefix("@@ ") {
                flush(&mut rows, &mut removed, &mut added);
                (old, new) = hunk_start(header);
                rows.push([
                    DiffLine::new(None, line, LineKind::Hunk),
                    DiffLine::new(None, line, LineKind::Hunk),
                ]);
                in_hunk = true;
            }
            else if !in_hunk
                && (line.starts_with("+++ ")
                    || line.starts_with("--- ")
                    || line.starts_with("diff --git ")
                    || line.starts_with("index ")
                    || line.starts_with("Index: ")
                    || line.starts_with("===="))
            {
                saw_header = true;
            }
            else if (in_hunk || saw_header) && line.starts_with('+') {
                in_hunk = true;
                added.push(DiffLine::new(Some(new), &line[1..], LineKind::Added));
                new += 1;
            }
            else if in_hunk && line.starts_with('-') {
                if !added.is_empty() {
                    flush(&mut rows, &mut removed, &mut added);
                }
                removed.push(DiffLine::new(Some(old), &line[1..], LineKind::Removed));
                old += 1;
            }
            else {
                flush(&mut rows, &mut removed, &mut added);
                if let Some(context) = line.strip_prefix(' ').filter(|_| in_hunk) {
                    rows.push([
                        DiffLine::new(Some(old), context, LineKind::Context),
                        DiffLine::new(Some(new), context, LineKind::Context),
                    ]);
                    old += 1;
                    new += 1;
                }
                else {
                    rows.push([
                        DiffLine::new(None, line, LineKind::Hunk),
                        DiffLine::new(None, line, LineKind::Hunk),
                    ]);
                }
            }
        }
        flush(&mut rows, &mut removed, &mut added);
        if rows.is_empty() {
            rows.push([
                DiffLine::new(None, "", LineKind::Padding),
                DiffLine::new(None, "Empty file.", LineKind::Hunk),
            ]);
        }
        let mut widths = [0; 2];
        for pair in &rows {
            for (side, line) in pair.iter().enumerate() {
                widths[side] = widths[side].max(
                    line.text
                        .chars()
                        .map(|character| {
                            if character == '\t' {
                                4
                            }
                            else {
                                1
                            }
                        })
                        .sum(),
                );
            }
        }
        Self { rows, widths }
    }
}
