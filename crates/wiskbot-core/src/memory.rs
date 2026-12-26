//! Optional one-line personal notes. The file remains user-owned Markdown.
use std::collections::HashMap;

fn note_key(line: &str) -> Option<String> {
    let (label, value) = line.strip_prefix("- ")?.split_once("): ")?;
    let (kind, topic) = label.split_once(" (")?;
    if !matches!(kind, "Preference" | "Goal" | "Context")
        || value.trim().is_empty()
        || topic.is_empty()
        || !topic
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    Some(label.to_ascii_lowercase())
}

// Track only top-level notes outside fenced examples.
fn index_notes(markdown: &str) -> (Vec<&str>, HashMap<String, usize>) {
    let mut latest = HashMap::new();
    let mut lines = Vec::new();
    let mut fence = None;
    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(marker) = fence {
            if trimmed.trim_end() == marker {
                fence = None;
            }
        } else if let Some(marker) = ["~~~", "```"].into_iter().find(|m| trimmed.starts_with(m)) {
            fence = Some(marker);
        } else if let Some(key) = note_key(line) {
            if let Some(old) = latest.insert(key, lines.len()) {
                lines[old] = "";
            }
        }
        lines.push(line);
    }
    (lines, latest)
}

/// Resolve corrections for the model only. Keep the original order and all free-form notes.
pub(crate) fn current_notes(markdown: &str) -> String {
    index_notes(markdown).0.concat()
}

pub(crate) fn append_note(mut markdown: String, content: &str) -> Option<String> {
    let note = content.trim();
    if !note.contains('\n') {
        let duplicate = if let Some(key) = note_key(note) {
            let (lines, latest) = index_notes(&markdown);
            latest
                .get(&key)
                .is_some_and(|&i| lines[i].trim_end() == note)
        } else {
            markdown.trim_end().lines().next_back() == Some(note)
        };
        if duplicate {
            return None;
        }
    }
    let newline = if markdown.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    if !markdown.is_empty() && !markdown.ends_with('\n') {
        markdown.push_str(newline);
    }
    if !markdown.is_empty() && !markdown.ends_with("\n\n") && !markdown.ends_with("\n\r\n") {
        markdown.push_str(newline);
    }
    markdown.push_str(note);
    markdown.push_str(newline);
    Some(markdown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_note_wins_without_changing_the_original_or_other_topics() {
        let original =
            "# Notes  \r\n- Preference (language): English\r\n- Goal (language): Learn Dutch\r\n";
        let note = "- Preference (language): Darija بالدارجة";
        let updated = append_note(original.into(), note).unwrap();
        assert!(updated.starts_with(original));
        assert!(updated.ends_with("\r\n\r\n- Preference (language): Darija بالدارجة\r\n"));
        let current = current_notes(&updated);
        assert!(!current.contains("English"));
        assert!(current.contains("Learn Dutch"));
        assert!(current.contains(note));
        assert!(append_note(updated.clone(), note).is_none());
        let reverted = append_note(updated, "- Preference (language): English").unwrap();
        assert!(!current_notes(&reverted).contains("Darija"));
    }

    #[test]
    fn ordinary_markdown_and_examples_are_preserved() {
        let notes =
            "## Goals\n- A\n- A\n~~~md\n- Context (name): Example\n~~~\n- Context (name): Sam\n";
        assert_eq!(current_notes(notes), notes);
        assert!(append_note(notes.into(), "- Context (name): Example").is_some());
        assert!(append_note("My project\n".into(), "My project").is_none());
        assert_eq!(
            append_note(String::new(), "My project").unwrap(),
            "My project\n"
        );
    }

    #[test]
    fn duplicate_edge_cases_and_documented_limitations() {
        // Leading/trailing whitespace trimmed; trailing spaces and CRLF ignored for exact match.
        let base = "- Preference (reply-style): Short Darija بالدارجة   \r\n";
        assert!(append_note(base.into(), "  - Preference (reply-style): Short Darija بالدارجة  ").is_none());

        // Internal whitespace differences are treated as distinct (exact-match dedup only).
        let dbl = "- Preference (reply-style): Short  Darija بالدارجة";
        let with_dbl = append_note(base.into(), dbl).unwrap();
        assert!(current_notes(&with_dbl).contains(dbl));
        assert!(!current_notes(&with_dbl).contains("Short Darija"));

        // Paraphrased wording is NOT semantically deduplicated; newest wins in context only.
        let paraphrased = "- Preference (reply-style): Brief Moroccan Darija answers";
        let with_para = append_note(with_dbl.clone(), paraphrased).unwrap();
        assert!(with_para.contains(dbl));
        assert!(current_notes(&with_para).contains(paraphrased));
        assert!(!current_notes(&with_para).contains(dbl));

        // Backtick fenced examples do not participate in superseding or deduplication.
        let fenced = "```markdown\n- Preference (reply-style): Fake example\n```\n";
        assert!(append_note(fenced.into(), "- Preference (reply-style): Fake example").is_some());

        // Earlier unstructured duplicate (not the final line) is NOT deduplicated.
        let unstructured = "First note\nSecond note\n";
        assert!(append_note(unstructured.into(), "First note").is_some());

        // Multi-line notes bypass single-line dedup.
        let multi = "Line A\nLine B\n";
        assert!(append_note(multi.into(), "Line A\nLine B").is_some());
    }
}
