//! which key does what: named actions bound to keys in layers, read from a
//! preset and the user's `config.toml`
//!
//! a key is looked up in the layers that apply where the focus is, the most
//! specific first; in a text field, a key no layer binds is typed. keys can
//! be sequences such as `g t`: the first key waits for the next, and a
//! sequence that goes nowhere is dropped, or typed in a text field

mod chord;
mod help;
mod hints;
mod presets;

use ratatui::crossterm::event::{KeyEvent, KeyEventKind};

pub(crate) use chord::{Chord, Sequence, label, parse_sequence};
pub(crate) use help::{Command as PaletteCommand, help_lines};
#[cfg(test)]
pub(crate) use help::{Row as HelpRow, Section as HelpSection};
pub(crate) use hints::{Hint, Hints};

use super::{Action, BodyField, Focus, Popup, RequestTab, State};
use curst_core::store::Backend;

/// a group of bindings that apply together
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Layer {
    /// everywhere, pop-ups included
    Always,

    /// wherever no pop-up is open
    Global,

    /// the panes, when nothing is being typed
    Panes,

    /// the arrows of the request and response panes
    PaneArrows,
    Url,
    Method,
    Sidebar,

    /// the sidebar while a range of rows is selected, tried before
    /// `Sidebar`
    SidebarSelection,
    Request,

    /// a one-line field of the request pane
    RequestTyping,

    /// the multi-line body
    BodyTyping,

    /// a cell of a table: a name, then its value
    TableTyping,

    /// sideways scrolling of the response, tried before the other keys
    ResponsePan,
    Response,
    Prompt,
    Passphrase,
    Confirm,
    Trust,
    Backend,
    Tabs,
    Settings,
    Approve,
    Environments,
    Variables,
    VariablesTyping,
    Help,
    Palette,
    Welcome,

    /// values for secrets, typed blind
    Fill,

    /// what a spec becomes, before it is imported
    SpecPreview,

    /// the specs of a folder, to choose one
    SpecChoice,

    /// whether to save changes before leaving them
    SaveQuestion,

    /// what a refresh found
    Review,

    /// a new request's name and where it goes
    SaveRequest,

    /// the settings of one collection
    CollectionSettings,

    /// the auth of a collection or folder, on its type
    AuthDialog,

    /// the auth of a collection or folder, on a field
    AuthTyping,

    /// a workflow running
    Run,

    /// a collection's workflows
    Workflows,

    /// a workflow being made or changed
    WorkflowEditor,

    /// a field of a workflow being typed in
    WorkflowTyping,

    /// the requests to choose a workflow step's from
    WorkflowPick,

    /// with the vim keymap, a field in normal mode
    VimNormal,

    /// with the vim keymap, a field being typed in
    VimInsert,

    /// with the vim keymap, the command line
    CommandLine,
}

impl Layer {
    pub(crate) const ALL: [Self; 45] = [
        Self::Always,
        Self::Global,
        Self::Panes,
        Self::PaneArrows,
        Self::Url,
        Self::Method,
        Self::Sidebar,
        Self::SidebarSelection,
        Self::Request,
        Self::RequestTyping,
        Self::BodyTyping,
        Self::TableTyping,
        Self::ResponsePan,
        Self::Response,
        Self::Prompt,
        Self::Passphrase,
        Self::Confirm,
        Self::Trust,
        Self::Backend,
        Self::Tabs,
        Self::Settings,
        Self::Approve,
        Self::Environments,
        Self::Variables,
        Self::VariablesTyping,
        Self::Help,
        Self::Palette,
        Self::Welcome,
        Self::Fill,
        Self::SpecPreview,
        Self::SpecChoice,
        Self::SaveQuestion,
        Self::Review,
        Self::SaveRequest,
        Self::CollectionSettings,
        Self::AuthDialog,
        Self::AuthTyping,
        Self::Run,
        Self::Workflows,
        Self::WorkflowEditor,
        Self::WorkflowTyping,
        Self::WorkflowPick,
        Self::VimNormal,
        Self::VimInsert,
        Self::CommandLine,
    ];

    /// the name used in `config.toml`, as in `"sidebar.rename" = "r"`
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Global => "global",
            Self::Panes => "panes",
            Self::PaneArrows => "pane-arrows",
            Self::Url => "url",
            Self::Method => "method",
            Self::Sidebar => "sidebar",
            Self::SidebarSelection => "sidebar-selection",
            Self::Request => "request",
            Self::RequestTyping => "request-typing",
            Self::BodyTyping => "body-typing",
            Self::TableTyping => "table-typing",
            Self::ResponsePan => "response-pan",
            Self::Response => "response",
            Self::Prompt => "prompt",
            Self::Passphrase => "passphrase",
            Self::Confirm => "confirm",
            Self::Trust => "trust",
            Self::Backend => "backend",
            Self::Tabs => "tabs",
            Self::Settings => "settings",
            Self::Approve => "approve",
            Self::Environments => "environments",
            Self::Variables => "variables",
            Self::VariablesTyping => "variables-typing",
            Self::Help => "help",
            Self::Palette => "palette",
            Self::Welcome => "welcome",
            Self::Fill => "fill-secrets",
            Self::SpecPreview => "spec-preview",
            Self::SpecChoice => "spec-choice",
            Self::SaveQuestion => "save-question",
            Self::Review => "refresh-review",
            Self::SaveRequest => "save-request",
            Self::CollectionSettings => "collection-settings",
            Self::AuthDialog => "auth",
            Self::AuthTyping => "auth-typing",
            Self::Run => "workflow-run",
            Self::Workflows => "workflows",
            Self::WorkflowEditor => "workflow-editor",
            Self::WorkflowTyping => "workflow-typing",
            Self::WorkflowPick => "workflow-pick",
            Self::VimNormal => "vim-normal",
            Self::VimInsert => "vim-insert",
            Self::CommandLine => "command-line",
        }
    }

    /// where the layer's keys work, for the help
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Always => "every screen",
            Self::Global => "the main screen",
            Self::Panes => "the panes, when not typing",
            Self::PaneArrows => "the request and response panes",
            Self::Url => "the URL",
            Self::Method => "the method",
            Self::Sidebar => "the sidebar",
            Self::SidebarSelection => "the sidebar with rows selected",
            Self::Request => "the request pane",
            Self::RequestTyping => "a request field being edited",
            Self::BodyTyping => "the body being edited",
            Self::TableTyping => "a table cell being edited",
            Self::ResponsePan => "the response, sideways",
            Self::Response => "the response pane",
            Self::Prompt => "a name prompt",
            Self::Passphrase => "the passphrase prompt",
            Self::Confirm => "a question",
            Self::Trust => "the trust question",
            Self::Backend => "the choice of secret store",
            Self::Tabs => "the tab list",
            Self::Settings => "the settings",
            Self::Approve => "the approval of a new host",
            Self::Environments => "the environments",
            Self::Variables => "the variables",
            Self::VariablesTyping => "a variable being edited",
            Self::Help => "this help",
            Self::Palette => "the command palette",
            Self::Welcome => "the welcome",
            Self::Fill => "the secrets to fill in",
            Self::SpecPreview => "the preview of a spec",
            Self::SpecChoice => "the specs of a folder",
            Self::SaveQuestion => "the question whether to save",
            Self::Review => "the review of a refresh",
            Self::SaveRequest => "the save dialog",
            Self::CollectionSettings => "the settings of a collection or folder",
            Self::AuthDialog => "the auth of a collection or folder",
            Self::AuthTyping => "an auth field being edited",
            Self::Run => "a workflow running",
            Self::Workflows => "the workflows of a collection",
            Self::WorkflowEditor => "a workflow being edited",
            Self::WorkflowTyping => "a workflow field being edited",
            Self::WorkflowPick => "the request of a workflow step",
            Self::VimNormal => "a field in normal mode (vim)",
            Self::VimInsert => "a field in insert mode (vim)",
            Self::CommandLine => "the command line (vim)",
        }
    }

    pub(crate) fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.name() == name)
    }
}

/// the action a name stands for, as used in presets and `config.toml`
pub(crate) fn action(name: &str) -> Option<Action> {
    let numbered = |prefix: &str| -> Option<usize> {
        let n: usize = name.strip_prefix(prefix)?.parse().ok()?;

        (1..=9).contains(&n).then(|| n - 1)
    };

    if name == "request.go-last" {
        return Some(Action::RequestAt(usize::MAX));
    }

    if let Some(index) = numbered("request.go-").filter(|i| *i < 8) {
        return Some(Action::RequestAt(index));
    }

    if let Some(index) = numbered("trust.moved-") {
        return Some(Action::Reattach(index));
    }

    if let Some(action) = sidebar_action(name) {
        return Some(action);
    }

    Some(match name {
        "quit" => Action::Quit,
        "send" => Action::Send,
        "save" => Action::Save,
        "cancel" => Action::Cancel,
        "focus.next" => Action::FocusNext,
        "focus.previous" => Action::FocusPrevious,
        "tab.next" => Action::NextTab,
        "tab.previous" => Action::PreviousTab,
        "method.next" => Action::NextMethod,
        "method.previous" => Action::PreviousMethod,
        "up" => Action::Up,
        "down" => Action::Down,
        "page-up" => Action::PageUp,
        "page-down" => Action::PageDown,
        "top" => Action::Top,
        "bottom" => Action::Bottom,
        "left" => Action::Left,
        "right" => Action::Right,
        "edit" => Action::Edit,
        "content-type" => Action::EditContentType,
        "stop-edit" => Action::StopEdit,
        "next-cell" => Action::NextCell,
        "row.add" => Action::AddRow,
        "row.delete" => Action::DeleteRow,
        "row.toggle" => Action::ToggleRow,
        "kind" => Action::CycleKind,
        "save-body" => Action::OpenSave,
        "follow" => Action::Follow,
        "environments" => Action::Environments,
        "settings" => Action::Settings,
        "make-secret" => Action::MakeSecret,
        "edit-body" => Action::EditBody,
        "tabs" => Action::Tabs,
        "request.new" => Action::NewTab,
        "request.close" => Action::CloseTab,
        "request.next" => Action::NextRequest,
        "request.previous" => Action::PreviousRequest,
        "leave-collection" => Action::LeaveCollection,
        "confirm" => Action::ConfirmPopup,
        "close" => Action::ClosePopup,
        "env.new" => Action::NewEnvironment,
        "env.rename" => Action::RenameEnvironment,
        "env.delete" => Action::DeleteEnvironment,
        "env.variables" => Action::EditVariables,
        "migrate" => Action::Migrate,
        "help" => Action::Help,
        "copy" => Action::Copy,
        "copy-selection" => Action::CopySelection,
        "select-all" => Action::SelectAll,
        "copy-curl" => Action::CopyCurl,
        "export" => Action::ExportCollection,
        "import" => Action::ImportCollection,
        "import-openapi" => Action::ImportSpec,
        "discard" => Action::Discard,
        "refresh-spec" => Action::RefreshSpec,
        "spec-source" => Action::ChangeSource,
        "collection-settings" => Action::CollectionSettings,
        "workflows" => Action::Workflows,
        "share-auth" => Action::ShareAuth,
        "command-line" => Action::CommandLine,
        "updates" => Action::ToggleUpdates,
        "postman" => Action::PostmanKey,
        _ if name.starts_with("vim.") => {
            return super::vim::Vim::named(&name["vim.".len()..]).map(Action::Vim);
        }
        _ if name.starts_with("pane.") => {
            return super::vim::Pane::named(&name["pane.".len()..]).map(Action::Pane);
        }
        "palette" => Action::Palette,
        "keys" => Action::NextKeys,
        "narrower" => Action::SidebarNarrower,
        "wider" => Action::SidebarWider,
        "theme" => Action::NextTheme,
        "backend.keychain" => Action::Choose(Backend::Keychain),
        "backend.file" => Action::Choose(Backend::EncryptedFile),
        _ => return None,
    })
}

/// the actions that change the collections in the sidebar
fn sidebar_action(name: &str) -> Option<Action> {
    Some(match name {
        "new-request" => Action::NewRequest,
        "new-folder" => Action::NewFolder,
        "new-collection" => Action::NewCollection,
        "rename" => Action::Rename,
        "delete" => Action::DeleteItem,
        "cut" => Action::Cut,
        "paste" => Action::Paste,
        "move-up" => Action::MoveUp,
        "move-down" => Action::MoveDown,
        "duplicate" => Action::Duplicate,
        "select-up" => Action::SelectUp,
        "select-down" => Action::SelectDown,
        "select" => Action::Select,
        "trust" => Action::Trust,
        _ => return None,
    })
}

/// one key, or sequence, bound to a named action in a layer
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Binding {
    pub(crate) layer: Layer,
    pub(crate) keys: Sequence,
    pub(crate) name: String,
}

/// every binding in force
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Keymap {
    bindings: Vec<Binding>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::standard()
    }
}

/// what a run of keys means in some layers
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Lookup {
    Exact(String),

    /// the start of a longer binding: wait for the next key
    Prefix,
    Nothing,
}

impl Keymap {
    fn from_table(table: &[presets::Row]) -> Self {
        let mut bindings = Vec::new();

        for (layer, name, keys) in table {
            for key in *keys {
                if let Ok(keys) = parse_sequence(key) {
                    bindings.push(Binding {
                        layer: *layer,
                        keys,
                        name: (*name).to_owned(),
                    });
                }
            }
        }

        Self { bindings }
    }

    /// the default keys
    pub(crate) fn standard() -> Self {
        Self::from_table(presets::STANDARD)
    }

    /// `standard` with the vim changes
    pub(crate) fn vim() -> Self {
        let mut keymap = Self::standard();

        for (layer, name, keys) in presets::VIM {
            let keys: Vec<Sequence> = keys.iter().filter_map(|k| parse_sequence(k).ok()).collect();

            keymap.replace(*layer, name, keys);
        }

        keymap
    }

    /// the keymap for a preset and the user's own bindings, with a warning
    /// for each binding that could not be used and each conflict
    pub(crate) fn from_settings(
        preset: Option<&str>,
        bindings: &[(String, Vec<String>)],
    ) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        let mut keymap = match preset {
            None | Some("standard") => Self::standard(),
            Some("vim") => Self::vim(),
            Some(other) => {
                warnings.push(format!(
                    "keys.preset {other:?} is not a preset; use \"standard\" or \"vim\""
                ));

                Self::standard()
            }
        };

        for (target, keys) in bindings {
            let found = target
                .split_once('.')
                .and_then(|(layer, name)| Some((Layer::named(layer)?, name)))
                .filter(|(_, name)| action(name).is_some());
            let Some((layer, name)) = found else {
                warnings.push(format!(
                    "keys.bindings: {target:?} is not a layer and an action, such as \"global.send\""
                ));

                continue;
            };

            let mut sequences = Vec::new();

            for key in keys {
                match parse_sequence(key) {
                    Ok(sequence) => sequences.push(sequence),
                    Err(err) => warnings.push(format!("keys.bindings.{target}: {err}")),
                }
            }

            keymap.replace(layer, name, sequences);
        }

        warnings.extend(keymap.conflicts());

        (keymap, warnings)
    }

    /// binds `name` in `layer` to exactly `keys`, none unbinding it
    fn replace(&mut self, layer: Layer, name: &str, keys: Vec<Sequence>) {
        self.bindings
            .retain(|b| !(b.layer == layer && b.name == name));
        self.bindings.extend(keys.into_iter().map(|keys| Binding {
            layer,
            keys,
            name: name.to_owned(),
        }));
    }

    /// what `keys` mean in `layers`, the first layer first; a complete
    /// binding wins over a longer one that starts the same way
    pub(crate) fn lookup(&self, layers: &[Layer], keys: &[Chord]) -> Lookup {
        let mut prefix = false;

        for layer in layers {
            for binding in self.bindings.iter().filter(|b| b.layer == *layer) {
                if binding.keys == keys {
                    return Lookup::Exact(binding.name.clone());
                }

                prefix |= binding.keys.len() > keys.len() && binding.keys.starts_with(keys);
            }
        }

        if prefix {
            Lookup::Prefix
        } else {
            Lookup::Nothing
        }
    }

    /// keys bound to two different actions in the same layer, or that
    /// start a longer binding there, so the longer one can never be reached
    pub(crate) fn conflicts(&self) -> Vec<String> {
        let mut found = Vec::new();

        for (index, a) in self.bindings.iter().enumerate() {
            for b in &self.bindings[index + 1..] {
                if a.layer != b.layer || a.name == b.name {
                    continue;
                }

                let shadows = b.keys.len() > a.keys.len() && b.keys.starts_with(&a.keys)
                    || a.keys.len() > b.keys.len() && a.keys.starts_with(&b.keys);

                if a.keys == b.keys || shadows {
                    found.push(format!(
                        "{}: {} is bound to both {} and {}",
                        a.layer.name(),
                        label(&a.keys).min(label(&b.keys)),
                        a.name,
                        b.name
                    ));
                }
            }
        }

        found
    }

    /// the first key bound to `name` in `layer`, as shown to the user
    pub(crate) fn key_for(&self, layer: Layer, name: &str) -> Option<String> {
        self.bindings
            .iter()
            .find(|b| b.layer == layer && b.name == name)
            .map(|b| label(&b.keys))
    }
}

/// the layers that apply where the focus is, the most specific first, and
/// whether unbound keys are typed into a field
pub(crate) fn layers(state: &State) -> (Vec<Layer>, bool) {
    use Layer as L;

    if let Some(popup) = &state.popup {
        let (layer, text) = match popup {
            Popup::Prompt { .. } => (L::Prompt, true),
            Popup::Passphrase { .. } => (L::Passphrase, true),
            Popup::Confirm { .. } => (L::Confirm, false),
            Popup::Trust { .. } => (L::Trust, false),
            Popup::ChooseBackend => (L::Backend, false),
            Popup::Tabs { .. } => (L::Tabs, false),
            Popup::Settings => (L::Settings, false),
            Popup::Approve(_) => (L::Approve, false),
            Popup::Environments { .. } => (L::Environments, false),
            Popup::Variables(editor) if editor.editing() => (L::VariablesTyping, true),
            Popup::Variables(_) => (L::Variables, false),
            Popup::Help { .. } => (L::Help, false),
            Popup::Palette(_) => (L::Palette, true),
            Popup::Welcome { .. } => (L::Welcome, false),
            Popup::Fill(_) => (L::Fill, true),
            Popup::SpecPreview(_) => (L::SpecPreview, false),
            Popup::SpecChoice { .. } => (L::SpecChoice, false),
            Popup::SaveVariables { .. } => (L::SaveQuestion, false),
            Popup::Review(_) => (L::Review, false),
            Popup::SaveRequest(dialog) => (L::SaveRequest, !dialog.picking),
            Popup::CollectionSettings { .. } => (L::CollectionSettings, false),
            Popup::Auth(dialog) if dialog.row > 0 => (L::AuthTyping, true),
            Popup::Auth(_) => (L::AuthDialog, false),
            Popup::Run => (L::Run, false),
            Popup::CommandLine(_) => (L::CommandLine, true),
            Popup::Workflows { .. } => (L::Workflows, false),
            Popup::WorkflowEditor(editor) if editor.picking.is_some() => (L::WorkflowPick, false),
            Popup::WorkflowEditor(editor) if editor.current().typing() => (L::WorkflowTyping, true),
            Popup::WorkflowEditor(_) => (L::WorkflowEditor, false),
        };

        return (vec![L::Always, layer], text);
    }

    let (mut layers, mut text) = match state.focus {
        Focus::Url => (vec![L::Always, L::Url, L::Global], true),
        Focus::Request if state.request_typing() => {
            let body =
                state.request_tab == RequestTab::Body && state.body.typing == Some(BodyField::Text);
            let layer = if body {
                L::BodyTyping
            } else if state.editing_column().is_some() {
                L::TableTyping
            } else {
                L::RequestTyping
            };

            (vec![L::Always, layer, L::Global], true)
        }
        Focus::Sidebar if state.sidebar.anchor.is_some() => (
            vec![
                L::Always,
                L::SidebarSelection,
                L::Sidebar,
                L::Panes,
                L::Global,
            ],
            false,
        ),
        Focus::Sidebar => (vec![L::Always, L::Sidebar, L::Panes, L::Global], false),
        Focus::Method => (vec![L::Always, L::Method, L::Panes, L::Global], false),
        Focus::Request => (
            vec![L::Always, L::Request, L::Panes, L::PaneArrows, L::Global],
            false,
        ),
        Focus::Response => (
            vec![
                L::Always,
                L::ResponsePan,
                L::Panes,
                L::PaneArrows,
                L::Response,
                L::Global,
            ],
            false,
        ),
    };

    // with the vim keymap a field types only in insert mode; in normal
    // mode its keys move around and change the text
    if state.vim() && state.in_field() {
        if state.vim_insert {
            layers.insert(1, L::VimInsert);
        } else {
            layers.insert(1, L::VimNormal);
            text = false;
        }
    }

    (layers, text)
}

/// the actions a key press stands for: usually one, none for an unbound
/// key, and more when a sequence that went nowhere is replayed
impl State {
    /// the start of a key sequence typed so far, such as `g`, for the
    /// footer to show while the next key is awaited
    pub(crate) fn pending_label(&self) -> Option<String> {
        let chords: Vec<Chord> = self
            .pending_keys
            .iter()
            .map(|k| Chord::from_event(*k))
            .collect();

        (!chords.is_empty()).then(|| label(&chords))
    }

    /// the key for an action in `layer`, to name in a message; an unbound
    /// action is named by its config name instead
    pub(crate) fn key(&self, layer: Layer, name: &str) -> String {
        self.keymap
            .key_for(layer, name)
            .unwrap_or_else(|| format!("{}.{name} (unbound)", layer.name()))
    }
}

pub(crate) fn action_for(state: &State, key: KeyEvent) -> Vec<Action> {
    if key.kind == KeyEventKind::Release {
        return Vec::new();
    }

    let (layers, text) = layers(state);
    let keymap = &state.keymap;
    let mut keys: Vec<Chord> = state
        .pending_keys
        .iter()
        .map(|k| Chord::from_event(*k))
        .collect();

    let chord = Chord::from_event(key);

    // an unbound Cmd shortcut is not text
    let typed = text && !chord.cmd;

    keys.push(chord);

    match keymap.lookup(&layers, &keys) {
        Lookup::Exact(name) => action(&name).into_iter().collect(),
        Lookup::Prefix => vec![Action::Pending(key)],
        Lookup::Nothing if state.pending_keys.is_empty() => {
            if typed {
                vec![Action::Type(key)]
            } else {
                Vec::new()
            }
        }

        // the sequence went nowhere: in a text field its keys are typed,
        // elsewhere they are dropped, and this key counts on its own
        Lookup::Nothing => {
            let mut actions = vec![Action::ClearPending];

            if text {
                actions.extend(state.pending_keys.iter().map(|k| Action::Type(*k)));
            }

            match keymap.lookup(&layers, &[chord]) {
                Lookup::Exact(name) => actions.extend(action(&name)),
                Lookup::Prefix => actions.push(Action::Pending(key)),
                Lookup::Nothing if typed => actions.push(Action::Type(key)),
                Lookup::Nothing => {}
            }

            actions
        }
    }
}

#[cfg(test)]
mod tests;
