//! what goes to the clipboard: what the pane with the focus shows, the
//! text selected in a field, or the request as a curl command

use curst_core::model::KeyValue;
use ratatui_textarea::TextArea;

use super::editor::text_of;
use super::{BodyField, BodyKind, Command, Focus, Outcome, RequestTab, ResponseTab, State, Table};

/// terminals may cut a copy longer than this
const LIMIT: usize = 100 * 1024;

impl State {
    /// what a copy takes from the pane with the focus, if it shows anything
    /// to copy: the footer's label, and the name a notice gives it
    pub(crate) fn copies(&self) -> Option<(&'static str, &'static str)> {
        let filled = |table: &Table| table.rows.iter().any(|row| row.enabled);

        match self.focus {
            Focus::Response => match self.outcome.as_ref()? {
                Outcome::Error(_) => Some(("copy error", "error")),
                Outcome::Response(_) => Some(match self.response_tab {
                    ResponseTab::Body => ("copy body", "response body"),
                    ResponseTab::Headers => ("copy headers", "response headers"),
                    ResponseTab::Timing => ("copy timing", "response timing"),
                    ResponseTab::Raw => ("copy raw", "raw response"),
                }),
            },
            Focus::Request => match self.request_tab {
                RequestTab::Params => filled(&self.params).then_some(("copy", "request params")),
                RequestTab::Headers => filled(&self.headers).then_some(("copy", "request headers")),
                RequestTab::Body => match self.body.kind {
                    BodyKind::None => false,
                    BodyKind::Json | BodyKind::Text => !self.body.text.is_empty(),
                    BodyKind::Form => filled(&self.body.form),
                }
                .then_some(("copy body", "request body")),
                RequestTab::Auth => self.auth_value().map(|_| ("copy value", "auth value")),
            },
            Focus::Sidebar | Focus::Method | Focus::Url => None,
        }
    }

    /// whether the field being edited has text selected that can be copied
    pub(crate) fn can_copy_selection(&self) -> bool {
        let fields = self.auth.fields();
        let cell = |table: &'_ Table| {
            table
                .editing
                .as_ref()
                .is_some_and(|(_, area)| has_selection(area))
        };

        match self.focus {
            Focus::Url => has_selection(&self.url),
            Focus::Request => match self.request_tab {
                RequestTab::Params => cell(&self.params),
                RequestTab::Headers => cell(&self.headers),
                RequestTab::Body if self.body.kind == BodyKind::Form => cell(&self.body.form),
                RequestTab::Body => match self.body.typing {
                    Some(BodyField::Text) => has_selection(&self.body.text),
                    Some(BodyField::ContentType) => has_selection(&self.body.content_type),
                    None => false,
                },
                RequestTab::Auth => {
                    self.auth.typing
                        && fields
                            .get(self.auth.selected)
                            .is_some_and(|(_, area)| has_selection(area))
                }
            },
            Focus::Sidebar | Focus::Method | Focus::Response => false,
        }
    }

    /// the selected auth field, unless it is empty or masked
    fn auth_value(&self) -> Option<String> {
        let fields = self.auth.fields();
        let (_, area) = fields.get(self.auth.selected)?;

        (area.mask_char().is_none() && !area.is_empty()).then(|| text_of(area))
    }

    /// what the request pane shows, with its templates unresolved
    fn request_text(&self) -> String {
        match self.request_tab {
            RequestTab::Params => lines(&self.params.pairs(), "="),
            RequestTab::Headers => lines(&self.headers.pairs(), ": "),
            RequestTab::Body if self.body.kind == BodyKind::Form => {
                lines(&self.body.form.pairs(), "=")
            }
            RequestTab::Body => text_of(&self.body.text),
            RequestTab::Auth => self.auth_value().unwrap_or_default(),
        }
    }
}

/// the pairs that are switched on, one to a line
fn lines(pairs: &[KeyValue], separator: &str) -> String {
    pairs
        .iter()
        .filter(|pair| pair.enabled)
        .map(|pair| format!("{}{separator}{}", pair.name, pair.value))
        .collect::<Vec<_>>()
        .join("\n")
}

/// copies what the pane with the focus shows, without borders or notes
pub(super) fn pane(state: &mut State) -> Vec<Command> {
    let Some((_, what)) = state.copies() else {
        state.notice = Some(
            if state.focus == Focus::Response {
                "there is no response to copy"
            } else {
                "there is nothing to copy here"
            }
            .into(),
        );

        return Vec::new();
    };

    let copied = match &state.outcome {
        Some(Outcome::Response(view)) if state.focus == Focus::Response => {
            view.copy(state.response_tab)
        }
        Some(Outcome::Error(message)) if state.focus == Focus::Response => {
            Ok((message.clone(), false))
        }
        _ => Ok((state.request_text(), false)),
    };

    match copied {
        Err(why) => {
            state.notice = Some(why.into());

            Vec::new()
        }
        Ok((text, cut)) => {
            let mut notice = format!("the {what} went to the clipboard");

            if cut {
                notice.push_str(", only the part kept in memory; save it for all of it");
            } else if text.len() > LIMIT {
                notice.push_str("; some terminals cut copies this long");
            }

            state.notice = Some(notice);

            vec![Command::Copy(text)]
        }
    }
}

fn has_selection(area: &TextArea<'static>) -> bool {
    area.mask_char().is_none()
        && area
            .selection_range()
            .is_some_and(|(start, end)| start != end)
}

fn selected(area: &TextArea<'static>) -> Option<String> {
    if !has_selection(area) {
        return None;
    }

    // copying ends the selection, so it is done on a copy of the field
    let mut area = area.clone();

    area.copy();

    Some(area.yank_text())
}

/// copies the text selected in the field being edited, never a masked one
pub(super) fn selection(state: &mut State) -> Vec<Command> {
    let Some(field) = state.field_mut() else {
        return Vec::new();
    };

    let copied = if field.mask_char().is_some() {
        Err("a hidden value cannot be copied")
    } else {
        selected(field).ok_or("no text is selected")
    };

    match copied {
        Err(why) => {
            state.notice = Some(why.into());

            Vec::new()
        }
        Ok(text) => {
            state.notice = Some("the selected text went to the clipboard".into());

            vec![Command::Copy(text)]
        }
    }
}

/// copies the request as a curl command, with `{{name}}` for every
/// variable, so no secret value goes with it
pub(super) fn curl(state: &mut State) -> Vec<Command> {
    state.notice =
        Some("the request went to the clipboard as curl, with variables as {{name}}".into());

    let request = state.with_inherited_auth(state.request());

    vec![Command::Copy(curst_core::curl::emit(&request))]
}
