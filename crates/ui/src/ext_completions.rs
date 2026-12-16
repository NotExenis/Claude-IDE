//! Code completion from extensions: their snippets plus whatever their WASM modules offer.
use crate::bridge;
use extensions::{CallContext, CompletionRequest, Runtime, Snippet};
use gpui_kit::component::{Rope, RopeExt};
use gpui_kit::*;
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    Position, Range, TextEdit,
};
use std::path::PathBuf;
use std::sync::Arc;

/// The editor's completion source for one open file.
pub struct ExtCompletions {
    pub language: String,
    pub path: String,
    pub snippets: Vec<Snippet>,
    pub runtime: Arc<Runtime>,
    /// Extensions whose modules complete for this language.
    pub modules: Vec<String>,
    /// Whether any of them may read the document (so it is worth copying it per request).
    pub needs_doc: bool,
    pub workspace: Option<PathBuf>,
}

/// The identifier being typed just before `offset`: its start offset (bytes) and text.
pub fn word_before(text: &str, offset: usize) -> (usize, String) {
    let head = &text[..offset.min(text.len())];
    let start = head
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphanumeric() || *c == '_')
        .last()
        .map_or(head.len(), |(i, _)| i);
    (start, head[start..].to_string())
}

/// Snippets whose prefix starts with what was typed (case-insensitive). Nothing typed: none.
pub fn matching_snippets<'a>(snippets: &'a [Snippet], typed: &str) -> Vec<&'a Snippet> {
    if typed.is_empty() {
        return Vec::new();
    }
    let t = typed.to_lowercase();
    snippets
        .iter()
        .filter(|s| s.prefix.to_lowercase().starts_with(&t) && s.prefix.len() >= typed.len())
        .collect()
}

fn kind_of(k: Option<&str>) -> CompletionItemKind {
    match k {
        Some("function") | Some("method") => CompletionItemKind::FUNCTION,
        Some("variable") => CompletionItemKind::VARIABLE,
        Some("keyword") => CompletionItemKind::KEYWORD,
        Some("snippet") => CompletionItemKind::SNIPPET,
        Some("class") | Some("struct") => CompletionItemKind::CLASS,
        Some("module") => CompletionItemKind::MODULE,
        Some("constant") => CompletionItemKind::CONSTANT,
        Some("property") | Some("field") => CompletionItemKind::PROPERTY,
        _ => CompletionItemKind::TEXT,
    }
}

impl gpui_kit::component::input::CompletionProvider for ExtCompletions {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _trigger: CompletionContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<CompletionResponse>> {
        // What is being typed, and where (LSP positions, so the editor can replace it).
        let pos = text.offset_to_position(offset);
        let line_start = text.line_start_offset(pos.line as usize);
        let line_text = text.slice(line_start..offset).to_string();
        let (start_in_line, word) = word_before(&line_text, line_text.len());
        let end = pos.character;
        let start = end.saturating_sub(word.encode_utf16().count() as u32);
        let range = Range {
            start: Position {
                line: pos.line,
                character: start,
            },
            end: Position {
                line: pos.line,
                character: end,
            },
        };
        let _ = start_in_line;
        let edit = |new_text: String| Some(CompletionTextEdit::Edit(TextEdit { range, new_text }));
        let mut items: Vec<CompletionItem> = matching_snippets(&self.snippets, &word)
            .into_iter()
            .map(|s| CompletionItem {
                label: s.prefix.clone(),
                kind: Some(CompletionItemKind::SNIPPET),
                detail: Some(if s.description.is_empty() {
                    s.name.clone()
                } else {
                    s.description.clone()
                }),
                documentation: Some(lsp_types::Documentation::String(s.text.clone())),
                text_edit: edit(s.text.clone()),
                ..Default::default()
            })
            .collect();
        if self.modules.is_empty() || word.is_empty() {
            return Task::ready(Ok(CompletionResponse::Array(items)));
        }
        // Ask the extensions' modules off the UI thread (each call has a fuel budget).
        let req = CompletionRequest {
            language: self.language.clone(),
            prefix: word,
            line_text: text.slice_line(pos.line as usize).to_string(),
            line: pos.line,
            column: pos.character,
            path: Some(self.path.clone()),
        };
        let ctx = CallContext {
            language: self.language.clone(),
            path: Some(self.path.clone()),
            doc_text: self.needs_doc.then(|| Arc::from(text.to_string())),
            workspace_root: self.workspace.clone(),
        };
        let (runtime, modules) = (self.runtime.clone(), self.modules.clone());
        cx.spawn(async move |_| {
            let found = bridge::run(async move {
                tokio::task::spawn_blocking(move || {
                    let mut out = Vec::new();
                    for id in &modules {
                        // A failing extension is skipped (and counted towards its switch-off).
                        if let Ok((list, _)) = runtime.completions(id, &req, ctx.clone()) {
                            out.extend(list.into_iter().map(|c| (id.clone(), c)));
                        }
                    }
                    out
                })
                .await
                .unwrap_or_default()
            })
            .await
            .unwrap_or_default();
            for (id, c) in found {
                let new_text = c.insert_text.clone().unwrap_or_else(|| c.label.clone());
                items.push(CompletionItem {
                    label: c.label,
                    kind: Some(kind_of(c.kind.as_deref())),
                    detail: Some(c.detail.unwrap_or(id)),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit { range, new_text })),
                    ..Default::default()
                });
            }
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, _offset: usize, new_text: &str, _cx: &mut App) -> bool {
        new_text
            .chars()
            .last()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snip(prefix: &str) -> Snippet {
        Snippet {
            name: prefix.into(),
            prefix: prefix.into(),
            description: String::new(),
            text: format!("{prefix}!"),
        }
    }

    #[core::prelude::v1::test]
    fn finds_the_word_before_the_cursor() {
        assert_eq!(word_before("let foo_bar", 11), (4, "foo_bar".into()));
        assert_eq!(word_before("let foo", 4), (4, String::new()));
        assert_eq!(word_before("x.pri", 5), (2, "pri".into()));
        assert_eq!(word_before("日本語", "日本語".len()), (0, "日本語".into()));
        assert_eq!(word_before("", 0), (0, String::new()));
    }

    #[core::prelude::v1::test]
    fn snippets_match_by_prefix_case_insensitively() {
        let all = [snip("fn"), snip("for"), snip("println"), snip("Fmt")];
        let names = |typed: &str| {
            matching_snippets(&all, typed)
                .iter()
                .map(|s| s.prefix.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("f"), ["fn", "for", "Fmt"]);
        assert_eq!(names("FN"), ["fn"]);
        assert_eq!(names("fnn"), Vec::<String>::new());
        assert!(names("").is_empty());
    }
}
