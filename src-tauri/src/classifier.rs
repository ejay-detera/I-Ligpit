use crate::config::SubjectRule;
use serde::Serialize;
use std::path::Path;

const KEYWORD_STOPWORDS: &[&str] = &[
    "screenshot",
    "screen",
    "shot",
    "snip",
    "capture",
    "img",
    "image",
    "photo",
    "picture",
    "pic",
    "document",
    "doc",
    "file",
    "download",
    "copy",
    "final",
    "new",
    "draft",
    "untitled",
    "scan",
    "page",
    "part",
    "version",
    "ver",
    "rev",
    "pxl",
    "dsc",
    "mvimg",
    "received",
    "whatsapp",
    "viber",
    "fb",
    "zoom",
    "the",
    "and",
    "for",
    "with",
];

fn is_keyword_stopword(tok: &str) -> bool {
    if KEYWORD_STOPWORDS.contains(&tok) {
        return true;
    }
    let alpha_prefix = tok.trim_end_matches(|c: char| c.is_ascii_digit());
    !alpha_prefix.is_empty() && KEYWORD_STOPWORDS.contains(&alpha_prefix)
}

const MAX_SUGGESTED_FOLDERS: usize = 3;
const MAX_HITS_PER_KEYWORD: usize = 3;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RulePreviewResult {
    pub matched: bool,
    pub folder: Option<String>,
    pub rule_name: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassifyOutcome {
    Matched {
        rule_id: String,
        folder: String,
        reason: String,
    },
    NotSure {
        reason: String,
        suggested_folders: Vec<String>,
    },
}

fn normalize_tokens(input: &str) -> Vec<String> {
    let mut spaced = String::with_capacity(input.len() + 8);
    let mut prev: Option<char> = None;
    for ch in input.chars() {
        if ch.is_alphanumeric() {
            if let Some(p) = prev
                && ((p.is_ascii_lowercase() && ch.is_ascii_uppercase())
                    || (p.is_ascii_digit() && ch.is_ascii_uppercase()))
            {
                spaced.push(' ');
            }
            for lc in ch.to_lowercase() {
                spaced.push(lc);
            }
            prev = Some(ch);
        } else {
            spaced.push(' ');
            prev = None;
        }
    }
    spaced
        .split_whitespace()
        .map(String::from)
        .collect()
}

fn keyword_variants(raw_keyword: &str) -> Vec<Vec<String>> {
    let base = normalize_tokens(raw_keyword);
    if base.is_empty() {
        return Vec::new();
    }
    let mut variants = vec![base.clone()];

    if base.len() >= 2
        && base.iter().all(|t| t.chars().all(|c| c.is_ascii_alphanumeric()))
        && base.iter().any(|t| t.chars().any(|c| c.is_ascii_alphabetic()))
        && base.iter().any(|t| t.chars().any(|c| c.is_ascii_digit()))
    {
        variants.push(vec![base.concat()]);
    } else if base.len() == 1 {
        let tok = &base[0];
        if tok.chars().all(|c| c.is_ascii_alphanumeric())
            && let Some(split_idx) = tok.find(|c: char| c.is_ascii_digit())
            && split_idx >= 2
            && tok[split_idx..].chars().all(|c| c.is_ascii_digit())
        {
            let alpha = &tok[..split_idx];
            let digits = &tok[split_idx..];
            if alpha.chars().all(|c| c.is_ascii_alphabetic()) {
                variants.push(vec![alpha.to_string(), digits.to_string()]);
            }
        }
    }
    variants
}

fn single_token_matches(hay_tok: &str, kw_tok: &str, is_single_word_kw: bool) -> bool {
    if hay_tok == kw_tok {
        return true;
    }
    if !is_single_word_kw {
        return false;
    }
    let kw_len = kw_tok.len();
    if kw_len < 3 {
        return false;
    }
    let kw_is_alpha = kw_tok.chars().all(|c| c.is_ascii_alphabetic());
    if let Some(rest) = hay_tok.strip_prefix(kw_tok) {
        if rest.is_empty() {
            return true;
        }
        if kw_is_alpha && rest == "s" {
            return true;
        }
        if kw_is_alpha && rest.chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    false
}

fn count_variant_hits(hay_tokens: &[String], variant: &[String]) -> usize {
    if variant.is_empty() || hay_tokens.len() < variant.len() {
        return 0;
    }
    let is_single = variant.len() == 1;
    let mut hits = 0usize;
    let mut i = 0usize;
    while i + variant.len() <= hay_tokens.len() {
        let matched = variant
            .iter()
            .enumerate()
            .all(|(j, kw_tok)| single_token_matches(&hay_tokens[i + j], kw_tok, is_single));
        if matched {
            hits += 1;
            if hits >= MAX_HITS_PER_KEYWORD {
                break;
            }
            i += variant.len();
        } else {
            i += 1;
        }
    }
    hits
}

fn count_keyword_hits(hay_tokens: &[String], raw_keyword: &str) -> usize {
    let variants = keyword_variants(raw_keyword);
    if variants.is_empty() || hay_tokens.is_empty() {
        return 0;
    }
    let mut best = 0usize;
    for variant in &variants {
        let h = count_variant_hits(hay_tokens, variant);
        if h > best {
            best = h;
        }
        if best >= MAX_HITS_PER_KEYWORD {
            break;
        }
    }
    best
}

fn rule_tier(rule: &SubjectRule, has_keywords: bool) -> u8 {
    if !has_keywords {
        return 0;
    }
    match rule.id.as_str() {
        "preset-screenshots" => 1,
        "preset-school" => 2,
        _ => 3,
    }
}

fn cleaned_extensions(rule: &SubjectRule) -> Vec<String> {
    rule.extensions
        .iter()
        .map(|e| e.trim().trim_start_matches('.').to_lowercase())
        .filter(|e| !e.is_empty())
        .collect()
}

fn cleaned_keywords(rule: &SubjectRule) -> Vec<String> {
    rule.keywords
        .iter()
        .map(|k| k.trim().to_lowercase())
        .filter(|k| !k.is_empty())
        .collect()
}

const MONTH_TOKENS: &[&str] = &[
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "sept", "oct", "nov", "dec",
];

const TOPIC_KEYWORDS: &[&str] = &[
    "resume",
    "resumes",
    "cv",
    "certificate",
    "certificates",
    "cert",
    "diploma",
    "receipt",
    "receipts",
    "invoice",
    "invoices",
    "billing",
    "syllabus",
    "lecture",
    "lectures",
    "midterm",
    "quiz",
    "exam",
    "assignment",
    "homework",
    "notes",
    "report",
    "thesis",
    "worksheet",
    "slides",
    "transcript",
    "contract",
    "payroll",
    "payslip",
    "payout",
    "audit",
    "tax",
    "schedule",
];

fn is_month_token(tok: &str) -> bool {
    MONTH_TOKENS.contains(&tok)
}

fn is_course_code_pair(alpha: &str, digits: &str) -> bool {
    let a_len = alpha.len();
    let d_len = digits.len();
    if !(2..=5).contains(&a_len) || !(2..=4).contains(&d_len) {
        return false;
    }
    if !alpha.chars().all(|c| c.is_ascii_alphabetic())
        || is_keyword_stopword(alpha)
        || is_month_token(alpha)
    {
        return false;
    }
    let core_digits = digits.strip_suffix(|c: char| c.is_ascii_alphabetic()).unwrap_or(digits);
    !core_digits.is_empty() && core_digits.chars().all(|c| c.is_ascii_digit())
}

fn is_compact_course_code(tok: &str) -> bool {
    let bytes = tok.as_bytes();
    let alpha_end = bytes.iter().take_while(|b| b.is_ascii_alphabetic()).count();
    if alpha_end == 0 || alpha_end == bytes.len() {
        return false;
    }
    is_course_code_pair(&tok[..alpha_end], &tok[alpha_end..])
}

fn has_course_code(stem: &str) -> bool {
    let lower = stem.to_lowercase();
    let raw_tokens: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    for i in 0..raw_tokens.len() {
        if is_compact_course_code(raw_tokens[i]) {
            return true;
        }
        if i + 1 < raw_tokens.len() && is_course_code_pair(raw_tokens[i], raw_tokens[i + 1]) {
            return true;
        }
    }
    false
}

pub fn suggest_keyword_from_filename(file_name: &str) -> Option<String> {
    let stem = Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let raw_tokens: Vec<String> = stem
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect();

    for i in 0..raw_tokens.len() {
        let tok = &raw_tokens[i];
        if is_compact_course_code(tok) {
            return Some(tok.clone());
        }
        if i + 1 < raw_tokens.len() && is_course_code_pair(tok, &raw_tokens[i + 1]) {
            return Some(format!("{tok}-{}", raw_tokens[i + 1]));
        }
    }

    if let Some(topic) = raw_tokens
        .iter()
        .find(|t| TOPIC_KEYWORDS.contains(&t.as_str()))
    {
        return Some(topic.clone());
    }

    raw_tokens
        .into_iter()
        .filter(|t| t.chars().count() >= 3)
        .filter(|t| !t.chars().all(|c| c.is_ascii_digit()))
        .find(|t| !is_keyword_stopword(t))
}

pub fn suggest_matching_folders(
    file_tokens: &[String],
    content_tokens: &[String],
    existing_folders: &[String],
) -> Vec<String> {
    let mut scored: Vec<(usize, String)> = Vec::new();
    for folder in existing_folders {
        let clean = folder.trim();
        if clean.is_empty()
            || clean.eq_ignore_ascii_case(crate::config::NOT_SURE_DIR)
            || clean.eq_ignore_ascii_case(crate::config::DUPLICATES_DIR)
        {
            continue;
        }
        let fn_hits = count_keyword_hits(file_tokens, clean);
        let content_hits = count_keyword_hits(content_tokens, clean);
        let score = fn_hits * 3 + content_hits * 2;
        if score > 0 {
            scored.push((score, clean.to_string()));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    let mut out = Vec::new();
    for (_, name) in scored {
        if !out.iter().any(|existing: &String| existing.eq_ignore_ascii_case(&name)) {
            out.push(name);
            if out.len() >= MAX_SUGGESTED_FOLDERS {
                break;
            }
        }
    }
    out
}

pub fn needs_content_extraction(path: &Path, rules: &[SubjectRule]) -> bool {
    if !crate::extractor::is_pdf(path) && !crate::extractor::is_ocr_image(path) {
        return false;
    }
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().trim_start_matches('.').to_lowercase())
        .unwrap_or_default();
    let file_stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let fn_tokens = normalize_tokens(&file_stem);

    let mut best_tier: Option<u8> = None;
    let mut has_user_kw_rule = false;
    let mut has_any_kw_rule = false;

    for rule in rules.iter().filter(|r| r.enabled) {
        let exts = cleaned_extensions(rule);
        if !exts.is_empty() && !exts.contains(&ext) {
            continue;
        }
        let kws = cleaned_keywords(rule);
        let tier = rule_tier(rule, !kws.is_empty());
        if tier >= 2 {
            has_any_kw_rule = true;
        }
        if tier == 3 {
            has_user_kw_rule = true;
        }

        let matched = if kws.is_empty() {
            !exts.is_empty()
        } else if rule.id == "preset-school" {
            let fn_distinct = kws
                .iter()
                .filter(|kw| count_keyword_hits(&fn_tokens, kw) > 0)
                .count();
            fn_distinct >= 2 || (fn_distinct >= 1 && has_course_code(&file_stem))
        } else {
            kws.iter().any(|kw| count_keyword_hits(&fn_tokens, kw) > 0)
        };
        if matched {
            best_tier = Some(best_tier.map_or(tier, |cur| cur.max(tier)));
        }
    }

    match best_tier {
        None => true,
        Some(0 | 1) => has_any_kw_rule,
        Some(2) => has_user_kw_rule,
        Some(_) => false,
    }
}

pub fn preview_rule_match(sample_filename: &str, rules: &[SubjectRule]) -> RulePreviewResult {
    let trimmed = sample_filename.trim();
    if trimmed.is_empty() {
        return RulePreviewResult {
            matched: false,
            folder: None,
            rule_name: None,
            reason: "Type a filename above to preview which rule matches.".to_string(),
        };
    }
    match classify_file(Path::new(trimmed), rules, None) {
        ClassifyOutcome::Matched {
            rule_id,
            folder,
            reason,
        } => {
            let rule_name = rules
                .iter()
                .find(|r| r.id == rule_id)
                .map(|r| r.name.clone());
            RulePreviewResult {
                matched: true,
                folder: Some(folder),
                rule_name,
                reason,
            }
        }
        ClassifyOutcome::NotSure { reason, .. } => RulePreviewResult {
            matched: false,
            folder: Some(crate::config::NOT_SURE_DIR.to_string()),
            rule_name: None,
            reason,
        },
    }
}

#[derive(Debug)]
struct ScoredCandidate<'a> {
    rule: &'a SubjectRule,
    tier: u8,
    score: usize,
    distinct_hits: usize,
    reason: String,
}

pub fn classify_file(
    path: &Path,
    rules: &[SubjectRule],
    extra_text: Option<&str>,
) -> ClassifyOutcome {
    classify_file_with_folders(path, rules, extra_text, &[])
}

pub fn classify_file_with_folders(
    path: &Path,
    rules: &[SubjectRule],
    extra_text: Option<&str>,
    existing_folders: &[String],
) -> ClassifyOutcome {
    let file_stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().trim_start_matches('.').to_lowercase())
        .unwrap_or_default();

    let fn_tokens = normalize_tokens(&file_stem);
    let content_tokens = extra_text
        .map(normalize_tokens)
        .unwrap_or_default();

    let mut candidates: Vec<ScoredCandidate<'_>> = Vec::new();

    for rule in rules.iter().filter(|r| r.enabled) {
        let exts = cleaned_extensions(rule);
        if !exts.is_empty() && !exts.contains(&ext) {
            continue;
        }
        let kws = cleaned_keywords(rule);
        if kws.is_empty() {
            if !exts.is_empty() {
                candidates.push(ScoredCandidate {
                    rule,
                    tier: 0,
                    score: 10,
                    distinct_hits: 0,
                    reason: format!("extension '.{ext}' matched rule '{}'", rule.name),
                });
            }
            continue;
        }

        let mut score = 0usize;
        let mut distinct_hits = 0usize;
        let mut content_distinct = 0usize;
        let mut fn_keyword: Option<String> = None;

        for kw in &kws {
            let fn_hits = count_keyword_hits(&fn_tokens, kw);
            let c_hits = if content_tokens.is_empty() {
                0
            } else {
                count_keyword_hits(&content_tokens, kw)
            };
            if fn_hits > 0 || c_hits > 0 {
                distinct_hits += 1;
            }
            if fn_hits > 0 {
                if fn_keyword.is_none() {
                    fn_keyword = Some(kw.clone());
                }
                score += 14 + fn_hits.saturating_sub(1) * 2;
            }
            if c_hits > 0 {
                content_distinct += 1;
                let base = if fn_hits > 0 { 0 } else { 10 };
                score += base + c_hits * 2;
            }
        }

        if distinct_hits == 0 {
            continue;
        }
        if rule.id == "preset-school" && distinct_hits < 2 && !has_course_code(&file_stem) {
            continue;
        }

        let tier = rule_tier(rule, true);
        let reason = match (&fn_keyword, content_distinct) {
            (Some(kw), 0) => format!("filename matched '{kw}' ({})", rule.name),
            (Some(_), _) => format!("matched rule '{}' (filename + content)", rule.name),
            (None, n) => format!(
                "content matched rule '{}' ({n} keyword{})",
                rule.name,
                if n == 1 { "" } else { "s" }
            ),
        };

        candidates.push(ScoredCandidate {
            rule,
            tier,
            score,
            distinct_hits,
            reason,
        });
    }

    if candidates.is_empty() {
        let suggested = suggest_matching_folders(&fn_tokens, &content_tokens, existing_folders);
        return ClassifyOutcome::NotSure {
            reason: "no rule matched with high confidence".to_string(),
            suggested_folders: suggested,
        };
    }

    let best_key = candidates
        .iter()
        .map(|c| (c.tier, c.score, c.distinct_hits))
        .max()
        .unwrap_or((0, 0, 0));

    let winners: Vec<&ScoredCandidate<'_>> = candidates
        .iter()
        .filter(|c| (c.tier, c.score, c.distinct_hits) == best_key)
        .collect();

    if winners.len() == 1 {
        let w = winners[0];
        return ClassifyOutcome::Matched {
            rule_id: w.rule.id.clone(),
            folder: w.rule.folder.clone(),
            reason: w.reason.clone(),
        };
    }

    let mut distinct_folders: Vec<String> = Vec::new();
    let mut rule_names: Vec<String> = Vec::new();
    for w in &winners {
        if !distinct_folders
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&w.rule.folder))
        {
            distinct_folders.push(w.rule.folder.clone());
        }
        if !rule_names.iter().any(|n| n.eq_ignore_ascii_case(&w.rule.name)) {
            rule_names.push(w.rule.name.clone());
        }
    }

    if distinct_folders.len() == 1 {
        let w = winners[0];
        return ClassifyOutcome::Matched {
            rule_id: w.rule.id.clone(),
            folder: w.rule.folder.clone(),
            reason: w.reason.clone(),
        };
    }

    distinct_folders.truncate(MAX_SUGGESTED_FOLDERS);
    let label = rule_names
        .iter()
        .take(3)
        .map(|n| format!("'{n}'"))
        .collect::<Vec<_>>()
        .join(", ");
    ClassifyOutcome::NotSure {
        reason: format!("matched multiple rules equally ({label})"),
        suggested_folders: distinct_folders,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::starter_presets;

    #[test]
    fn matches_school_and_screenshots_presets_and_routes_unknown_to_not_sure() {
        let rules = starter_presets();
        let school = classify_file(Path::new("IT-301_Lecture_04.pdf"), &rules, None);
        assert!(matches!(school, ClassifyOutcome::Matched { folder, .. } if folder == "School"));

        let shot = classify_file(Path::new("Screenshot 2026-12-24.png"), &rules, None);
        assert!(matches!(shot, ClassifyOutcome::Matched { folder, .. } if folder == "Screenshots"));

        let unsure = classify_file(Path::new("receipt_2026_coffee.pdf"), &rules, None);
        assert!(matches!(unsure, ClassifyOutcome::NotSure { .. }));
    }

    #[test]
    fn school_preset_requires_two_hits_or_course_code() {
        let rules = starter_presets();
        let medical = classify_file(Path::new("blood_exam_results.pdf"), &rules, None);
        assert!(matches!(medical, ClassifyOutcome::NotSure { .. }));

        let single_content = classify_file(Path::new("scan_01.pdf"), &rules, Some("annual lab report"));
        assert!(matches!(single_content, ClassifyOutcome::NotSure { .. }));

        let two_content = classify_file(
            Path::new("document(3).pdf"),
            &rules,
            Some("Midterm syllabus review notes"),
        );
        assert!(matches!(two_content, ClassifyOutcome::Matched { folder, .. } if folder == "School"));

        let course_plus_kw = classify_file(Path::new("IT-301_Lecture_04.pdf"), &rules, None);
        assert!(matches!(course_plus_kw, ClassifyOutcome::Matched { folder, .. } if folder == "School"));

        assert!(needs_content_extraction(Path::new("live_watch_homework.pdf"), &rules));
        assert!(needs_content_extraction(Path::new("blood_exam_results.pdf"), &rules));
        assert!(!needs_content_extraction(Path::new("IT-301_Lecture_04.pdf"), &rules));
        assert!(!needs_content_extraction(Path::new("midterm_exam_review.pdf"), &rules));
    }

    #[test]
    fn content_match_does_not_echo_sensitive_text_in_reason() {
        let rules = starter_presets();
        let secret_ocr = "password=super-secret-value midterm exam schedule";
        let out = classify_file(Path::new("IMG_0012.png"), &rules, Some(secret_ocr));
        match out {
            ClassifyOutcome::Matched { folder, reason, .. } => {
                assert_eq!(folder, "School");
                assert!(!reason.contains("super-secret-value"));
                assert!(!reason.contains("password"));
            }
            other => panic!("expected Matched, got {other:?}"),
        }
    }

    #[test]
    fn respects_extension_gate_and_disabled_rules() {
        let mut rules = vec![SubjectRule {
            id: "slides".into(),
            name: "Slides".into(),
            folder: "Slides".into(),
            keywords: vec!["chapter".into()],
            extensions: vec!["pptx".into()],
            enabled: true,
        }];
        let wrong_ext = classify_file(Path::new("chapter_1.png"), &rules, None);
        assert!(matches!(wrong_ext, ClassifyOutcome::NotSure { .. }));

        rules[0].enabled = false;
        let disabled = classify_file(Path::new("chapter_1.pptx"), &rules, None);
        assert!(matches!(disabled, ClassifyOutcome::NotSure { .. }));
    }

    #[test]
    fn suggest_keyword_prefers_course_codes_and_skips_noise_only_names() {
        assert_eq!(
            suggest_keyword_from_filename("Final_Copy_CS204_Lab3.pdf"),
            Some("cs204".to_string())
        );
        assert_eq!(
            suggest_keyword_from_filename("IMG_20261224_0012.png"),
            None
        );
        assert_eq!(
            suggest_keyword_from_filename("Screenshot (12).png"),
            None
        );
        assert_eq!(
            suggest_keyword_from_filename("receipt_coffee_2026.pdf"),
            Some("receipt".to_string())
        );
    }

    #[test]
    fn preview_rule_match_evaluates_in_memory_and_handles_blank_input() {
        let rules = starter_presets();
        let blank = preview_rule_match("   ", &rules);
        assert!(!blank.matched);
        assert!(blank.folder.is_none());

        let hit = preview_rule_match("midterm_exam_review.pdf", &rules);
        assert!(hit.matched);
        assert_eq!(hit.folder.as_deref(), Some("School"));
        assert_eq!(hit.rule_name.as_deref(), Some("School"));

        let miss = preview_rule_match("cat_meme.png", &rules);
        assert!(!miss.matched);
        assert_eq!(miss.folder.as_deref(), Some("Not sure"));
    }

    #[test]
    fn word_boundaries_reject_substring_false_positives_and_match_real_tokens() {
        let rules = starter_presets();
        let false_example = classify_file(Path::new("for_example_only.pdf"), &rules, None);
        assert!(matches!(false_example, ClassifyOutcome::NotSure { .. }));

        let false_lab = classify_file(
            Path::new("IMG_001.png"),
            &rules,
            Some("available label collaborate scalable gitlab"),
        );
        assert!(matches!(false_lab, ClassifyOutcome::NotSure { .. }));

        let real_lab = classify_file(Path::new("lab3_assignment_notes.pdf"), &rules, None);
        assert!(matches!(real_lab, ClassifyOutcome::Matched { folder, .. } if folder == "School"));

        let camel = classify_file(Path::new("MidtermQuizNotes.pdf"), &rules, None);
        assert!(matches!(camel, ClassifyOutcome::Matched { folder, .. } if folder == "School"));
    }

    #[test]
    fn user_rule_beats_starter_preset_and_screenshot_catchall_yields_to_content() {
        let mut rules = starter_presets();
        rules.push(SubjectRule {
            id: "rule-it301".into(),
            name: "IT-301".into(),
            folder: "IT-301".into(),
            keywords: vec!["it-301".into(), "normalization".into()],
            extensions: vec![],
            enabled: true,
        });

        let by_name = classify_file(Path::new("IT_301_Lecture_04.pdf"), &rules, None);
        assert!(matches!(by_name, ClassifyOutcome::Matched { folder, .. } if folder == "IT-301"));

        let by_compact = classify_file(Path::new("IT301_Lecture_04.pdf"), &rules, None);
        assert!(matches!(by_compact, ClassifyOutcome::Matched { folder, .. } if folder == "IT-301"));

        let shot_school = classify_file(
            Path::new("Screenshot 2026-12-25.png"),
            &rules,
            Some("IT 301 Midterm Lecture"),
        );
        assert!(matches!(shot_school, ClassifyOutcome::Matched { folder, .. } if folder == "IT-301"));

        let shot_preset = classify_file(
            Path::new("Screenshot 2026-12-25.png"),
            &rules,
            Some("MIDTERM LECTURE NOTES"),
        );
        assert!(matches!(shot_preset, ClassifyOutcome::Matched { folder, .. } if folder == "School"));
    }

    #[test]
    fn distinct_keywords_beat_repeated_noise_and_ties_route_to_not_sure_with_suggestions() {
        let rules = vec![
            SubjectRule {
                id: "rule-bio".into(),
                name: "Biology".into(),
                folder: "Biology".into(),
                keywords: vec!["cell".into(), "mitosis".into()],
                extensions: vec![],
                enabled: true,
            },
            SubjectRule {
                id: "rule-chem".into(),
                name: "Chemistry".into(),
                folder: "Chemistry".into(),
                keywords: vec!["molecule".into(), "acid".into()],
                extensions: vec![],
                enabled: true,
            },
        ];

        let bio_wins = classify_file(
            Path::new("scan.pdf"),
            &rules,
            Some("molecule molecule molecule molecule molecule cell mitosis"),
        );
        assert!(matches!(bio_wins, ClassifyOutcome::Matched { folder, .. } if folder == "Biology"));

        let tied = classify_file(Path::new("scan.pdf"), &rules, Some("cell molecule"));
        match tied {
            ClassifyOutcome::NotSure {
                reason,
                suggested_folders,
            } => {
                assert!(reason.contains("equally"));
                assert!(!reason.contains("cell"));
                assert!(!reason.contains("molecule"));
                assert_eq!(suggested_folders, vec!["Biology", "Chemistry"]);
            }
            other => panic!("expected NotSure tie, got {other:?}"),
        }
    }

    #[test]
    fn suggest_keyword_extracts_hyphenated_and_spaced_course_codes() {
        assert_eq!(
            suggest_keyword_from_filename("IT-301_notes.pdf"),
            Some("it-301".to_string())
        );
        assert_eq!(
            suggest_keyword_from_filename("CS 204 Lab.pdf"),
            Some("cs-204".to_string())
        );
        assert_eq!(
            suggest_keyword_from_filename("Final_Copy_CS204_Lab3.pdf"),
            Some("cs204".to_string())
        );
        assert_eq!(suggest_keyword_from_filename("page 04 draft.pdf"), None);
        assert_eq!(
            suggest_keyword_from_filename("page12_notes.pdf"),
            Some("notes".to_string())
        );
        assert_eq!(
            suggest_keyword_from_filename("img01_receipt.jpg"),
            Some("receipt".to_string())
        );
        assert_eq!(
            suggest_keyword_from_filename("résumé_2026.pdf"),
            Some("résumé".to_string())
        );
        assert_eq!(
            suggest_keyword_from_filename("E-jay-Detera-Resume.pdf"),
            Some("resume".to_string())
        );
        assert_eq!(
            suggest_keyword_from_filename("DEC 2026 Payout_Allowance.xlsx"),
            Some("payout".to_string())
        );
        assert_ne!(
            suggest_keyword_from_filename("Gemini_Generated_Gif_4eu6764eu6764eu6.gif").as_deref(),
            Some("4eu6764eu6764eu6")
        );
    }

    #[test]
    fn needs_content_extraction_gates_catchalls_and_skips_specific_user_matches() {
        let mut rules = starter_presets();
        assert!(needs_content_extraction(Path::new("Screenshot 2026-12-25.png"), &rules));
        assert!(!needs_content_extraction(Path::new("midterm_exam_notes.pdf"), &rules));
        assert!(!needs_content_extraction(Path::new("video_lecture.mp4"), &rules));

        rules.push(SubjectRule {
            id: "rule-it301".into(),
            name: "IT-301".into(),
            folder: "IT-301".into(),
            keywords: vec!["it-301".into()],
            extensions: vec!["pdf".into()],
            enabled: true,
        });
        assert!(needs_content_extraction(Path::new("Lecture_04.pdf"), &rules));
        assert!(!needs_content_extraction(Path::new("IT-301_Lecture_04.pdf"), &rules));
    }

    #[test]
    fn suggest_matching_folders_returns_only_existing_folder_names() {
        let rules = starter_presets();
        let existing = vec!["Receipts".to_string(), "Physics".to_string()];
        let out = classify_file_with_folders(
            Path::new("IMG_9090.png"),
            &rules,
            Some("secret-password receipts total due"),
            &existing,
        );
        match out {
            ClassifyOutcome::NotSure {
                reason,
                suggested_folders,
            } => {
                assert!(!reason.contains("secret-password"));
                assert_eq!(suggested_folders, vec!["Receipts"]);
            }
            other => panic!("expected NotSure, got {other:?}"),
        }
    }
}
