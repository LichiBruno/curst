mod autosave;
mod collection;
mod command;
mod editor;
mod fill;
mod keymap;
mod mouse;
mod palette;
mod popup;
mod preferences;
mod refresh;
mod request;
mod save;
mod send;
mod sidebar;
mod spec;
mod tabs;
mod updates;
mod view_model;
mod vim;
mod workflow;
mod workflow_editor;
mod workspace;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;

use curst_core::http::{HttpError, Response};
use curst_core::model::{Auth, EnvId, Environment, LocalId, Method, Request, Variable};
use curst_core::secrets::{Approval, Secret, SecretKey, SecretScope};
use curst_core::store::Backend;
use ratatui::crossterm::event::KeyEvent;
use ratatui_textarea::TextArea;

pub(crate) use collection::{AuthDialog, Row as CollectionRow, auth_of};
pub(crate) use editor::{AuthEditor, AuthKind, BodyEditor, BodyField, BodyKind, Column, Table};
#[cfg(test)]
pub(crate) use editor::{body_text, text_of as editor_text};
pub(crate) use fill::Fill;
#[cfg(test)]
pub(crate) use keymap::{HelpRow, HelpSection};
pub(crate) use keymap::{Hint, Hints, Keymap, Layer, action_for, help_lines};
pub(crate) use mouse::{Cell as RowCell, Field, Target, mouse_actions, mouse_acts};
pub(crate) use palette::{Entry, Palette};
pub(crate) use popup::{Pending, Popup, Purpose, VarTab, VariablesEditor};
pub(crate) use preferences::{AUTOMATIC_SIDEBAR, PRESETS, Step, known_themes};
pub(crate) use refresh::{Kind as ReviewKind, Review};
pub(crate) use save::SaveDialog;
pub(crate) use spec::{
    Found as SpecFound, Kind as SpecKind, Preview as SpecPreview, has_postman_key, is_url,
};
pub(crate) use view_model::{ResponseView, display, skip_columns};
pub(crate) use workflow::StepState;
pub(crate) use workflow_editor::{Row as WorkflowRow, WorkflowEditor};
pub(crate) use workspace::{NodeKey, RowKind, Sidebar, Workspace, rows};

#[cfg(test)]
pub(crate) use workspace::tests::sample;

use editor::single_line;

const URL_PLACEHOLDER: &str = "https://example.com/api, then Enter to send";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Focus {
    Sidebar,
    Method,
    #[default]
    Url,
    Request,
    Response,
}

impl Focus {
    const ORDER: [Self; 5] = [
        Self::Sidebar,
        Self::Method,
        Self::Url,
        Self::Request,
        Self::Response,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RequestTab {
    #[default]
    Params,
    Headers,
    Body,
    Auth,
}

impl RequestTab {
    pub(crate) const ALL: [Self; 4] = [Self::Params, Self::Headers, Self::Body, Self::Auth];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Params => "Params",
            Self::Headers => "Headers",
            Self::Body => "Body",
            Self::Auth => "Auth",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ResponseTab {
    #[default]
    Body,
    Headers,
    Timing,
    Raw,
}

impl ResponseTab {
    pub(crate) const ALL: [Self; 4] = [Self::Body, Self::Headers, Self::Timing, Self::Raw];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Body => "Body",
            Self::Headers => "Headers",
            Self::Timing => "Timing",
            Self::Raw => "Raw",
        }
    }
}

fn step<T: Copy + PartialEq>(all: &[T], current: T, forward: bool) -> T {
    let index = all.iter().position(|t| *t == current).unwrap_or(0);
    let next = if forward {
        (index + 1) % all.len()
    } else {
        (index + all.len() - 1) % all.len()
    };

    all.get(next).copied().unwrap_or(current)
}

#[derive(Debug)]
pub(crate) enum Outcome {
    Response(Box<ResponseView>),
    Error(String),
}

/// what the secret store needs before it can be used
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Locked {
    /// a choice between the keychain and the encrypted file
    Backend,

    /// the passphrase of the encrypted file; `new` when the file does not
    /// exist yet, so the passphrase is asked twice
    Passphrase { new: bool, error: Option<String> },

    /// the store cannot be opened
    Failed(String),
}

/// work held back until the secret store is open or an origin approved
#[derive(Debug)]
pub(crate) struct Waiting {
    pub(crate) id: u64,
    pub(crate) then: Then,
}

#[derive(Debug)]
pub(crate) enum Then {
    /// a request, as typed, its templates unresolved
    Send(send::Outgoing),

    /// the step of the workflow running
    Workflow,

    /// the values a workflow step kept, stored before the files that name
    /// them, and before the next step
    Kept {
        changes: Vec<SecretChange>,
        files: Vec<Command>,
    },

    /// a spec to fetch, its source's templates unresolved
    Spec(spec::Job),

    /// secret changes, and the file writes that follow them once they
    /// succeed, and a request to send after
    Save {
        changes: Vec<SecretChange>,
        files: Vec<Command>,
        send: Option<send::Outgoing>,
        fetch: Option<Box<spec::Job>>,
    },

    /// moving every secret to another backend
    Migrate {
        to: Backend,
        passphrase: Option<Secret>,
    },

    /// a secret turning back into a plain variable: the editor waits, out
    /// of sight, for the value to come from the store
    Reveal {
        editor: Box<popup::VariablesEditor>,
        key: SecretKey,
    },
}

/// one change to the secret store
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SecretChange {
    Set(SecretKey, Secret),
    Rename(SecretKey, SecretKey),
    Delete(SecretKey),
    DeleteScope(SecretScope),
}

/// the saved request the editor holds
#[derive(Debug)]
pub(crate) struct OpenRequest {
    pub(crate) key: NodeKey,
    pub(crate) name: String,

    /// the editor's request right after loading or saving
    baseline: Request,

    /// what a save without asking last tried to write, so one that failed
    /// is not tried again until the request changes
    tried: Option<Request>,
}

#[derive(Debug)]
pub(crate) struct State {
    pub(crate) should_quit: bool,
    pub(crate) focus: Focus,
    pub(crate) method: Method,
    pub(crate) url: TextArea<'static>,
    pub(crate) request_tab: RequestTab,
    pub(crate) params: Table,
    pub(crate) headers: Table,
    pub(crate) body: BodyEditor,
    pub(crate) auth: AuthEditor,
    pub(crate) response_tab: ResponseTab,
    pub(crate) outcome: Option<Outcome>,
    pub(crate) scroll: usize,

    /// the first character shown of every response line
    pub(crate) column: usize,

    /// rows the response pane showed in the last frame, recorded by the view
    /// so scrolling stops at the last full page
    pub(crate) response_height: Cell<usize>,

    /// columns the response pane showed in the last frame, recorded by the
    /// view so sideways scrolling stops at the longest line
    pub(crate) response_width: Cell<usize>,

    /// what the last frame drew where, for the mouse
    pub(crate) regions: RefCell<Vec<mouse::Region>>,

    /// the spec being fetched from a URL, if one is
    pub(crate) spec_fetch: Option<u64>,

    /// whether to quit once the variables being saved are
    pub(crate) quit_when_saved: bool,

    /// saves made on quitting still to report, curst quitting after the
    /// last of them
    pub(crate) quit_after_saves: usize,

    /// with the vim keymap, whether the field with the focus types the
    /// keys; in normal mode they move around and change its text
    pub(crate) vim_insert: bool,

    /// whether to look for new versions once a day; `None` until asked
    pub(crate) check_updates: Option<bool>,

    /// a newer version, as told, with how to get it
    pub(crate) newer: Option<String>,

    /// the request whose tab closes once its save without asking is done
    pub(crate) close_after_save: Option<NodeKey>,

    /// a spec being loaded again to refresh a collection, if one is
    pub(crate) refresh_fetch: Option<u64>,

    /// the last spec fetch sent, kept in case its host must be approved
    pub(crate) spec_job: Option<(u64, spec::Job)>,

    /// what follows a refresh once it is written
    pub(crate) refreshing: refresh::Refreshing,
    pub(crate) in_flight: Option<u64>,
    pub(crate) notice: Option<String>,
    pub(crate) collections: Vec<Workspace>,
    pub(crate) globals: Vec<Variable>,
    pub(crate) sidebar: Sidebar,
    pub(crate) open: Option<OpenRequest>,
    pub(crate) popup: Option<Popup>,

    /// collections whose folder has gone, offered when a new folder is
    /// trusted, so it can take over their secrets
    pub(crate) orphans: Vec<(LocalId, PathBuf)>,

    /// secret values fetched this session; `None` for a secret with no
    /// value in the store
    pub(crate) secret_values: HashMap<SecretKey, Option<Secret>>,
    pub(crate) waiting: Option<Waiting>,

    /// the workflow being run, kept after it ends to show how it went
    pub(crate) run: Option<workflow::Run>,

    /// the last request sent, as typed, for following a stopped redirect
    pub(crate) last_sent: Option<send::Outgoing>,

    /// where secrets are kept, `None` until the user picks
    pub(crate) backend: Option<Backend>,

    /// the collection the active tab belongs to: the one its saved request
    /// is in; `None` for a request outside any collection, which only global
    /// variables reach
    pub(crate) collection: Option<LocalId>,

    /// the tabs that are not active, in order, and where the active one sits
    /// among them
    pub(crate) others: Vec<tabs::Parked>,
    pub(crate) active_tab: usize,

    /// which key does what
    pub(crate) keymap: Keymap,

    /// the colors
    pub(crate) theme: crate::theme::Theme,

    /// the keymap preset in use, and the user's own bindings that go on
    /// top of any preset
    pub(crate) keys_preset: String,
    pub(crate) key_bindings: Vec<(String, Vec<String>)>,

    /// every theme that can be chosen
    pub(crate) themes: Vec<crate::theme::Theme>,

    /// the most columns the sidebar takes; `None` sizes it to the terminal
    pub(crate) sidebar_width: Option<u16>,

    /// the keys of a sequence pressed so far, such as the `g` of `g t`
    pub(crate) pending_keys: Vec<KeyEvent>,
    next_id: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            should_quit: false,
            focus: Focus::default(),
            method: Method::default(),
            url: single_line("", URL_PLACEHOLDER),
            request_tab: RequestTab::default(),
            params: Table::default(),
            headers: Table::default(),
            body: BodyEditor::default(),
            auth: AuthEditor::default(),
            response_tab: ResponseTab::default(),
            outcome: None,
            scroll: 0,
            column: 0,
            response_height: Cell::new(PAGE),
            response_width: Cell::new(0),
            regions: RefCell::new(Vec::new()),
            spec_fetch: None,
            quit_when_saved: false,
            quit_after_saves: 0,
            vim_insert: false,
            check_updates: None,
            newer: None,
            close_after_save: None,
            refresh_fetch: None,
            spec_job: None,
            refreshing: refresh::Refreshing::default(),
            in_flight: None,
            notice: None,
            collections: Vec::new(),
            globals: Vec::new(),
            sidebar: Sidebar::default(),
            open: None,
            popup: None,
            orphans: Vec::new(),
            secret_values: HashMap::new(),
            waiting: None,
            run: None,
            last_sent: None,
            backend: None,
            collection: None,
            others: Vec::new(),
            active_tab: 0,
            keymap: Keymap::standard(),
            theme: crate::theme::Theme::dark(),
            keys_preset: "standard".into(),
            key_bindings: Vec::new(),
            themes: preferences::known_themes(Vec::new()),
            sidebar_width: None,
            pending_keys: Vec::new(),
            next_id: 0,
        }
    }
}

impl State {
    pub(crate) fn workspace(&self, id: &LocalId) -> Option<&Workspace> {
        self.collections.iter().find(|w| w.id == *id)
    }

    fn workspace_mut(&mut self, id: &LocalId) -> Option<&mut Workspace> {
        self.collections.iter_mut().find(|w| w.id == *id)
    }

    /// the collection whose variables and environment apply: the active
    /// tab's, never just the one selected in the sidebar
    pub(crate) fn current_workspace(&self) -> Option<&Workspace> {
        self.workspace(self.collection.as_ref()?)
    }

    /// the auth the active tab's request inherits, and the folder or
    /// collection it comes from; none outside a collection
    pub(crate) fn inherited_auth(&self) -> Option<(Auth, String)> {
        let workspace = self.current_workspace()?;
        let parent = self
            .open
            .as_ref()
            .filter(|open| open.key.collection == workspace.id)
            .map_or(&[][..], |open| {
                &open.key.path[..open.key.path.len().saturating_sub(1)]
            });

        Some(workspace.collection.inherited_auth(parent))
    }

    /// `request` with the auth it inherits in place of inheriting
    pub(crate) fn with_inherited_auth(&self, mut request: Request) -> Request {
        // an untrusted collection lends nothing, its auth included
        let trusted = self.current_workspace().is_some_and(|w| w.trusted);

        if request.auth == Auth::Inherit {
            request.auth = self
                .inherited_auth()
                .filter(|_| trusted)
                .map_or(Auth::None, |(auth, _)| auth);
        }

        request
    }

    /// the collection the environment picker works on: the active tab's,
    /// otherwise the one selected in the sidebar
    fn picked_workspace(&self) -> Option<&Workspace> {
        self.current_workspace().or_else(|| {
            let selected = self.sidebar.selected.as_ref()?;

            self.workspace(&selected.collection)
        })
    }

    fn response_line_count(&self) -> usize {
        match &self.outcome {
            Some(Outcome::Response(view)) => view.lines(self.response_tab).len(),
            Some(Outcome::Error(_)) | None => 0,
        }
    }

    /// how far the response can scroll sideways before the longest line of
    /// the tab ends
    pub(crate) fn last_column(&self) -> usize {
        match &self.outcome {
            Some(Outcome::Response(view)) => view
                .width(self.response_tab)
                .saturating_sub(self.response_width.get()),
            Some(Outcome::Error(_)) | None => 0,
        }
    }

    fn reset_scroll(&mut self) {
        self.scroll = 0;
        self.column = 0;
    }
}

#[derive(Debug)]
pub(crate) enum Action {
    /// a pause after the user's last key or click
    Idle,
    Quit,

    /// the settings of the selected collection
    CollectionSettings,

    /// with the vim keys, the command line at the bottom
    CommandLine,

    /// turns looking for new versions on or off
    ToggleUpdates,

    /// asks for the Postman API key, kept as a global secret
    PostmanKey,

    /// a newer version is out, as told, with how to get it
    UpdateFound(String),

    /// a vim key in a field
    Vim(vim::Vim),

    /// moves the focus to the pane in a direction
    Pane(vim::Pane),

    /// the workflows of the selected collection
    Workflows,

    /// the active request's auth becomes its collection's, for every
    /// request to inherit
    ShareAuth,

    /// runs a collection's workflow
    RunWorkflow {
        collection: LocalId,
        index: usize,
    },

    /// the answer to a workflow step
    StepAnswered {
        id: u64,
        result: Box<Result<Response, HttpError>>,
    },

    /// a workflow step waits for its secrets to be approved
    StepNeedsApproval {
        id: u64,
        approval: Box<Approval>,
    },
    Send,
    Cancel,
    Save,
    FocusNext,
    FocusPrevious,
    NextTab,
    PreviousTab,
    NextMethod,
    PreviousMethod,
    Up,
    Down,
    PageUp,
    PageDown,
    Top,
    Bottom,
    Left,
    Right,
    Edit,
    EditContentType,
    StopEdit,
    NextCell,
    AddRow,
    DeleteRow,
    ToggleRow,
    CycleKind,
    Type(KeyEvent),

    /// a key that starts a sequence, kept until the sequence completes
    Pending(KeyEvent),

    /// a sequence that went nowhere is dropped
    ClearPending,
    OpenSave,
    NewRequest,
    NewFolder,
    NewCollection,
    Rename,
    DeleteItem,
    Cut,
    Paste,
    MoveUp,
    MoveDown,

    /// copies the selected rows next to themselves
    Duplicate,

    /// moves the selection, the row it leaves staying selected
    SelectUp,
    SelectDown,

    /// starts or ends a range of selected rows
    Select,
    Trust,

    /// trust a new folder and give it the secrets of orphan number n
    Reattach(usize),
    Follow,
    Choose(Backend),
    Environments,
    EditVariables,
    NewEnvironment,
    RenameEnvironment,
    DeleteEnvironment,
    ClosePopup,
    ConfirmPopup,
    Responded {
        id: u64,
        result: Box<Result<ResponseView, HttpError>>,
    },
    Saved(Result<PathBuf, String>),
    Loaded {
        collections: Vec<Workspace>,
        globals: Vec<Variable>,
        problems: Vec<String>,
        orphans: Vec<(LocalId, PathBuf)>,
    },
    Trusted {
        previous: LocalId,
        result: Result<Box<Workspace>, String>,
    },
    SecretsLoaded {
        id: u64,
        values: Vec<(SecretKey, Option<Secret>)>,
    },
    SecretsLocked {
        id: Option<u64>,
        locked: Locked,
    },
    Unlocked,
    BackendChosen(Result<Backend, String>),
    NeedsApproval {
        id: u64,
        approval: Box<Approval>,
    },
    Approved {
        id: u64,
        result: Result<(), String>,
    },
    SecretsChanged {
        id: u64,
        result: Result<(), String>,
    },
    MakeSecret,
    NewTab,
    CloseTab,
    LeaveCollection,
    NextRequest,
    PreviousRequest,

    /// the tab at this position; past the end, the last one
    RequestAt(usize),

    /// opens the tab switcher
    Tabs,
    Settings,
    Help,
    Palette,

    /// leaves without saving, in a question that offers to save
    Discard,

    /// the settings' next keymap preset, or theme
    NextKeys,
    NextTheme,

    /// a narrower or wider sidebar
    SidebarNarrower,
    SidebarWider,

    /// the first-run welcome
    Welcome,

    /// what a mouse click or the wheel asks for
    FocusOn(Focus),

    /// the tab at this position of the focused pane, or of the pop-up
    ShowTab(usize),

    /// the row, or the item of a pop-up's list, at this position
    Pick(usize),

    /// edits a cell of the selected row
    EditCell(Column),
    SelectNode(NodeKey),

    /// puts the cursor of a text field where it was clicked, counted from
    /// the field's top left corner
    Place {
        field: Field,
        row: u16,
        col: u16,
    },

    /// scrolls the response by lines, up when negative, wherever the focus is
    ScrollResponse(isize),

    /// text pasted into the terminal
    PasteText(String),

    /// copies the response tab's content, or the request as a curl command
    CopyResponse,
    CopyCurl,

    /// a collection to a bundle file, or a bundle file to a collection
    ExportCollection,
    ImportCollection,
    Exported(Result<PathBuf, String>),
    Imported(Result<(Box<Workspace>, Vec<String>), String>),

    /// an `OpenAPI` spec, from a file, folder or URL
    ImportSpec,
    SpecRead(Result<spec::Found, String>),
    SpecFetched {
        id: u64,
        result: Result<Box<spec::Preview>, String>,
    },

    /// a collection refreshed from its spec, and where its spec is
    RefreshSpec,
    ChangeSource,
    SpecNeedsApproval {
        id: u64,
        approval: Box<Approval>,
    },
    SpecLoaded {
        id: u64,
        collection: LocalId,
        result:
            Result<Box<curst_core::openapi::Converted>, curst_core::openapi::refresh::LoadError>,
    },
    Migrate,
    Migrated {
        id: u64,
        result: Result<(Backend, usize), String>,
    },
    BackendKnown(Option<Backend>),
    EditBody,
    BodyEdited(Result<String, String>),
    Stored {
        collection: LocalId,
        result: Result<Box<Stored>, String>,
    },
    CollectionAdded(Result<Box<Workspace>, String>),
    GlobalsSaved(Result<Vec<Variable>, String>),
    Notice(String),
}

impl Action {
    /// the action for a finished request; preparing the view is the slow
    /// part of a large response, so the worker thread calls this
    pub(crate) fn responded(id: u64, result: Result<Response, HttpError>) -> Self {
        Self::Responded {
            id,
            result: Box::new(result.map(ResponseView::new)),
        }
    }
}

/// a collection after a change was written, reloaded from disk
#[derive(Debug, Default)]
pub(crate) struct Stored {
    /// the collection, `None` once it is deleted
    pub(crate) workspace: Option<Workspace>,

    /// an item that was renamed or moved, from where to where
    pub(crate) moved: Option<(NodeKey, NodeKey)>,

    /// a new item, to select in the sidebar
    pub(crate) created: Option<NodeKey>,

    /// a request saved for the first time, which the editor now holds,
    /// and what was written
    pub(crate) opened: Option<(NodeKey, Request)>,

    /// a request saved over, and what was written; keys typed since then
    /// still count as unsaved
    pub(crate) saved: Option<(NodeKey, Request)>,

    /// whether the save was one made without asking, which says nothing
    pub(crate) quiet: bool,

    /// files that could not be read
    pub(crate) problems: Vec<String>,
}

/// a change to one collection, run by the runtime
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    CreateRequest {
        parent: Vec<String>,
        name: String,
        request: Request,

        /// whether the editor now holds this request
        open: bool,
    },
    SaveRequest {
        path: Vec<String>,
        request: Request,

        /// saved without asking, so nothing is said about it
        quiet: bool,
    },
    CreateFolder {
        parent: Vec<String>,
        name: String,
    },
    Rename {
        path: Vec<String>,
        name: String,
    },
    Move {
        path: Vec<String>,
        parent: Vec<String>,
    },
    Reorder {
        path: Vec<String>,
        index: usize,
    },
    Delete {
        path: Vec<String>,
    },

    /// copies each item next to itself; one that fails does not stop the rest
    Duplicate {
        paths: Vec<Vec<String>>,
    },

    /// deletes each item; one that fails does not stop the rest
    DeleteMany {
        paths: Vec<Vec<String>>,
    },
    RenameCollection(String),
    DeleteCollection,

    SaveWorkflows(Vec<curst_core::model::Workflow>),

    /// every request inherits its auth from now on, the collection's set to
    /// `auth` first when there is one
    InheritAuth {
        auth: Option<Auth>,
    },

    /// the auth the collection, for an empty path, or a folder passes on
    SaveAuth {
        path: Vec<String>,
        auth: Auth,
    },
    SaveVariables(Vec<Variable>),
    CreateEnvironment(String),
    SaveEnvironment(Environment),
    RenameEnvironment {
        id: EnvId,
        name: String,
    },
    DeleteEnvironment(EnvId),

    /// the endpoints a refresh offered that the user chose
    ApplyRefresh {
        plan: Box<curst_core::openapi::refresh::Plan>,
        choices: curst_core::openapi::refresh::Choices,
    },

    /// where the collection's spec is
    SetSource(curst_core::model::Source),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Send {
        id: u64,
        request: Request,

        /// the secrets the request carries; the runtime checks they are
        /// approved for its origin, and keeps redirects within approved ones
        secrets: Vec<SecretKey>,
    },

    /// a workflow step's request, sent like any other but answered apart,
    /// never into a tab
    SendStep {
        id: u64,
        request: Request,
        secrets: Vec<SecretKey>,
    },
    CancelStep,
    LoadSecrets {
        id: u64,
        keys: Vec<SecretKey>,
    },
    Unlock(Secret),
    ChooseBackend(Backend),
    Approve {
        id: u64,
        keys: Vec<SecretKey>,
        origin: String,
    },
    ChangeSecrets {
        id: u64,
        changes: Vec<SecretChange>,
    },
    Migrate {
        id: u64,
        to: Backend,
        passphrase: Option<Secret>,
    },

    /// opens the body in the user's editor; the runtime does it, since the
    /// terminal has to be handed over
    EditBody {
        text: String,
        extension: &'static str,
    },
    Cancel,
    SaveBody(PathBuf),
    Store {
        collection: LocalId,
        change: Change,
    },
    CreateCollection(String),
    SaveGlobals(Vec<Variable>),
    Trust {
        collection: LocalId,
        reattach: Option<LocalId>,
    },
    SetAutoSave {
        collection: LocalId,
        on: bool,
    },
    SetActiveEnvironment {
        collection: LocalId,
        environment: Option<EnvId>,
    },

    /// puts text on the clipboard, through the terminal
    Copy(String),

    /// writes a collection to a new bundle file
    ExportBundle {
        collection: LocalId,
        path: PathBuf,
    },

    /// makes a new collection from a bundle file
    ImportBundle(PathBuf),

    /// reads and converts the spec in a file, or in a folder, the one
    /// picked there when it has several
    ReadSpec {
        location: String,
        picked: Option<String>,
    },

    /// finds the spec at a URL and converts it, in the background; the
    /// headers go only to the URL's own origin, and `source` is what the
    /// collection keeps, its credentials as `{{variables}}`
    FetchSpec {
        id: u64,
        url: String,
        headers: Vec<curst_core::model::KeyValue>,
        secrets: Vec<SecretKey>,
        source: curst_core::model::Source,
        kind: spec::Kind,
    },

    /// loads a collection's spec again from its source, its templates
    /// resolved, in the background
    LoadSpec {
        id: u64,
        collection: LocalId,
        source: curst_core::model::Source,
        secrets: Vec<SecretKey>,
    },

    /// makes a new collection from a previewed spec
    ImportSpec(Box<spec::Preview>),

    /// writes how wide the sidebar is at most to `config.toml`
    SaveSidebarWidth(u16),

    /// writes whether to look for new versions to `config.toml`
    SaveCheckUpdates(bool),

    /// looks for a new version, at most once a day
    CheckUpdates,

    /// writes the keymap preset, the theme or both to `config.toml`; what
    /// is `None` stays as it is in the file
    SavePreferences {
        keys: Option<String>,
        theme: Option<String>,
    },
}

const PAGE: usize = 10;

/// columns moved by one sideways scroll
const PAN: usize = 8;

/// the notice for an action that needs a collection when there is none
fn no_collection(state: &State) -> String {
    format!(
        "create a collection first: press {} in the sidebar",
        state.key(Layer::Sidebar, "new-collection")
    )
}

pub(crate) fn update(state: &mut State, action: Action) -> Vec<Command> {
    // any action but the next key of a sequence ends the sequence
    if let Action::Pending(key) = action {
        state.pending_keys.push(key);

        return Vec::new();
    }

    // a pause neither ends a key sequence nor touches a pop-up or notice
    if let Action::Idle = action {
        return autosave::idle(state);
    }

    state.pending_keys.clear();

    let background = reported(&action);

    if !background {
        state.notice = None;
    }

    // a click in a field, or starting to edit one, types in it; any other
    // move to another pane starts there in normal mode
    let typing = matches!(
        action,
        Action::Place { .. }
            | Action::EditCell(_)
            | Action::Edit
            | Action::AddRow
            | Action::EditContentType
    );
    let focus = state.focus;
    let commands = match popup::apply(state, action) {
        Ok(commands) => commands,
        Err(action) => apply(state, action),
    };

    if state.focus != focus || typing {
        state.vim_insert = typing && state.in_field();
    }

    state.sync_cursors();

    commands
}

fn apply(state: &mut State, action: Action) -> Vec<Command> {
    if reported(&action) {
        return report(state, action);
    }

    match action {
        Action::Quit => return quit(state),
        Action::Vim(key) => return vim::apply(state, key),
        Action::CommandLine => command::open(state),
        Action::Pane(direction) => vim::pane(state, direction),
        Action::ShareAuth => collection::share_auth(state),
        Action::RunWorkflow { collection, index } => {
            return workflow::start(state, &collection, index);
        }
        Action::Send => return send::send(state),
        Action::Follow => return send::follow(state),
        Action::MakeSecret => request::make_secret(state),
        Action::NewTab
        | Action::CloseTab
        | Action::LeaveCollection
        | Action::NextRequest
        | Action::PreviousRequest
        | Action::RequestAt(_) => return tabs::apply(state, &action),
        Action::Tabs
        | Action::Settings
        | Action::Palette
        | Action::Welcome
        | Action::Help
        | Action::Environments
        | Action::ExportCollection
        | Action::ImportCollection
        | Action::ImportSpec
        | Action::ChangeSource
        | Action::CollectionSettings
        | Action::Workflows
        | Action::RefreshSpec => return open_popup(state, &action),
        Action::PasteText(text) => return request::paste(state, &text),
        Action::CopyResponse | Action::CopyCurl => return copy(state, &action),
        Action::EditBody => return request::edit_body(state),
        Action::Save => return save(state),
        Action::Cancel => return cancel(state),
        Action::FocusOn(_)
        | Action::ShowTab(_)
        | Action::Pick(_)
        | Action::EditCell(_)
        | Action::SelectNode(_)
        | Action::Place { .. }
        | Action::ScrollResponse(_) => mouse::apply(state, action),
        Action::FocusNext | Action::FocusPrevious => {
            state.stop_editing();
            state.focus = step(
                &Focus::ORDER,
                state.focus,
                matches!(action, Action::FocusNext),
            );
        }
        Action::NextTab | Action::PreviousTab => step_tab(state, matches!(action, Action::NextTab)),
        Action::NextMethod => state.method = state.method.next(),
        Action::PreviousMethod => state.method = state.method.previous(),
        _ if sidebar::handles(state, &action) => return sidebar::apply(state, &action),
        Action::Up
        | Action::Down
        | Action::PageUp
        | Action::PageDown
        | Action::Top
        | Action::Bottom
        | Action::Left
        | Action::Right => request::navigate(state, &action),
        Action::Edit => request::edit(state),
        Action::EditContentType
        | Action::StopEdit
        | Action::NextCell
        | Action::AddRow
        | Action::DeleteRow
        | Action::ToggleRow
        | Action::CycleKind => request::change(state, &action),
        Action::Type(key) => request::type_key(state, key),
        Action::OpenSave => open_save(state),
        // reports went to `report`, and these only mean something in a pop-up
        _ => {}
    }

    Vec::new()
}

/// terminals may cut a copy longer than this
const COPY_LIMIT: usize = 100 * 1024;

/// copies the response body, or the request as a curl command
fn copy(state: &mut State, action: &Action) -> Vec<Command> {
    if matches!(action, Action::CopyCurl) {
        copy_curl(state)
    } else {
        copy_response(state)
    }
}

/// copies the request as a curl command, with `{{name}}` for every
/// variable, so no secret value goes with it
fn copy_curl(state: &mut State) -> Vec<Command> {
    state.notice =
        Some("the request went to the clipboard as curl, with variables as {{name}}".into());

    let request = state.with_inherited_auth(state.request());

    vec![Command::Copy(curst_core::curl::emit(&request))]
}

/// copies the response body, whichever tab shows, without borders or notes
fn copy_response(state: &mut State) -> Vec<Command> {
    let Some(Outcome::Response(view)) = &state.outcome else {
        state.notice = Some("there is no response to copy".into());

        return Vec::new();
    };

    match view.copy_body() {
        Err(why) => {
            state.notice = Some(why.into());

            Vec::new()
        }
        Ok((text, cut)) => {
            let mut notice = "the response body went to the clipboard".to_owned();

            if cut {
                notice.push_str(", only the part kept in memory; save it for all of it");
            } else if text.len() > COPY_LIMIT {
                notice.push_str("; some terminals cut copies this long");
            }

            state.notice = Some(notice);

            vec![Command::Copy(text)]
        }
    }
}

/// the next or previous tab of the pane with the focus
fn step_tab(state: &mut State, forward: bool) {
    match state.focus {
        Focus::Request => {
            state.stop_editing();
            state.request_tab = step(&RequestTab::ALL, state.request_tab, forward);
        }
        Focus::Response => {
            state.response_tab = step(&ResponseTab::ALL, state.response_tab, forward);
            state.reset_scroll();
        }
        Focus::Sidebar | Focus::Method | Focus::Url => {}
    }
}

/// opens the pop-up an action asks for
fn open_popup(state: &mut State, action: &Action) -> Vec<Command> {
    match action {
        Action::Tabs => {
            state.popup = Some(Popup::Tabs {
                selected: state.active_tab,
            });
        }
        Action::Settings => state.popup = Some(Popup::Settings),
        Action::Palette => palette::open(state),
        Action::Welcome => preferences::welcome(state),
        Action::Environments => open_environments(state),
        Action::ExportCollection => sidebar::ask_export(state),
        Action::ImportCollection => state.popup = Some(Popup::prompt(Purpose::ImportBundle, "")),
        Action::ImportSpec => spec::ask(state),
        Action::ChangeSource => refresh::ask_source(state),
        Action::RefreshSpec => return refresh::start(state),
        Action::CollectionSettings => collection::open(state),
        Action::Workflows => match sidebar::selected_collection(state) {
            Some(collection) => workflow::list(state, &collection),
            None => state.notice = Some(no_collection(state)),
        },

        // the help lists the keys where the focus is first
        Action::Help => {
            state.popup = Some(Popup::Help {
                scroll: 0,
                here: keymap::layers(state).0,
            });
        }
        _ => {}
    }

    Vec::new()
}

/// applies what the runtime reports back: responses, saved files and
/// store changes
fn report(state: &mut State, action: Action) -> Vec<Command> {
    match action {
        Action::SecretsLoaded { id, values } => return send::loaded(state, id, values),
        Action::Unlocked => return send::unlocked(state),
        Action::BackendChosen(result) => return send::backend_chosen(state, result),
        Action::Approved { id, result } => return send::approved(state, id, result),
        Action::SecretsChanged { id, result } => return send::changed(state, id, result),
        Action::Migrated { id, result } => send::migrated(state, id, result),
        Action::BackendKnown(backend) => state.backend = backend,
        Action::BodyEdited(result) => match result {
            Ok(text) => state.body.text = editor::body_text(&text),
            Err(message) => state.notice = Some(message),
        },
        Action::SecretsLocked { id, locked } => send::locked(state, id, locked),
        Action::NeedsApproval { id, approval } => send::needs_approval(state, id, *approval),
        Action::StepNeedsApproval { id, approval } => {
            workflow::needs_approval(state, id, *approval);
        }
        Action::StepAnswered { id, result } => return workflow::answered(state, id, *result),
        Action::UpdateFound(news) => updates::found(state, news),

        Action::Responded { id, mut result } if state.in_flight != Some(id) => {
            if let Ok(view) = result.as_mut() {
                view.name_save_key(&state.key(Layer::Response, "save-body"));
            }

            let outcome = match *result {
                Ok(view) => Outcome::Response(Box::new(view)),
                Err(err) => Outcome::Error(err.to_string()),
            };

            tabs::deliver(state, id, outcome);
        }
        Action::Responded { id, mut result } => {
            if state.in_flight == Some(id) {
                if let Ok(view) = result.as_mut() {
                    view.name_save_key(&state.key(Layer::Response, "save-body"));
                }

                if let Ok(view) = result.as_ref()
                    && let Some(stopped) = &view.response.stopped
                {
                    state.notice = Some(format!(
                        "the redirect to {} was not followed, since it would carry secrets there; press {} in the response to follow it",
                        display(&stopped.url),
                        state.key(Layer::Response, "follow"),
                    ));
                }

                state.in_flight = None;
                state.reset_scroll();
                state.outcome = Some(match *result {
                    Ok(view) => Outcome::Response(Box::new(view)),
                    Err(err) => Outcome::Error(err.to_string()),
                });
            }
        }
        Action::Saved(result) => saved_body(state, result),
        Action::Loaded {
            collections,
            globals,
            problems,
            orphans,
        } => {
            state.orphans = orphans;
            loaded(state, collections, globals, &problems);
        }
        Action::Trusted { previous, result } => match result {
            Ok(workspace) => trusted(state, &previous, *workspace),
            Err(message) => state.notice = Some(message),
        },
        Action::Stored { collection, result } => match result {
            Ok(stored) => {
                let mut commands = stored_change(state, &collection, *stored);

                commands.extend(refresh::after_stored(state, &collection));

                return commands;
            }
            Err(message) => {
                // a save that failed keeps the tab and curst open
                state.quit_after_saves = 0;
                state.close_after_save = None;
                state.notice = Some(message);
            }
        },
        Action::CollectionAdded(result) => match result {
            Ok(workspace) => {
                let key = NodeKey::root(workspace.id.clone());

                state.collections.push(*workspace);
                state.sidebar.expanded.insert(key.clone());
                state.sidebar.selected = Some(key);
            }
            Err(message) => state.notice = Some(message),
        },
        Action::GlobalsSaved(result) => match result {
            Ok(globals) => state.globals = globals,
            Err(message) => state.notice = Some(message),
        },
        Action::Notice(message) => state.notice = Some(message),
        Action::Exported(_)
        | Action::SpecRead(_)
        | Action::SpecFetched { .. }
        | Action::SpecNeedsApproval { .. }
        | Action::SpecLoaded { .. }
        | Action::Imported(_) => return transferred(state, action),
        _ => {}
    }

    Vec::new()
}

/// what the runtime reports of bundles and specs going in and out
fn transferred(state: &mut State, action: Action) -> Vec<Command> {
    match action {
        Action::Exported(result) => {
            state.notice = Some(match result {
                Ok(path) => format!("exported to {}", path.display()),
                Err(message) => format!("not exported: {message}"),
            });
        }
        Action::SpecRead(result) => spec::read(state, result),
        Action::SpecFetched { id, result } => spec::fetched(state, id, result),
        Action::SpecNeedsApproval { id, approval } => spec::needs_approval(state, id, *approval),
        Action::SpecLoaded {
            id,
            collection,
            result,
        } => refresh::loaded(state, id, &collection, result),
        Action::Imported(result) => match result {
            Ok((workspace, warnings)) => return imported(state, *workspace, &warnings),
            Err(message) => state.notice = Some(format!("not imported: {message}")),
        },
        _ => {}
    }

    Vec::new()
}

/// a collection made from a bundle or a spec: shown, selected, its first
/// environment in use, and its secrets asked for, since neither carries
/// their values
fn imported(state: &mut State, mut workspace: Workspace, warnings: &[String]) -> Vec<Command> {
    let key = NodeKey::root(workspace.id.clone());
    let first = workspace
        .collection
        .environments
        .first()
        .map(|e| e.id.clone());
    let mut commands = Vec::new();

    if workspace.active_environment.is_none()
        && let Some(id) = first
    {
        workspace.active_environment = Some(id.clone());
        commands.push(Command::SetActiveEnvironment {
            collection: workspace.id.clone(),
            environment: Some(id),
        });
    }

    let secrets = fill::secrets_of(&workspace);
    let mut notice = format!("imported {}", workspace.collection.name);

    if let Some(first) = warnings.first() {
        notice = format!("{notice}; {first}");
    }

    state.notice = Some(notice);
    state.collections.push(workspace);
    state.sidebar.expanded.insert(key.clone());
    state.sidebar.selected = Some(key);
    fill::open(state, secrets, None);

    commands
}

/// stops a request waiting for its secrets, or one in flight
/// whether `action` is something the runtime reports back, rather than a
/// key the user pressed
fn reported(action: &Action) -> bool {
    matches!(
        action,
        Action::Responded { .. }
            | Action::Loaded { .. }
            | Action::Trusted { .. }
            | Action::SecretsLoaded { .. }
            | Action::SecretsLocked { .. }
            | Action::Unlocked
            | Action::BackendChosen(_)
            | Action::NeedsApproval { .. }
            | Action::StepNeedsApproval { .. }
            | Action::StepAnswered { .. }
            | Action::UpdateFound(_)
            | Action::Approved { .. }
            | Action::SecretsChanged { .. }
            | Action::Migrated { .. }
            | Action::BackendKnown(_)
            | Action::BodyEdited(_)
            | Action::Stored { .. }
            | Action::CollectionAdded(_)
            | Action::Exported(_)
            | Action::Imported(_)
            | Action::SpecRead(_)
            | Action::SpecFetched { .. }
            | Action::SpecNeedsApproval { .. }
            | Action::SpecLoaded { .. }
            | Action::GlobalsSaved(_)
            | Action::Saved(_)
            | Action::Notice(_)
    )
}

fn cancel(state: &mut State) -> Vec<Command> {
    if state.waiting.is_some() {
        send::give_back(state);
        state.notice = Some("canceled".into());
    } else if state.in_flight.take().is_some() {
        state.notice = Some("request canceled".into());

        return vec![Command::Cancel];
    }

    Vec::new()
}

pub(super) fn quit(state: &mut State) -> Vec<Command> {
    let asked = matches!(
        state.popup,
        Some(
            Popup::Confirm {
                pending: Pending::Quit(_),
                ..
            } | Popup::SaveVariables { .. }
        )
    );

    // changed variables: whether to save them comes first
    if !asked
        && let Some(Popup::Variables(editor)) = state
            .popup
            .take_if(|p| matches!(p, Popup::Variables(editor) if editor.is_changed()))
    {
        state.popup = Some(Popup::SaveVariables { editor, quit: true });

        return Vec::new();
    }

    if state.loses_edits() && !asked {
        // on no, the pop-up that was open comes back
        let previous = state.popup.take().map(Box::new);

        state.popup = Some(Popup::confirm(
            "Quit without saving your changes?",
            Pending::Quit(previous),
        ));

        return Vec::new();
    }

    leave(state)
}

/// quits, once the tabs whose collections save without asking are saved;
/// a save that fails keeps curst open, with the edits and the error
pub(super) fn leave(state: &mut State) -> Vec<Command> {
    let saves = autosave::flush(state);

    if saves.is_empty() {
        state.should_quit = true;
    } else {
        state.quit_after_saves = saves.len();
    }

    saves
}

fn save(state: &mut State) -> Vec<Command> {
    state.stop_editing();

    if let Some(open) = &state.open {
        return vec![Command::Store {
            collection: open.key.collection.clone(),
            change: Change::SaveRequest {
                path: open.key.path.clone(),
                request: state.request(),
                quiet: false,
            },
        }];
    }

    let name = suggested_name(state);

    save::open(state, &name);

    Vec::new()
}

/// a starting name for a new request: the last plain part of its URL path
fn suggested_name(state: &State) -> String {
    let url = state.request().url;
    let path = url.split(['?', '#']).next().unwrap_or_default();

    path.rsplit('/')
        .find(|part| !part.is_empty() && !part.contains("{{") && !part.contains(':'))
        .unwrap_or_default()
        .to_owned()
}

fn open_environments(state: &mut State) {
    let Some(workspace) = state.picked_workspace() else {
        state.notice = Some(no_collection(state));

        return;
    };

    let selected = workspace.active_environment.as_ref().map_or(0, |id| {
        workspace
            .collection
            .environments
            .iter()
            .position(|e| e.id == *id)
            .map_or(0, |i| i + 1)
    });

    state.popup = Some(Popup::Environments {
        collection: workspace.id.clone(),
        selected,
    });
}

fn saved_body(state: &mut State, result: Result<PathBuf, String>) {
    match result {
        Ok(path) => {
            state.popup = None;
            state.notice = Some(format!("saved to {}", path.display()));
        }
        Err(message) => state.notice = Some(message),
    }
}

fn loaded(
    state: &mut State,
    collections: Vec<Workspace>,
    globals: Vec<Variable>,
    problems: &[String],
) {
    for workspace in &collections {
        state
            .sidebar
            .expanded
            .insert(NodeKey::root(workspace.id.clone()));
    }

    if state.sidebar.selected.is_none() {
        let first = collections
            .iter()
            .find(|w| w.trusted)
            .or_else(|| collections.first());

        state.sidebar.selected = first.map(|w| NodeKey::root(w.id.clone()));
    }

    let untrusted = collections
        .iter()
        .find(|w| !w.trusted)
        .map(|w| w.id.clone());

    state.collections = collections;
    state.globals = globals;

    if let Some(collection) = untrusted {
        state.popup = Some(Popup::Trust { collection });
    }

    if let Some(first) = problems.first() {
        state.notice = Some(match problems.len() {
            1 => first.clone(),
            n => format!("{first} (and {} more)", n - 1),
        });
    }
}

/// a collection now trusted, perhaps under the id of the collection whose
/// secrets it took over
fn trusted(state: &mut State, previous: &LocalId, workspace: Workspace) {
    let from = NodeKey::root(previous.clone());
    let to = NodeKey::root(workspace.id.clone());

    state.notice = Some(format!("{} is trusted", workspace.collection.name));
    state.orphans.retain(|(id, _)| *id != workspace.id);
    state
        .collections
        .retain(|w| w.id != *previous && w.id != workspace.id);
    state.collections.push(workspace);
    state.sidebar.rebase(&from, &to);

    if let Some(open) = &mut state.open {
        open.key = open.key.rebased(&from, &to);
    }

    if state.collection.as_ref() == Some(previous) {
        state.collection = Some(to.collection.clone());
    }

    tabs::rebase(state, &from, &to);
}

/// the secrets that go with what a change removed: a whole collection, or
/// environments; asked of the store only when they had secret variables
fn removed_secrets(before: Option<&Workspace>, after: Option<&Workspace>) -> Vec<SecretChange> {
    let Some(before) = before else {
        return Vec::new();
    };

    let has_secrets = |variables: &[Variable]| variables.iter().any(|v| v.secret);

    match after {
        None => {
            let any = has_secrets(&before.collection.variables)
                || before
                    .collection
                    .environments
                    .iter()
                    .any(|e| has_secrets(&e.variables));

            if any {
                vec![SecretChange::DeleteScope(SecretScope::Collection(
                    before.id.clone(),
                ))]
            } else {
                Vec::new()
            }
        }
        Some(after) => before
            .collection
            .environments
            .iter()
            .filter(|e| after.collection.environment(&e.id).is_none() && has_secrets(&e.variables))
            .map(|e| {
                SecretChange::DeleteScope(SecretScope::Environment(before.id.clone(), e.id.clone()))
            })
            .collect(),
    }
}

/// how many secret variables a collection, or one of its environments,
/// holds, for a delete confirmation
pub(crate) fn secret_count(workspace: &Workspace, environment: Option<&EnvId>) -> usize {
    let count = |variables: &[Variable]| variables.iter().filter(|v| v.secret).count();

    match environment {
        Some(id) => workspace
            .collection
            .environment(id)
            .map_or(0, |e| count(&e.variables)),
        None => {
            count(&workspace.collection.variables)
                + workspace
                    .collection
                    .environments
                    .iter()
                    .map(|e| count(&e.variables))
                    .sum::<usize>()
        }
    }
}

fn stored_change(state: &mut State, collection: &LocalId, stored: Stored) -> Vec<Command> {
    let Stored {
        workspace,
        moved,
        created,
        opened,
        saved,
        quiet,
        problems,
    } = stored;
    let doomed = removed_secrets(state.workspace(collection), workspace.as_ref());
    let mut closing = Vec::new();

    if let Some(workspace) = workspace {
        match state.workspace_mut(collection) {
            Some(slot) => *slot = workspace,
            None => state.collections.push(workspace),
        }
    } else {
        state.collections.retain(|w| w.id != *collection);
        forget(state, &NodeKey::root(collection.clone()));
    }

    if let Some((from, to)) = moved {
        state.sidebar.rebase(&from, &to);

        if let Some(open) = &mut state.open {
            open.key = open.key.rebased(&from, &to);
        }

        tabs::rebase(state, &from, &to);
    }

    forget_missing(state);

    if let Some(key) = created {
        if let Some(parent) = key.parent() {
            state.sidebar.expanded.insert(parent);
        }

        state.sidebar.selected = Some(key);
    }

    if let Some((key, written)) = opened {
        state.notice = Some("saved".into());
        state.collection = Some(key.collection.clone());
        state.open = Some(OpenRequest {
            key,
            name: String::new(),
            baseline: written,
            tried: None,
        });
    }

    if let Some((key, written)) = saved {
        if !quiet {
            state.notice = Some("saved".into());
        }

        autosave::written(state, &key, &written);

        if quiet && state.quit_after_saves > 0 {
            state.quit_after_saves -= 1;
            state.should_quit = state.quit_after_saves == 0;
        }

        if quiet
            && state.close_after_save.as_ref() == Some(&key)
            && state.open.as_ref().is_some_and(|o| o.key == key)
        {
            state.close_after_save = None;
            closing = tabs::close_now(state);
        }
    }

    // a reload never touches the editor, only the name shown for it
    let name = state.open.as_ref().and_then(|open| {
        state
            .workspace(&open.key.collection)
            .and_then(|w| w.collection.item(&open.key.path))
            .map(|item| item.name().to_owned())
    });

    if let (Some(open), Some(name)) = (&mut state.open, name) {
        open.name = name;
    }

    if let Some(first) = problems.first() {
        state.notice = Some(first.clone());
    }

    let mut commands = send::change_secrets(state, doomed, Vec::new());

    commands.extend(closing);

    commands
}

/// drops keys inside `gone`; an open request stays in the editor, unsaved
fn forget(state: &mut State, gone: &NodeKey) {
    if state.open.as_ref().is_some_and(|o| o.key.is_within(gone)) {
        state.open = None;
    }

    if gone.path.is_empty() && state.collection.as_ref() == Some(&gone.collection) {
        state.collection = None;
    }

    tabs::forget(state, gone);

    if state
        .sidebar
        .cut
        .as_ref()
        .is_some_and(|k| k.is_within(gone))
    {
        state.sidebar.cut = None;
    }

    if state
        .sidebar
        .selected
        .as_ref()
        .is_some_and(|k| k.is_within(gone))
    {
        state.sidebar.selected = gone
            .parent()
            .filter(|p| state.workspace(&p.collection).is_some())
            .or_else(|| {
                state
                    .collections
                    .first()
                    .map(|w| NodeKey::root(w.id.clone()))
            });
    }
}

/// after a reload, forgets keys whose item no longer exists
fn forget_missing(state: &mut State) {
    let exists = |state: &State, key: &NodeKey| {
        state
            .workspace(&key.collection)
            .is_some_and(|w| key.path.is_empty() || w.collection.item(&key.path).is_some())
    };
    let mut kept: Vec<NodeKey> = [
        state.open.as_ref().map(|o| o.key.clone()),
        state.sidebar.selected.clone(),
        state.sidebar.cut.clone(),
    ]
    .into_iter()
    .flatten()
    .collect();

    kept.extend(tabs::open_keys(state));

    for key in kept {
        if !exists(state, &key) {
            forget(state, &key);
        }
    }

    let expanded: Vec<NodeKey> = state.sidebar.expanded.iter().cloned().collect();

    for key in expanded {
        if !exists(state, &key) {
            state.sidebar.expanded.remove(&key);
        }
    }
}

fn open_save(state: &mut State) {
    let Some(Outcome::Response(view)) = &state.outcome else {
        state.notice = Some("nothing to save yet".into());

        return;
    };

    let name = format!("response.{}", view.extension());

    state.popup = Some(Popup::prompt(Purpose::SaveBody, &name));
}

#[cfg(test)]
pub(crate) mod tests;
