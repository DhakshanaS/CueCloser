//! Loads the sales knowledge base folder (`sales-kb/`, ICM layout) for one reply request.

use super::pricing::{self, KnownNumbers, PRICING_FILE, Pricing, is_placeholder, plain_numbers};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// More text than this makes replies slow, so loading fails with a clear message instead.
const MAX_TOTAL_CHARS: usize = 200_000;
const MAX_ROUTER_LINES: usize = 80;
const MAX_REFERENCE_LINES: usize = 200;

pub struct KnowledgeBase {
    /// Text of each file by its path from the KB folder, with `/`. Lines that still say
    /// "[fill in" are left out.
    pub files: BTreeMap<String, String>,
    pub pricing: Pricing,
    /// Problems the user should fix, in plain words.
    pub warnings: Vec<String>,
    /// Files that still have "[fill in" lines.
    pub unfilled: Vec<String>,
}

/// What Settings shows about the folder.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KbStatus {
    pub dir: String,
    pub files: usize,
    pub packages: usize,
    pub warnings: Vec<String>,
    pub unfilled: Vec<String>,
}

/// The folder from Settings, or else the nearest `sales-kb` above the program, or else the one
/// in the source tree this program was built from.
pub fn find_dir(setting: &str) -> Result<PathBuf, String> {
    let setting = setting.trim();
    if !setting.is_empty() {
        let dir = PathBuf::from(setting);
        return if is_kb(&dir) {
            Ok(dir)
        } else {
            Err(format!(
                "No knowledge base in {setting}: it has no CLAUDE.md or CONTEXT.md. Pick the top folder of your ICM structure in Settings -> Audio & Speech."
            ))
        };
    }
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors()
        .skip(1)
        .map(|dir| dir.join("sales-kb"))
        .chain([Path::new(env!("CARGO_MANIFEST_DIR")).join("../sales-kb")])
        .find(|dir| is_kb(dir))
        .ok_or_else(|| {
            "The sales-kb folder was not found. Set it in Settings -> Audio & Speech.".to_string()
        })
}

fn is_kb(dir: &Path) -> bool {
    ["CLAUDE.md", "CONTEXT.md"]
        .iter()
        .any(|name| dir.join(name).is_file())
}

/// Reads the folder again for every card, so an edit counts from the next reply on.
pub fn load(dir: &Path) -> Result<KnowledgeBase, String> {
    let mut paths = Vec::new();
    collect(dir, dir, &mut paths)?;
    let mut kb = KnowledgeBase {
        files: BTreeMap::new(),
        pricing: Pricing::default(),
        warnings: Vec::new(),
        unfilled: Vec::new(),
    };
    let mut has_pricing = false;
    for name in paths {
        let raw = fs::read_to_string(dir.join(&name))
            .map_err(|e| format!("Could not read {name} in the knowledge base: {e}"))?;
        if is_placeholder(&raw) {
            kb.unfilled.push(name.clone());
        }
        if name == PRICING_FILE {
            let (pricing, problems) = pricing::parse(&raw);
            kb.pricing = pricing;
            kb.warnings.extend(problems);
            has_pricing = true;
            continue;
        }
        let limit = if name.ends_with("CONTEXT.md") {
            MAX_ROUTER_LINES
        } else {
            MAX_REFERENCE_LINES
        };
        if raw.lines().count() > limit {
            kb.warnings.push(format!(
                "{name} has more than {limit} lines: split it in two"
            ));
        }
        let text: Vec<&str> = raw.lines().filter(|line| !is_placeholder(line)).collect();
        kb.files.insert(name, text.join("\n").trim().to_string());
    }
    if !has_pricing {
        kb.warnings
            .push(format!("{PRICING_FILE} is missing, so no prices are shown"));
    }
    let total: usize = kb.files.values().map(String::len).sum();
    if total > MAX_TOTAL_CHARS {
        return Err(format!(
            "The knowledge base is too large for live replies ({} KB, limit {} KB)",
            total / 1000,
            MAX_TOTAL_CHARS / 1000
        ));
    }
    Ok(kb)
}

/// Lists the files the AI reads. READMEs and the setup questionnaire are for people.
fn collect(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let entries =
        fs::read_dir(dir).map_err(|e| format!("Could not open {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            if !name.starts_with('.') && name != "setup" {
                collect(root, &path, out)?;
            }
        } else if kind.is_file()
            && (name.ends_with(".md") || name.ends_with(".yaml"))
            && name != "README.md"
            && let Ok(relative) = path.strip_prefix(root)
        {
            out.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

impl KnowledgeBase {
    pub fn status(&self, dir: &Path) -> KbStatus {
        KbStatus {
            dir: dir.display().to_string(),
            files: self.files.len(),
            packages: self.pricing.packages.len(),
            warnings: self.warnings.clone(),
            unfilled: self.unfilled.clone(),
        }
    }

    /// The numbers a bullet may use: those in the files and in checked pricing entries, and
    /// counts that were said on the call.
    pub fn known_numbers(&self, transcript: &str) -> KnownNumbers {
        // The rules and stage files hold numbers about the cards ("3 bullets"), not facts.
        let mut kb: Vec<f64> = self
            .files
            .iter()
            .filter(|(name, _)| !name.ends_with("CLAUDE.md") && !name.ends_with("CONTEXT.md"))
            .flat_map(|(_, text)| {
                text.lines()
                    .flat_map(|line| plain_numbers(strip_list_number(line)))
                    .collect::<Vec<_>>()
            })
            .collect();
        for package in &self.pricing.packages {
            for item in package.includes.iter().chain(&package.limits) {
                kb.extend(plain_numbers(item));
            }
        }
        for discount in &self.pricing.discounts {
            kb.extend(plain_numbers(&discount.rule));
        }
        kb.extend(plain_numbers(&self.pricing.terms.payment));
        if self.pricing.terms.min_contract_months > 0 {
            kb.push(f64::from(self.pricing.terms.min_contract_months));
        }
        KnownNumbers {
            kb,
            call: plain_numbers(transcript),
        }
    }

    /// Turns a source the AI named into a real path from the KB folder, or drops it.
    pub fn resolve_source(&self, source: &str) -> Option<String> {
        let source = source.trim().trim_matches('`').replace('\\', "/");
        let (path, anchor) = match source.split_once('#') {
            Some((path, anchor)) => (path, Some(anchor.trim())),
            None => (source.as_str(), None),
        };
        let path = path
            .trim()
            .trim_start_matches("../")
            .trim_start_matches("./")
            .trim_start_matches("sales-kb/");
        if path == PRICING_FILE || path == "pricing.yaml" {
            return match anchor {
                Some(anchor) if !self.pricing.has_anchor(anchor) => None,
                Some(anchor) => Some(format!("{PRICING_FILE}#{anchor}")),
                None => Some(PRICING_FILE.to_string()),
            };
        }
        if path.is_empty() {
            return None;
        }
        self.files
            .keys()
            .find(|name| *name == path || name.ends_with(&format!("/{path}")))
            .cloned()
    }
}

/// "3. Who decides?" is item 3, not a fact with a 3 in it.
fn strip_list_number(line: &str) -> &str {
    let trimmed = line.trim_start();
    let digits = trimmed
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(trimmed.len());
    if digits > 0 && trimmed[digits..].starts_with(". ") {
        &trimmed[digits + 2..]
    } else {
        trimmed
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A small filled-in KB in a folder that is removed when dropped.
    pub(crate) struct TempKb(pub PathBuf);

    impl TempKb {
        pub(crate) fn new() -> Self {
            use std::sync::atomic::{AtomicU32, Ordering};
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "sales-kb-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let kb = Self(dir);
            kb.write("CLAUDE.md", "# Rules\nExactly 3 bullets, 12 words.");
            kb.write("CONTEXT.md", "# Router");
            kb.write("README.md", "for people");
            kb.write("setup/questionnaire.md", "for people");
            kb.write(
                "shared/pricing.yaml",
                crate::copilot::pricing::tests::SAMPLE,
            );
            kb.write(
                "shared/offerings.md",
                "# Coaching\n- Typical timeline: 90 days\n- Included: [fill in]",
            );
            kb.write(
                "stages/01-instant-answer/references/faq.md",
                "# FAQ\n7. We work with 250 teams.",
            );
            kb
        }

        pub(crate) fn write(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    impl Drop for TempKb {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn loads_the_files_the_ai_needs_without_unfilled_lines() {
        let dir = TempKb::new();
        let kb = load(&dir.0).unwrap();
        assert!(kb.files.contains_key("shared/offerings.md"));
        assert!(
            !kb.files
                .keys()
                .any(|k| k.contains("README") || k.contains("setup"))
        );
        assert!(!kb.files["shared/offerings.md"].contains("fill in"));
        assert!(kb.unfilled.contains(&"shared/offerings.md".to_string()));
        assert_eq!(kb.pricing.packages.len(), 4);
        assert!(kb.warnings.is_empty(), "{:?}", kb.warnings);
    }

    #[test]
    fn known_numbers_skip_rules_and_list_numbers() {
        let dir = TempKb::new();
        let known = load(&dir.0).unwrap().known_numbers("we have 40 users");
        assert!(known.kb.contains(&90.0) && known.kb.contains(&250.0));
        assert!(!known.kb.contains(&7.0) && !known.kb.contains(&12.0));
        assert_eq!(known.call, vec![40.0]);
    }

    #[test]
    fn sources_must_exist() {
        let dir = TempKb::new();
        let kb = load(&dir.0).unwrap();
        assert_eq!(
            kb.resolve_source("references/faq.md").as_deref(),
            Some("stages/01-instant-answer/references/faq.md")
        );
        assert_eq!(
            kb.resolve_source("../../shared/pricing.yaml#pro")
                .as_deref(),
            Some("shared/pricing.yaml#pro")
        );
        assert_eq!(kb.resolve_source("shared/pricing.yaml#gold"), None);
        assert_eq!(kb.resolve_source("shared/invented.md"), None);
    }

    #[test]
    fn a_missing_or_long_file_is_reported() {
        let dir = TempKb::new();
        fs::remove_file(dir.0.join("shared/pricing.yaml")).unwrap();
        dir.write("shared/glossary.md", &"line\n".repeat(201));
        let kb = load(&dir.0).unwrap();
        assert_eq!(kb.warnings.len(), 2, "{:?}", kb.warnings);
        assert!(find_dir(&dir.0.join("nowhere").to_string_lossy()).is_err());
        assert!(find_dir(&dir.0.to_string_lossy()).is_ok());
        assert!(find_dir(&dir.0.join("shared").to_string_lossy()).is_err());
        fs::remove_file(dir.0.join("CLAUDE.md")).unwrap();
        assert!(find_dir(&dir.0.to_string_lossy()).is_ok());
    }

    #[test]
    fn the_folder_in_this_repo_loads() {
        let dir = find_dir("").expect("sales-kb in the source tree");
        let kb = load(&dir).unwrap();
        assert!(kb.files.contains_key("CONTEXT.md"));
    }
}
