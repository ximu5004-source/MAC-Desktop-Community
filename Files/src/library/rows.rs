//! Jump between matching rows and resolve only their nearest parent headers.
//! Search always verifies the complete query and live metadata afterwards.
pub(super) struct Rows<'a> {
    rest: &'a str,
    parent: &'a str,
    literal: &'a str,
}
impl<'a> Rows<'a> {
    pub fn new(rest: &'a str, literal: &'a str) -> Self {
        Self {
            rest,
            parent: "",
            literal,
        }
    }
    fn set_parent(&mut self, line: &'a str) {
        self.parent = line
            .strip_prefix('\t')
            .and_then(|p| p.split('\t').next())
            .unwrap_or("");
    }
}
impl<'a> Iterator for Rows<'a> {
    type Item = (&'a str, &'a str, &'a str);
    fn next(&mut self) -> Option<Self::Item> {
        while !self.rest.is_empty() {
            let start = if self.literal.is_empty() {
                0
            } else {
                let hit = self.rest.find(self.literal)?;
                let skipped = &self.rest[..hit];
                skipped.rfind('\n').map_or(0, |i| i + 1)
            };
            if start > 0 {
                let skipped = &self.rest[..start];
                let header = skipped
                    .rfind("\n\t")
                    .map(|i| i + 1)
                    .or_else(|| skipped.starts_with('\t').then_some(0));
                if let Some(index) = header {
                    self.set_parent(skipped[index..].split('\n').next().unwrap_or(""));
                }
            }
            let text = &self.rest[start..];
            let (line, rest) = text.split_once('\n').unwrap_or((text, ""));
            self.rest = rest;
            if line.starts_with('\t') {
                self.set_parent(line);
            } else if !self.parent.is_empty()
                && let Some((name, folded)) = line.split_once('\t')
            {
                return Some((
                    self.parent,
                    name,
                    if folded.is_empty() { name } else { folded },
                ));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefilter_and_full_scan_agree_across_sections() {
        let mut lines = String::from("ignored\t\n");
        for i in 0..100 {
            lines.push_str(&format!("\tD:\\文件{i}\t{n}\n", n = i + 3));
            for j in 0..i % 9 {
                lines.push_str(&format!("AbC{i}-{j}😀.txt\tabc{i}-{j}😀.txt\n"));
            }
            lines.push_str("文件\t\n");
        }
        lines.push_str("\tC:\\empty\n\tC:\\end\nend\t");
        for needle in [
            "0",
            "ab",
            "9-2",
            "txt",
            "abc",
            "文件",
            "😀",
            "end",
            "unavailable",
        ] {
            let hits = |n| {
                Rows::new(&lines, n)
                    .filter(|(_, _, f)| f.contains(needle))
                    .collect::<Vec<_>>()
            };
            assert_eq!(hits(""), hits(needle));
        }
        assert_eq!(Rows::new(&lines, "9-2").next().unwrap().0, "D:\\文件39");
    }
}
