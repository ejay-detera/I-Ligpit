use crate::config::SubjectRule;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassifyOutcome {
    Matched {
        rule_id: String,
        folder: String,
        reason: String,
    },
    NotSure {
        reason: String,
    },
}

pub fn classify_file(
    path: &Path,
    rules: &[SubjectRule],
    extra_text: Option<&str>,
) -> ClassifyOutcome {
    let filename = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().trim_start_matches('.').to_lowercase())
        .unwrap_or_default();
    let extra_lower = extra_text.map(|t| t.to_lowercase());

    for rule in rules.iter().filter(|r| r.enabled) {
        let cleaned_exts: Vec<String> = rule
            .extensions
            .iter()
            .map(|e| e.trim().trim_start_matches('.').to_lowercase())
            .filter(|e| !e.is_empty())
            .collect();
        let cleaned_keywords: Vec<String> = rule
            .keywords
            .iter()
            .map(|k| k.trim().to_lowercase())
            .filter(|k| !k.is_empty())
            .collect();

        if !cleaned_exts.is_empty() && !cleaned_exts.contains(&ext) {
            continue;
        }
        if cleaned_keywords.is_empty() {
            if !cleaned_exts.is_empty() {
                return ClassifyOutcome::Matched {
                    rule_id: rule.id.clone(),
                    folder: rule.folder.clone(),
                    reason: format!("extension '.{ext}' matched rule '{}'", rule.name),
                };
            }
            continue;
        }
        if let Some(kw) = cleaned_keywords.iter().find(|kw| filename.contains(kw.as_str())) {
            return ClassifyOutcome::Matched {
                rule_id: rule.id.clone(),
                folder: rule.folder.clone(),
                reason: format!("filename matched keyword '{kw}'"),
            };
        }
        if let Some(text) = extra_lower.as_deref()
            && cleaned_keywords.iter().any(|kw| text.contains(kw.as_str()))
        {
            return ClassifyOutcome::Matched {
                rule_id: rule.id.clone(),
                folder: rule.folder.clone(),
                reason: format!("content matched rule '{}'", rule.name),
            };
        }
    }

    ClassifyOutcome::NotSure {
        reason: "no rule matched with high confidence".to_string(),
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
}
