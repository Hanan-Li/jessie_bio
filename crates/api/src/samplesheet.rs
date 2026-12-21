//! Proposing samples from scanned files (docs/design/samplesheets.md §5):
//! find each file's read number, pair R1 with R2, and name the sample.
//! A pure function, tested on real-world file names; the samplesheet
//! builder's grid starts from its answer and the scientist edits from
//! there.
//!
//! ```text
//! A_S1_L001_R1_001.fastq.gz  ┐
//! A_S1_L001_R2_001.fastq.gz  ┘→ sample "A", paired
//! ctrl_1.fq.gz, ctrl_2.fq.gz  → sample "ctrl", paired
//! B.fastq (no mate anywhere)  → single-end, if no file in the scan has one
//! ```

use std::collections::BTreeMap;

use uuid::Uuid;

/// A scanned file: its FileRecord id and its path on the agent's machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub file_id: Uuid,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    /// In name order. Each has one file (single-end) or two (R1, R2).
    pub samples: Vec<ProposedSample>,
    /// Files in no sample: a paired scan's files without a mate.
    pub left_out: Vec<Uuid>,
    /// For the scientist: why something was left out or renamed.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedSample {
    pub sample: String,
    pub files: Vec<Uuid>,
}

/// A file name taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Parsed {
    /// The folder the file is in: mates must share it.
    dir: String,
    /// The file name without its extension and read token:
    /// `A_S1_L001_R1_001.fastq.gz` → `A_S1_L001`.
    base: String,
    /// 1 or 2, if the name has a read token.
    read: Option<u8>,
}

pub fn propose(files: &[Found]) -> Proposal {
    let parsed: Vec<Parsed> = files.iter().map(|file| parse(&file.path)).collect();

    // Mates: files with the same folder and base, one with read 1 and one
    // with read 2. A `BTreeMap` keeps the groups in a stable order.
    let mut groups: BTreeMap<(&str, &str), [Vec<usize>; 2]> = BTreeMap::new();
    for (index, file) in parsed.iter().enumerate() {
        if let Some(read) = file.read {
            groups.entry((&file.dir, &file.base)).or_default()[usize::from(read - 1)].push(index);
        }
    }
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for [r1, r2] in groups.values() {
        // Exactly one of each; anything else (two R1s with the same name
        // in one folder can't happen, but an R1 alone can) isn't a pair.
        if let ([one], [two]) = (r1.as_slice(), r2.as_slice()) {
            pairs.push((*one, *two));
        }
    }

    let mut warnings = Vec::new();
    let mut left_out = Vec::new();
    // (name, lane, files)
    let mut named: Vec<(String, Option<String>, Vec<Uuid>)> = Vec::new();
    if pairs.is_empty() {
        // Single-end: every file is a sample of its own.
        for (index, file) in parsed.iter().enumerate() {
            let (name, lane) = sample_name(&file.base);
            named.push((name, lane, vec![files[index].file_id]));
        }
    } else {
        let mut paired = vec![false; files.len()];
        for (one, two) in pairs {
            paired[one] = true;
            paired[two] = true;
            let (name, lane) = sample_name(&parsed[one].base);
            named.push((name, lane, vec![files[one].file_id, files[two].file_id]));
        }
        for (index, file) in files.iter().enumerate() {
            if !paired[index] {
                warnings.push(format!(
                    "{} has no mate, so it was left out of the paired samples",
                    file_name(&file.path)
                ));
                left_out.push(file.file_id);
            }
        }
    }

    let samples = unique_names(named, &mut warnings);
    Proposal {
        samples,
        left_out,
        warnings,
    }
}

/// Give every sample a distinct name. A sample sequenced on several lanes
/// arrives as several pairs with the same name: each lane becomes a sample
/// (`A_L001`, `A_L002`) until merging lanes is a step (samplesheets.md
/// §5). Any other clash (the same name in two folders) gets a number.
fn unique_names(
    mut named: Vec<(String, Option<String>, Vec<Uuid>)>,
    warnings: &mut Vec<String>,
) -> Vec<ProposedSample> {
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for (name, _, _) in &named {
        *count.entry(name.clone()).or_default() += 1;
    }
    for (name, times) in &count {
        if *times > 1 {
            let lanes = named
                .iter()
                .filter(|(other, lane, _)| other == name && lane.is_some())
                .count();
            if lanes == *times {
                warnings.push(format!(
                    "sample {name} was sequenced on {times} lanes: each lane is a sample of \
                     its own until lanes can be merged"
                ));
            }
        }
    }
    for (name, lane, _) in &mut named {
        if count[name.as_str()] > 1
            && let Some(lane) = lane
        {
            *name = format!("{name}_{lane}");
        }
    }
    named.sort_by(|a, b| natural_cmp(&a.0, &b.0));

    // Anything still clashing gets `_2`, `_3`, …
    let mut samples: Vec<ProposedSample> = Vec::new();
    for (name, _, files) in named {
        let mut unique = name.clone();
        let mut next = 2;
        while samples.iter().any(|sample| sample.sample == unique) {
            unique = format!("{name}_{next}");
            next += 1;
        }
        if unique != name {
            warnings.push(format!(
                "two samples would be called {name}; one was renamed {unique}"
            ));
        }
        samples.push(ProposedSample {
            sample: unique,
            files,
        });
    }
    samples
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn parse(path: &str) -> Parsed {
    let (dir, name) = match path.rsplit_once('/') {
        Some((dir, name)) => (dir.to_string(), name),
        None => (String::new(), path),
    };
    let stem = strip_extension(name);
    match read_token(stem) {
        Some((base, read)) => Parsed {
            dir,
            base: base.to_string(),
            read: Some(read),
        },
        None => Parsed {
            dir,
            base: stem.to_string(),
            read: None,
        },
    }
}

/// `A_R1.fastq.gz` → `A_R1`. Case doesn't matter (`.FQ.GZ`).
fn strip_extension(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    let mut end = name.len();
    if lower[..end].ends_with(".gz") {
        end -= 3;
    }
    for ext in [".fastq", ".fq"] {
        if lower[..end].ends_with(ext) {
            end -= ext.len();
            break;
        }
    }
    &name[..end]
}

/// The read number at the end of a stem, and the stem without it. Tried
/// in order, most specific first:
///
/// - `_R1_001` (Illumina's bcl2fastq and BCL Convert: any 3-digit chunk)
/// - `_R1` or `.R1`
/// - `_1` or `.1`
fn read_token(stem: &str) -> Option<(&str, u8)> {
    let bytes = stem.as_bytes();
    let read = |byte: u8| match byte {
        b'1' => Some(1),
        b'2' => Some(2),
        _ => None,
    };
    let separator = |byte: u8| byte == b'_' || byte == b'.';
    let n = bytes.len();

    // `_R1_001`: 7 bytes.
    if n > 7
        && bytes[n - 7] == b'_'
        && bytes[n - 6].eq_ignore_ascii_case(&b'R')
        && bytes[n - 4] == b'_'
        && bytes[n - 3..].iter().all(u8::is_ascii_digit)
        && let Some(number) = read(bytes[n - 5])
    {
        return Some((&stem[..n - 7], number));
    }
    // `_R1`: 3 bytes.
    if n > 3
        && separator(bytes[n - 3])
        && bytes[n - 2].eq_ignore_ascii_case(&b'R')
        && let Some(number) = read(bytes[n - 1])
    {
        return Some((&stem[..n - 3], number));
    }
    // `_1`: 2 bytes.
    if n > 2
        && separator(bytes[n - 2])
        && let Some(number) = read(bytes[n - 1])
    {
        return Some((&stem[..n - 2], number));
    }
    None
}

/// The sample's name from a base: Illumina's lane (`_L001`) and sample
/// number (`_S1`) dropped, characters a sample name can't have
/// (datasets.rs: letters, digits, `_`, `-`, `.`) replaced with `_`.
/// Returns the lane separately, for telling lanes apart.
fn sample_name(base: &str) -> (String, Option<String>) {
    let mut name = base;
    let mut lane = None;
    if let Some(rest) = strip_numbered(name, "_L", Some(3)) {
        lane = Some(name[rest.len() + 1..].to_string());
        name = rest;
    }
    if let Some(rest) = strip_numbered(name, "_S", None) {
        name = rest;
    }
    let mut clean: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if !clean.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        clean.insert(0, 'S');
    }
    (clean, lane)
}

/// `name` without a trailing `<prefix><digits>`, if it has one (with
/// exactly `digits` digits when given) and something is left before it.
fn strip_numbered<'a>(name: &'a str, prefix: &str, digits: Option<usize>) -> Option<&'a str> {
    let trimmed = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let count = name.len() - trimmed.len();
    if count == 0 || digits.is_some_and(|wanted| wanted != count) {
        return None;
    }
    let rest = trimmed.strip_suffix(prefix)?;
    (!rest.is_empty()).then_some(rest)
}

/// "S2" before "S10": runs of digits compare as numbers.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        match (a.chars().next(), b.chars().next()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let a_digits = a.len() - a.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                let b_digits = b.len() - b.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                let (a_num, b_num) = (&a[..a_digits], &b[..b_digits]);
                // Without leading zeros, a longer number is larger.
                let (a_trim, b_trim) =
                    (a_num.trim_start_matches('0'), b_num.trim_start_matches('0'));
                let order = a_trim
                    .len()
                    .cmp(&b_trim.len())
                    .then_with(|| a_trim.cmp(b_trim))
                    .then_with(|| a_num.len().cmp(&b_num.len()));
                if order != std::cmp::Ordering::Equal {
                    return order;
                }
                a = &a[a_digits..];
                b = &b[b_digits..];
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                a = &a[x.len_utf8()..];
                b = &b[y.len_utf8()..];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(paths: &[&str]) -> Vec<Found> {
        paths
            .iter()
            .enumerate()
            .map(|(index, path)| Found {
                file_id: Uuid::from_u128(index as u128 + 1),
                path: path.to_string(),
            })
            .collect()
    }

    /// Sample names with their files' positions in the input (1-based ids).
    fn shape(proposal: &Proposal) -> Vec<(String, Vec<u128>)> {
        proposal
            .samples
            .iter()
            .map(|sample| {
                (
                    sample.sample.clone(),
                    sample.files.iter().map(|id| id.as_u128()).collect(),
                )
            })
            .collect()
    }

    fn s(name: &str, files: &[u128]) -> (String, Vec<u128>) {
        (name.to_string(), files.to_vec())
    }

    #[test]
    fn read_tokens() {
        let cases = [
            ("A_S1_L001_R1_001", Some(("A_S1_L001", 1))),
            ("A_S1_L001_R2_001", Some(("A_S1_L001", 2))),
            ("ctrl_R1", Some(("ctrl", 1))),
            ("ctrl.r2", Some(("ctrl", 2))),
            ("SRR123_1", Some(("SRR123", 1))),
            ("SRR123.2", Some(("SRR123", 2))),
            ("ggal_gut_1", Some(("ggal_gut", 1))),
            ("sample3", None),
            ("rep_3", None),
            ("R1", None),
            ("_1", None),
        ];
        for (stem, want) in cases {
            assert_eq!(read_token(stem), want, "{stem}");
        }
    }

    #[test]
    fn extensions() {
        assert_eq!(strip_extension("A_R1.fastq.gz"), "A_R1");
        assert_eq!(strip_extension("A_R1.FQ.GZ"), "A_R1");
        assert_eq!(strip_extension("A.fq"), "A");
        assert_eq!(strip_extension("A.fastq"), "A");
    }

    #[test]
    fn pairs_illumina_names_and_drops_sample_numbers() {
        let files = found(&[
            "/d/run/WT_rep1_S1_L001_R1_001.fastq.gz",
            "/d/run/KO_rep1_S2_L001_R2_001.fastq.gz",
            "/d/run/WT_rep1_S1_L001_R2_001.fastq.gz",
            "/d/run/KO_rep1_S2_L001_R1_001.fastq.gz",
        ]);
        let proposal = propose(&files);
        assert_eq!(
            shape(&proposal),
            [s("KO_rep1", &[4, 2]), s("WT_rep1", &[1, 3])]
        );
        assert!(proposal.warnings.is_empty(), "{:?}", proposal.warnings);
    }

    #[test]
    fn pairs_sra_and_nextflow_style_names_r1_first() {
        let proposal = propose(&found(&[
            "/d/ggal_gut_2.fq",
            "/d/ggal_gut_1.fq",
            "/d/SRR6357070_1.fastq.gz",
            "/d/SRR6357070_2.fastq.gz",
        ]));
        assert_eq!(
            shape(&proposal),
            [s("SRR6357070", &[3, 4]), s("ggal_gut", &[2, 1])]
        );
    }

    #[test]
    fn mates_must_share_a_folder() {
        let proposal = propose(&found(&[
            "/d/a/X_R1.fq",
            "/d/b/X_R2.fq",
            "/d/a/Y_R1.fq",
            "/d/a/Y_R2.fq",
        ]));
        assert_eq!(shape(&proposal), [s("Y", &[3, 4])]);
        assert_eq!(proposal.left_out, [Uuid::from_u128(1), Uuid::from_u128(2)]);
        assert_eq!(proposal.warnings.len(), 2);
        assert!(proposal.warnings[0].contains("X_R1.fq has no mate"));
    }

    #[test]
    fn without_any_mates_every_file_is_a_single_end_sample() {
        let proposal = propose(&found(&[
            "/d/liver.fq.gz",
            "/d/gut_R1.fq.gz",
            "/d/brain.fastq",
        ]));
        assert_eq!(
            shape(&proposal),
            [s("brain", &[3]), s("gut", &[2]), s("liver", &[1])]
        );
        assert!(proposal.left_out.is_empty());
    }

    #[test]
    fn each_lane_becomes_a_sample_with_a_warning() {
        let proposal = propose(&found(&[
            "/d/A_S1_L001_R1_001.fastq.gz",
            "/d/A_S1_L001_R2_001.fastq.gz",
            "/d/A_S1_L002_R1_001.fastq.gz",
            "/d/A_S1_L002_R2_001.fastq.gz",
        ]));
        assert_eq!(
            shape(&proposal),
            [s("A_L001", &[1, 2]), s("A_L002", &[3, 4])]
        );
        assert_eq!(proposal.warnings.len(), 1);
        assert!(proposal.warnings[0].contains("sequenced on 2 lanes"));
    }

    #[test]
    fn the_same_name_in_two_folders_is_numbered() {
        let proposal = propose(&found(&[
            "/d/batch1/A_R1.fq",
            "/d/batch1/A_R2.fq",
            "/d/batch2/A_R1.fq",
            "/d/batch2/A_R2.fq",
        ]));
        assert_eq!(shape(&proposal), [s("A", &[1, 2]), s("A_2", &[3, 4])]);
        assert!(proposal.warnings[0].contains("renamed A_2"));
    }

    #[test]
    fn names_are_made_safe() {
        assert_eq!(sample_name("my sample (1)").0, "my_sample__1_");
        assert_eq!(sample_name("-x").0, "S-x");
        assert_eq!(sample_name("A_S12").0, "A");
        assert_eq!(
            sample_name("A_S1_L001"),
            ("A".to_string(), Some("L001".to_string()))
        );
        // Not a lane: four digits.
        assert_eq!(sample_name("A_L0001").0, "A_L0001");
        assert_eq!(sample_name("_S1").0, "S_S1");
    }

    #[test]
    fn samples_sort_naturally() {
        let mut names = vec!["S10", "S2", "S1", "ctrl", "S02"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, ["S1", "S2", "S02", "S10", "ctrl"]);
    }
}
