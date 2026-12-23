//! Bridges simple completion lists to gpui-kit's editor completion menu.

use std::{ops::Range, rc::Rc};

use gpui_kit::{
    App, Result, Task, Window,
    component::input::{CompletionProvider, EditorState, Rope, RopeExt as _},
};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionResponse, CompletionTextEdit, Range as LspRange, TextEdit,
};

/// One item to show in an editor's completion popover.
pub struct EditorCompletion {
    pub label: String,
    pub insert: String,
    pub detail: String,
    pub replace: Range<usize>,
}

type ProviderFn = Rc<dyn Fn(&str, usize) -> Vec<EditorCompletion>>;

struct CallbackProvider(ProviderFn);

impl CompletionProvider for CallbackProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _trigger: CompletionContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let full = text.to_string();
        let items = (self.0)(&full, offset)
            .into_iter()
            .map(|c| {
                let start = text.offset_to_position(c.replace.start.min(text.len()));
                let end = text.offset_to_position(c.replace.end.min(text.len()));
                CompletionItem {
                    label: c.label,
                    detail: (!c.detail.is_empty()).then_some(c.detail),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                        range: LspRange::new(start, end),
                        new_text: c.insert,
                    })),
                    ..Default::default()
                }
            })
            .collect();
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, _offset: usize, new_text: &str, _cx: &mut App) -> bool {
        !new_text.is_empty()
            && new_text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/' | ':' | ' '))
    }
}

/// Installs or removes a completion callback on an editor.
pub fn set_editor_completions(
    editor: &mut EditorState,
    provider: Option<impl Fn(&str, usize) -> Vec<EditorCompletion> + 'static>,
) {
    editor.lsp_mut().completion_provider =
        provider.map(|f| Rc::new(CallbackProvider(Rc::new(f))) as Rc<dyn CompletionProvider>);
}
