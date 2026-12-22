mod backend;
use backend::{Credentials, Entry, Kind};
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, MouseButton,
    MouseEvent, MouseEventKind,
};
use distinguished_core::profiles::{self, Profile};
use ratatui::{
    backend::Backend,
    layout::Position,
    prelude::*,
    widgets::{Block, Clear, List, ListItem, ListState, Paragraph, Wrap},
};
use std::{
    io,
    time::{Duration, Instant},
};

const LIMITS: [i32; 5] = [0, 50, 100, 500, 1000];
const SEARCH_LABEL_WIDTH: u16 = 16;
const SCOPE_LABEL: &str = "  Scope  ";
const CONNECT_BUTTON: &str = "[ Connect ]";
const CANCEL_BUTTON: &str = "[ Cancel ]";
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

#[derive(Clone)]
struct Node {
    entry: Entry,
    depth: usize,
    expanded: bool,
    loaded: bool,
    more: bool,
    session: u64,
    details: Option<Entry>,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Profiles,
    Connect,
    Browse,
    Search,
    RootDse,
    EditFilter,
    EditBase,
    SaveProfile,
    RemoveProfile,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Panel {
    Tree,
    Inspector,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SearchFocus {
    Base,
    Filter,
    Scope,
    Limit,
    Results,
    Inspector,
}
#[derive(Clone, Copy, Default)]
struct Regions {
    chooser: Rect,
    chooser_offset: usize,
    connect_fields: [Rect; 3],
    connect_button: Rect,
    cancel_button: Rect,
    base: Rect,
    filter: Rect,
    scope: Rect,
    limit: Rect,
    menu: Rect,
    list: Rect,
    inspector: Rect,
}
struct App {
    profiles: Vec<Profile>,
    profiles_unreadable: bool,
    profile: usize,
    mode: Mode,
    credentials: Credentials,
    connected: bool,
    previous_mode: Mode,
    search_focus: SearchFocus,
    search_menu: bool,
    connect_focus: usize,
    input: String,
    base: String,
    filter: String,
    scope: i32,
    limit: i32,
    root: Option<Entry>,
    nodes: Vec<Node>,
    selected: usize,
    results: Vec<Entry>,
    result_selected: usize,
    status: String,
    show_binary: bool,
    attribute_scroll: u16,
    inspector_max_scroll: u16,
    domain_name: Option<String>,
    focused_panel: Panel,
    schema: std::collections::HashMap<String, String>,
    list_state: ListState,
    list_mode: Mode,
    list_page_size: usize,
    inspector_page_size: u16,
    regions: Regions,
    last_click: Option<(Instant, Position)>,
}
fn loaded_status(count: usize, label: &str, more: bool, truncated: bool) -> String {
    let suffix = if more {
        " (more available)"
    } else if truncated {
        " (server size limit reached)"
    } else {
        ""
    };
    format!("Loaded {count} objects under {label}{suffix}")
}
fn load_profiles() -> (Vec<Profile>, Option<String>) {
    match profiles::load() {
        Ok(list) => (list, None),
        Err(e) => (
            Vec::new(),
            Some(format!("Unable to load saved connections: {e}")),
        ),
    }
}
impl App {
    fn save_profile(&mut self) {
        if !self.connected {
            self.status = "Connect before saving a connection".into();
            return;
        }
        if self.profiles_unreadable {
            self.status = "Saved connections could not be loaded; not saving to avoid \
                           overwriting them"
                .into();
            return;
        }
        let name = self.input.trim().to_owned();
        if name.is_empty() {
            self.status = "Enter a connection name".into();
            return;
        }
        let mut updated = self.profiles.clone();
        let profile = Profile {
            id: updated
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(&name))
                .map(|p| p.id.clone())
                .unwrap_or_else(profiles::new_id),
            name: name.clone(),
            server: self.credentials.server.clone(),
            username: self.credentials.username.clone(),
            page_size: Some(self.credentials.page_size),
        };
        match updated.iter().position(|p| p.id == profile.id) {
            Some(i) => updated[i] = profile,
            None => updated.push(profile),
        }
        match profiles::save(&updated) {
            Ok(()) => {
                self.profiles = updated;
                self.mode = self.previous_mode;
                self.input.clear();
                self.status = format!("Saved connection {name}.");
            }
            Err(e) => self.status = format!("Could not save connection: {e}"),
        }
    }
    fn remove_profile(&mut self) {
        let Some(id) = self.profiles.get(self.profile).map(|p| p.id.clone()) else {
            self.mode = Mode::Profiles;
            return;
        };
        let updated: Vec<Profile> = self
            .profiles
            .iter()
            .filter(|p| p.id != id)
            .cloned()
            .collect();
        match profiles::save(&updated) {
            Ok(()) => {
                self.profiles = updated;
                self.profile = self.profile.min(self.profiles.len().saturating_sub(1));
                self.status = "Saved connection removed".into();
            }
            Err(e) => self.status = format!("Could not remove connection: {e}"),
        }
        self.mode = Mode::Profiles;
    }
    fn new() -> Self {
        let (profiles, load_error) = load_profiles();
        Self::with_profiles(profiles, load_error)
    }
    fn with_profiles(profiles: Vec<Profile>, load_error: Option<String>) -> Self {
        let profiles_unreadable = load_error.is_some();
        let status = load_error.unwrap_or_else(|| "Choose a connection.".into());
        Self {
            profiles,
            profiles_unreadable,
            profile: 0,
            mode: Mode::Profiles,
            connected: false,
            previous_mode: Mode::Browse,
            search_focus: SearchFocus::Results,
            search_menu: false,
            connect_focus: 0,
            credentials: Credentials {
                server: String::new(),
                username: String::new(),
                password: String::new(),
                page_size: 200,
            },
            input: String::new(),
            base: String::new(),
            filter: "(objectClass=*)".into(),
            scope: 2,
            limit: 2000,
            root: None,
            nodes: vec![],
            selected: 0,
            results: vec![],
            result_selected: 0,
            status,
            show_binary: false,
            attribute_scroll: 0,
            inspector_max_scroll: 0,
            domain_name: None,
            focused_panel: Panel::Tree,
            schema: std::collections::HashMap::new(),
            list_state: ListState::default(),
            list_mode: Mode::Profiles,
            list_page_size: 1,
            inspector_page_size: 1,
            regions: Regions::default(),
            last_click: None,
        }
    }
    fn choose(&mut self) {
        if let Some(p) = self.profiles.get(self.profile) {
            self.credentials.server = p.server.clone();
            self.credentials.username = p.username.clone();
            self.credentials.page_size = p.page_size.unwrap_or(200);
        } else {
            self.credentials.server.clear();
            self.credentials.username.clear();
            self.credentials.page_size = 200;
        }
        self.credentials.password.clear();
        self.input.clear();
        self.connect_focus = if self.profile < self.profiles.len() {
            2
        } else {
            0
        };
        self.mode = Mode::Connect;
        self.status = match self.profiles.get(self.profile) {
            Some(profile) => format!("Enter the password for {} to connect.", profile.name),
            None => "Enter server URL, then press Enter".into(),
        };
    }
    fn connection_field(&self) -> usize {
        if self.credentials.server.is_empty() {
            0
        } else if self.credentials.username.is_empty() {
            1
        } else {
            2
        }
    }
    fn connect(&mut self) {
        self.credentials.password = self.input.clone();
        if self.credentials.password.is_empty() {
            self.status = "Enter a password to connect.".into();
            return;
        }
        self.connected = false;
        self.close_sessions();
        self.credentials.disconnect();
        self.status = "Connecting and reading RootDSE…".into();
        match self
            .credentials
            .query("", 0, "(objectClass=*)", 1)
            .map(|result| result.entries)
        {
            Ok(mut entries) => {
                let Some(root) = entries.pop() else {
                    self.status = "RootDSE returned no entry".into();
                    return;
                };
                let base = root
                    .attr("defaultNamingContext")
                    .or_else(|| root.attr("namingContexts"))
                    .map(str::to_owned);
                self.domain_name = None;
                self.schema.clear();
                let mut status = match self.credentials.schema() {
                    Ok(schema) => {
                        self.schema = schema;
                        String::new()
                    }
                    Err(error) => format!("Schema unavailable: {error}"),
                };
                self.root = Some(root);
                if let Some(base) = base {
                    self.base = base.clone();
                    match self
                        .credentials
                        .query(&base, 0, "(objectClass=*)", 1)
                        .map(|result| result.entries)
                    {
                        Ok(mut domains) => {
                            if let Some(entry) = domains.pop() {
                                self.domain_name = entry.attr("dc").map(str::to_owned);
                                let details = Some(entry.clone());
                                self.nodes = vec![Node {
                                    entry,
                                    depth: 0,
                                    expanded: false,
                                    loaded: false,
                                    more: false,
                                    session: 0,
                                    details,
                                }];
                                self.selected = 0;
                            } else {
                                status =
                                    "RootDSE loaded. Domain root: Domain root returned no object"
                                        .into();
                            }
                        }
                        Err(e) => {
                            self.status = e;
                            return;
                        }
                    }
                } else {
                    status = "Connected. The server returned no naming context.".into();
                }
                self.connected = true;
                self.mode = Mode::Browse;
                self.focused_panel = Panel::Tree;
                self.status = status;
            }
            Err(e) => {
                self.status = e;
                self.credentials.password.clear();
            }
        }
    }
    fn inspector_identity(&self) -> (u8, Option<String>, bool) {
        let detailed = self.mode == Mode::Browse
            && self
                .nodes
                .get(self.selected)
                .is_some_and(|n| n.details.is_some());
        (
            self.mode as u8,
            self.selected_entry().map(|entry| entry.dn.clone()),
            detailed,
        )
    }
    fn load_details(&mut self) -> bool {
        if self.mode != Mode::Browse {
            return false;
        }
        let i = self.selected;
        let Some(node) = self.nodes.get(i) else {
            return false;
        };
        if node.details.is_some() {
            return false;
        }
        let details = if node.entry.kind() == Kind::Referral {
            node.entry.clone()
        } else {
            let dn = node.entry.dn.clone();
            match self.credentials.read_entry(&dn) {
                Ok(entry) => entry,
                Err(e) => {
                    self.status = format!("Unable to read {}: {e}", node.entry.label());
                    self.nodes[i].entry.clone()
                }
            }
        };
        self.nodes[i].details = Some(details);
        true
    }
    fn selected_entry(&self) -> Option<&Entry> {
        match self.mode {
            Mode::RootDse => self.root.as_ref(),
            Mode::Search | Mode::EditFilter | Mode::EditBase => {
                self.results.get(self.result_selected)
            }
            _ => self
                .nodes
                .get(self.selected)
                .map(|n| n.details.as_ref().unwrap_or(&n.entry)),
        }
    }
    fn close_sessions(&mut self) {
        for n in &mut self.nodes {
            backend::close_page(n.session);
            n.session = 0;
        }
    }
    fn expand(&mut self) {
        let Some(node) = self.nodes.get(self.selected) else {
            return;
        };
        if !node.entry.container() {
            return;
        }
        if node.expanded {
            self.collapse();
            return;
        }
        if node.loaded {
            self.nodes[self.selected].expanded = true;
            return;
        }
        let base = node.entry.dn.clone();
        let label = node.entry.label();
        let depth = node.depth + 1;
        match self.credentials.start_page(&base) {
            Ok(page) => {
                let i = self.selected;
                self.nodes[i].loaded = true;
                self.nodes[i].expanded = true;
                self.nodes[i].more = page.more;
                self.nodes[i].session = page.session;
                self.status = loaded_status(page.entries.len(), &label, page.more, page.truncated);
                let additions = page.entries.into_iter().map(|entry| Node {
                    entry,
                    depth,
                    expanded: false,
                    loaded: false,
                    more: false,
                    session: 0,
                    details: None,
                });
                self.nodes.splice(i + 1..i + 1, additions);
            }
            Err(e) => self.status = format!("Unable to load {label}: {e}"),
        }
    }
    fn collapse(&mut self) {
        if self.nodes.is_empty() {
            return;
        }
        let i = self.selected;
        let depth = self.nodes[i].depth;
        if self.nodes[i].expanded {
            self.nodes[i].expanded = false;
            let mut end = i + 1;
            while end < self.nodes.len() && self.nodes[end].depth > depth {
                end += 1;
            }
            for node in self.nodes.drain(i + 1..end) {
                backend::close_page(node.session);
            }
            backend::close_page(self.nodes[i].session);
            self.nodes[i].session = 0;
            self.nodes[i].loaded = false;
            self.nodes[i].more = false;
        } else if let Some(parent) = (0..i).rev().find(|&j| self.nodes[j].depth < depth) {
            self.selected = parent;
        }
    }
    fn more(&mut self) {
        let i = self.selected;
        let Some(node) = self.nodes.get(i) else {
            return;
        };
        if !node.more || node.session == 0 {
            return;
        }
        let session = node.session;
        let label = node.entry.label();
        let depth = node.depth + 1;
        match backend::next_page(session) {
            Ok(page) => {
                let mut end = i + 1;
                while end < self.nodes.len() && self.nodes[end].depth > self.nodes[i].depth {
                    end += 1;
                }
                let existing: std::collections::HashSet<_> = self.nodes[i + 1..end]
                    .iter()
                    .map(|n| n.entry.dn.to_ascii_lowercase())
                    .collect();
                let additions = page
                    .entries
                    .into_iter()
                    .filter(|e| !existing.contains(&e.dn.to_ascii_lowercase()))
                    .map(|entry| Node {
                        entry,
                        depth,
                        expanded: false,
                        loaded: false,
                        more: false,
                        session: 0,
                        details: None,
                    })
                    .collect::<Vec<_>>();
                let added = additions.len();
                self.nodes.splice(end..end, additions);
                self.nodes[i].more = page.more;
                self.nodes[i].session = page.session;
                let children = self.nodes[i + 1..end + added]
                    .iter()
                    .filter(|n| n.depth == depth)
                    .count();
                self.status = loaded_status(children, &label, page.more, page.truncated);
            }
            Err(e) => {
                self.nodes[i].more = false;
                self.nodes[i].session = 0;
                self.status = format!("Unable to load {label}: {e}");
            }
        }
    }
    fn search(&mut self) {
        match self
            .credentials
            .query(&self.base, self.scope, &self.filter, self.limit)
        {
            Ok(result) => {
                self.results = result.entries;
                self.result_selected = 0;
                self.mode = Mode::Search;
                self.focused_panel = Panel::Tree;
                self.status = format!(
                    "{} search results{}",
                    self.results.len(),
                    if result.truncated {
                        ", truncated by the server's size limit."
                    } else {
                        "."
                    }
                );
            }
            Err(e) => {
                self.status = e;
                self.mode = Mode::Search;
            }
        }
    }
    fn cycle_search_focus(&mut self, backwards: bool) {
        let order = [
            SearchFocus::Base,
            SearchFocus::Scope,
            SearchFocus::Filter,
            SearchFocus::Limit,
            SearchFocus::Results,
            SearchFocus::Inspector,
        ];
        let index = order
            .iter()
            .position(|focus| *focus == self.search_focus)
            .unwrap_or(0);
        self.search_focus =
            order[(index + if backwards { order.len() - 1 } else { 1 }) % order.len()];
        self.focused_panel = if self.search_focus == SearchFocus::Inspector {
            Panel::Inspector
        } else {
            Panel::Tree
        };
    }

    fn edit_search_field(&mut self, key: KeyCode) -> bool {
        match self.search_focus {
            SearchFocus::Base | SearchFocus::Filter => {
                let value = if self.search_focus == SearchFocus::Base {
                    &mut self.base
                } else {
                    &mut self.filter
                };
                match key {
                    KeyCode::Char(c) => value.push(c),
                    KeyCode::Backspace => {
                        value.pop();
                    }
                    KeyCode::Enter => self.search(),
                    _ => {}
                }
                true
            }
            SearchFocus::Scope | SearchFocus::Limit => {
                if !self.search_menu {
                    if matches!(key, KeyCode::Enter | KeyCode::Char(' ')) {
                        self.search_menu = true;
                    }
                    return true;
                }
                let options = if self.search_focus == SearchFocus::Scope {
                    3
                } else {
                    LIMITS.len()
                };
                let index = if self.search_focus == SearchFocus::Scope {
                    self.scope as usize
                } else {
                    LIMITS.iter().position(|n| *n == self.limit).unwrap_or(0)
                };
                match key {
                    KeyCode::Esc => self.search_menu = false,
                    KeyCode::Enter => self.search_menu = false,
                    KeyCode::Up | KeyCode::Left | KeyCode::Down | KeyCode::Right => {
                        let next = if matches!(key, KeyCode::Up | KeyCode::Left) {
                            (index + options - 1) % options
                        } else {
                            (index + 1) % options
                        };
                        if self.search_focus == SearchFocus::Scope {
                            self.scope = next as i32;
                        } else {
                            self.limit = LIMITS[next];
                        }
                    }
                    _ => {}
                }
                true
            }
            _ => false,
        }
    }

    fn on_mouse(&mut self, mouse: MouseEvent, now: Instant) -> bool {
        let at = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollUp => self.on_scroll(at, false),
            MouseEventKind::ScrollDown => self.on_scroll(at, true),
            MouseEventKind::Down(MouseButton::Left) => {
                let double = self.last_click.is_some_and(|(time, position)| {
                    position == at && now.saturating_duration_since(time) <= DOUBLE_CLICK
                });
                self.last_click = if double { None } else { Some((now, at)) };
                match self.mode {
                    Mode::Profiles => self.click_chooser(at, double),
                    Mode::Connect => self.click_connect(at),
                    Mode::Browse => self.click_browse(at, double),
                    Mode::Search => self.click_search(at),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn on_scroll(&mut self, at: Position, down: bool) -> bool {
        if self.search_menu {
            return false;
        }
        let step = |value: usize, count: usize| {
            if down {
                (value + 1).min(count.saturating_sub(1))
            } else {
                value.saturating_sub(1)
            }
        };
        match self.mode {
            Mode::Profiles if self.regions.chooser.contains(at) => {
                self.profile = step(self.profile, self.profiles.len() + 1);
            }
            Mode::Browse | Mode::Search | Mode::RootDse if self.regions.inspector.contains(at) => {
                self.attribute_scroll = if down {
                    self.attribute_scroll
                        .saturating_add(1)
                        .min(self.inspector_max_scroll)
                } else {
                    self.attribute_scroll.saturating_sub(1)
                };
            }
            Mode::Browse if self.regions.list.contains(at) => {
                self.selected = step(self.selected, self.nodes.len());
                self.attribute_scroll = 0;
            }
            Mode::Search if self.regions.list.contains(at) => {
                self.result_selected = step(self.result_selected, self.results.len());
                self.attribute_scroll = 0;
            }
            _ => return false,
        }
        true
    }

    fn chooser_index(&self, at: Position) -> Option<usize> {
        let area = self.regions.chooser;
        if !area.contains(at) {
            return None;
        }
        let mut top = area.y;
        for index in self.regions.chooser_offset..=self.profiles.len() {
            let height = if index < self.profiles.len() { 2 } else { 1 };
            top = top.saturating_add(height);
            if at.y < top {
                return Some(index);
            }
        }
        None
    }

    fn click_chooser(&mut self, at: Position, double: bool) -> bool {
        let Some(index) = self.chooser_index(at) else {
            return false;
        };
        let open = index == self.profiles.len() || (double && index == self.profile);
        self.profile = index;
        if open {
            self.choose();
        }
        true
    }

    fn click_connect(&mut self, at: Position) -> bool {
        if let Some(field) = self
            .regions
            .connect_fields
            .iter()
            .position(|field| field.contains(at))
        {
            self.connect_focus = field;
            return true;
        }
        if self.regions.connect_button.contains(at) {
            self.on_key(KeyCode::Enter);
            return true;
        }
        if self.regions.cancel_button.contains(at) {
            self.on_key(KeyCode::Esc);
            return true;
        }
        false
    }

    fn click_browse(&mut self, at: Position, double: bool) -> bool {
        if self.regions.inspector.contains(at) {
            self.focused_panel = Panel::Inspector;
            return true;
        }
        let list = self.regions.list;
        if !list.contains(at) {
            return false;
        }
        self.focused_panel = Panel::Tree;
        let index = self.list_state.offset() + usize::from(at.y - list.y);
        let Some(node) = self.nodes.get(index) else {
            return true;
        };
        let on_disclosure = usize::from(at.x - list.x) == node.depth * 2;
        let toggle =
            node.entry.container() && (on_disclosure || (double && index == self.selected));
        if index != self.selected {
            self.selected = index;
            self.attribute_scroll = 0;
        }
        if toggle {
            self.expand();
        }
        true
    }

    fn click_search(&mut self, at: Position) -> bool {
        let regions = self.regions;
        let menu_was_open = std::mem::replace(&mut self.search_menu, false);
        if menu_was_open {
            let options = Block::bordered().inner(regions.menu);
            if options.contains(at) {
                let index = usize::from(at.y - options.y);
                if self.search_focus == SearchFocus::Scope {
                    if index < 3 {
                        self.scope = index as i32;
                    }
                } else if let Some(&limit) = LIMITS.get(index) {
                    self.limit = limit;
                }
                return true;
            }
            let anchor = if self.search_focus == SearchFocus::Scope {
                regions.scope
            } else {
                regions.limit
            };
            if regions.menu.contains(at) || anchor.contains(at) {
                return true;
            }
        }
        let fields = [
            (regions.base, SearchFocus::Base),
            (regions.filter, SearchFocus::Filter),
            (regions.scope, SearchFocus::Scope),
            (regions.limit, SearchFocus::Limit),
        ];
        if let Some(&(_, focus)) = fields.iter().find(|(area, _)| area.contains(at)) {
            self.search_focus = focus;
            self.focused_panel = Panel::Tree;
            self.search_menu = matches!(focus, SearchFocus::Scope | SearchFocus::Limit);
            return true;
        }
        if regions.list.contains(at) {
            self.search_focus = SearchFocus::Results;
            self.focused_panel = Panel::Tree;
            let index = self.list_state.offset() + usize::from(at.y - regions.list.y);
            if index < self.results.len() && index != self.result_selected {
                self.result_selected = index;
                self.attribute_scroll = 0;
            }
            return true;
        }
        if regions.inspector.contains(at) {
            self.search_focus = SearchFocus::Inspector;
            self.focused_panel = Panel::Inspector;
            return true;
        }
        menu_was_open
    }

    fn on_key(&mut self, key: KeyCode) -> bool {
        if self.mode == Mode::Search {
            if key == KeyCode::Tab {
                self.search_menu = false;
                self.cycle_search_focus(false);
                return true;
            }
            if key == KeyCode::BackTab {
                self.search_menu = false;
                self.cycle_search_focus(true);
                return true;
            }
            if matches!(
                self.search_focus,
                SearchFocus::Base | SearchFocus::Filter | SearchFocus::Scope | SearchFocus::Limit
            ) {
                if key == KeyCode::Esc {
                    self.search_menu = false;
                    self.search_focus = SearchFocus::Results;
                    return true;
                }
                return self.edit_search_field(key);
            }
        }
        if self.mode == Mode::Browse && key == KeyCode::Tab {
            self.focused_panel = match self.focused_panel {
                Panel::Tree => Panel::Inspector,
                Panel::Inspector => Panel::Tree,
            };
            return true;
        }
        if matches!(self.mode, Mode::Browse | Mode::Search) {
            if self.focused_panel == Panel::Inspector {
                match key {
                    KeyCode::Up => self.attribute_scroll = self.attribute_scroll.saturating_sub(1),
                    KeyCode::Down => {
                        self.attribute_scroll = self
                            .attribute_scroll
                            .saturating_add(1)
                            .min(self.inspector_max_scroll)
                    }
                    KeyCode::PageUp => {
                        self.attribute_scroll = self
                            .attribute_scroll
                            .saturating_sub(self.inspector_page_size)
                    }
                    KeyCode::PageDown => {
                        self.attribute_scroll = self
                            .attribute_scroll
                            .saturating_add(self.inspector_page_size)
                            .min(self.inspector_max_scroll)
                    }
                    KeyCode::Home => self.attribute_scroll = 0,
                    KeyCode::End => self.attribute_scroll = self.inspector_max_scroll,
                    KeyCode::Left | KeyCode::Right | KeyCode::Enter => {}
                    _ => {}
                }
                if matches!(
                    key,
                    KeyCode::Up
                        | KeyCode::Down
                        | KeyCode::PageUp
                        | KeyCode::PageDown
                        | KeyCode::Home
                        | KeyCode::End
                        | KeyCode::Left
                        | KeyCode::Right
                        | KeyCode::Enter
                ) {
                    return true;
                }
            } else if matches!(
                key,
                KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End
            ) {
                let size = self.list_page_size;
                let (selected, count) = if self.mode == Mode::Search {
                    (&mut self.result_selected, self.results.len())
                } else {
                    (&mut self.selected, self.nodes.len())
                };
                *selected = match key {
                    KeyCode::PageUp => selected.saturating_sub(size),
                    KeyCode::PageDown => selected.saturating_add(size).min(count.saturating_sub(1)),
                    KeyCode::Home => 0,
                    KeyCode::End => count.saturating_sub(1),
                    _ => *selected,
                };
                self.attribute_scroll = 0;
                return true;
            }
        }
        match self.mode {
            Mode::Profiles => match key {
                KeyCode::Char('q') | KeyCode::Esc => return false,
                KeyCode::Up => self.profile = self.profile.saturating_sub(1),
                KeyCode::Down => {
                    if self.profile < self.profiles.len() {
                        self.profile += 1
                    }
                }
                KeyCode::Enter => self.choose(),
                KeyCode::Delete | KeyCode::Char('d') => {
                    if !self.profiles.is_empty() {
                        self.mode = Mode::RemoveProfile;
                        self.status = "Remove saved connection? y Confirm  n Cancel".into();
                    }
                }
                KeyCode::Char('n') => {
                    self.credentials.server.clear();
                    self.credentials.username.clear();
                    self.profile = self.profiles.len();
                    self.choose();
                }
                _ => {}
            },
            Mode::RemoveProfile => match key {
                KeyCode::Char('y') => self.remove_profile(),
                KeyCode::Char('n') | KeyCode::Esc => {
                    self.mode = Mode::Profiles;
                    self.status = "Choose a connection.".into();
                }
                _ => {}
            },
            Mode::SaveProfile => match key {
                KeyCode::Esc => {
                    self.input.clear();
                    self.mode = self.previous_mode;
                }
                KeyCode::Enter => self.save_profile(),
                KeyCode::Backspace => {
                    self.input.pop();
                }
                KeyCode::Char(c) => self.input.push(c),
                _ => {}
            },
            Mode::Connect => match key {
                KeyCode::Esc => {
                    self.input.clear();
                    self.mode = Mode::Profiles;
                    self.status = "Not connected".into();
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    self.connect_focus =
                        (self.connect_focus + if key == KeyCode::Tab { 1 } else { 2 }) % 3;
                }
                KeyCode::Enter => {
                    if self.credentials.server.trim().is_empty() {
                        self.status = "Server required".into();
                        self.connect_focus = 0;
                    } else if self.credentials.username.trim().is_empty() {
                        self.status = "Username required".into();
                        self.connect_focus = 1;
                    } else {
                        self.connect();
                    }
                }
                KeyCode::Backspace => match self.connect_focus {
                    0 => {
                        self.credentials.server.pop();
                    }
                    1 => {
                        self.credentials.username.pop();
                    }
                    _ => {
                        self.input.pop();
                    }
                },
                KeyCode::Char(c) => match self.connect_focus {
                    0 => self.credentials.server.push(c),
                    1 => self.credentials.username.push(c),
                    _ => self.input.push(c),
                },
                _ => {}
            },
            Mode::EditFilter | Mode::EditBase => match key {
                KeyCode::Esc => {
                    self.input.clear();
                    self.mode = Mode::Search;
                }
                KeyCode::Enter => {
                    let updated = std::mem::take(&mut self.input);
                    if self.mode == Mode::EditFilter {
                        self.filter = updated;
                    } else {
                        self.base = updated;
                    }
                    self.search();
                }
                KeyCode::Backspace => {
                    self.input.pop();
                }
                KeyCode::Char(c) => self.input.push(c),
                _ => {}
            },
            _ => match key {
                KeyCode::Char('q') => return false,
                KeyCode::Char('S') if self.connected => {
                    self.previous_mode = self.mode;
                    self.mode = Mode::SaveProfile;
                    self.input = self.credentials.server.clone();
                }
                KeyCode::Char('c') => {
                    self.connected = false;
                    self.close_sessions();
                    self.credentials.disconnect();
                    self.credentials.password.clear();
                    self.input.clear();
                    self.mode = Mode::Profiles;
                    self.nodes.clear();
                    self.results.clear();
                    self.root = None;
                    self.attribute_scroll = 0;
                    self.inspector_max_scroll = 0;
                    self.domain_name = None;
                    self.schema.clear();
                    self.status = "Disconnected".into();
                }
                KeyCode::Char('b') => {
                    self.mode = Mode::Browse;
                    self.focused_panel = Panel::Tree;
                }
                KeyCode::Char('r') => {
                    self.mode = Mode::RootDse;
                    self.focused_panel = Panel::Inspector;
                }
                KeyCode::Char('/') => {
                    self.mode = Mode::Search;
                    self.search_focus = SearchFocus::Filter;
                    self.focused_panel = Panel::Tree;
                    self.attribute_scroll = 0;
                }
                KeyCode::Char('f') if self.mode == Mode::Search => {
                    self.input = self.filter.clone();
                    self.mode = Mode::EditFilter;
                    self.status = "Editing LDAP filter (Enter to search, Esc to cancel)".into();
                }
                KeyCode::Char('d') if self.mode == Mode::Search => {
                    self.input = self.base.clone();
                    self.mode = Mode::EditBase;
                    self.status = "Editing base DN (Enter to search, Esc to cancel)".into();
                }
                KeyCode::Char('s') if self.mode == Mode::Search => self.search(),
                KeyCode::Char('t') if self.mode == Mode::Search => {
                    self.scope = (self.scope + 1) % 3
                }
                KeyCode::Char('m')
                    if self.mode == Mode::Browse && self.focused_panel == Panel::Tree =>
                {
                    self.more()
                }
                KeyCode::Char('x') => self.show_binary = !self.show_binary,
                KeyCode::PageDown => {
                    self.attribute_scroll = self
                        .attribute_scroll
                        .saturating_add(12)
                        .min(self.inspector_max_scroll)
                }
                KeyCode::PageUp => self.attribute_scroll = self.attribute_scroll.saturating_sub(12),
                KeyCode::Up => {
                    if self.mode == Mode::Search {
                        self.result_selected = self.result_selected.saturating_sub(1)
                    } else {
                        self.selected = self.selected.saturating_sub(1)
                    }
                    self.attribute_scroll = 0;
                }
                KeyCode::Down => {
                    if self.mode == Mode::Search {
                        self.result_selected =
                            (self.result_selected + 1).min(self.results.len().saturating_sub(1))
                    } else {
                        self.selected = (self.selected + 1).min(self.nodes.len().saturating_sub(1))
                    }
                    self.attribute_scroll = 0;
                }
                KeyCode::Left if self.mode == Mode::Browse && self.focused_panel == Panel::Tree => {
                    self.collapse()
                }
                KeyCode::Right | KeyCode::Enter
                    if self.mode == Mode::Browse && self.focused_panel == Panel::Tree =>
                {
                    self.expand()
                }
                _ => {}
            },
        }
        true
    }
}
impl Drop for App {
    fn drop(&mut self) {
        self.close_sessions();
        self.credentials.disconnect();
        self.credentials.password.clear();
    }
}
fn wrapped_row_count(lines: &[Line<'_>], width: usize) -> usize {
    if width == 0 {
        return 0;
    }
    lines
        .iter()
        .map(|line| {
            let text = line
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>();
            text.split('\n')
                .map(|segment| {
                    let cells = unicode_width::UnicodeWidthStr::width(segment);
                    cells.max(1).div_ceil(width)
                })
                .sum::<usize>()
        })
        .sum()
}

fn display_dn_wrappable(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut backslashes = 0usize;
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        result.push(ch);
        if ch == ','
            && backslashes % 2 == 0
            && !chars.peek().is_some_and(|next| next.is_whitespace())
        {
            result.push(' ');
        }
        if ch == '\\' {
            backslashes += 1;
        } else {
            backslashes = 0;
        }
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IconMode {
    Unicode,
    Nerd,
    None,
}

fn icon_mode() -> IconMode {
    match std::env::var("DN_ICONS")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "nerd" => IconMode::Nerd,
        "none" => IconMode::None,
        _ => IconMode::Unicode,
    }
}

fn object_icon(kind: Kind, mode: IconMode) -> (&'static str, Option<Color>) {
    match mode {
        IconMode::None => ("", None),
        IconMode::Unicode => match kind {
            Kind::Domain => ("🌐", Some(Color::Green)),
            Kind::OrganizationalUnit => ("📁", Some(Color::Yellow)),
            Kind::Container => ("📁", None),
            Kind::User => ("👤", Some(Color::Blue)),
            Kind::Group => ("👥", Some(Color::LightYellow)),
            Kind::Computer => ("🖥️", Some(Color::Cyan)),
            Kind::Referral => ("↪", None),
            Kind::Other => ("📄", None),
        },
        IconMode::Nerd => match kind {
            Kind::Domain => ("󰖟", Some(Color::Green)),
            Kind::OrganizationalUnit => ("󰉋", Some(Color::Yellow)),
            Kind::Container => ("󰉋", None),
            Kind::User => ("󰀄", Some(Color::Blue)),
            Kind::Group => ("󰡉", Some(Color::LightYellow)),
            Kind::Computer => ("󰍹", Some(Color::Cyan)),
            Kind::Referral => ("↪", None),
            Kind::Other => ("󰈙", None),
        },
    }
}

fn entry_item(entry: &Entry, depth: usize, disclosure: &str, mode: IconMode) -> ListItem<'static> {
    let (symbol, tint) = object_icon(entry.kind(), mode);
    let mut spans = vec![Span::raw(format!("{}{} ", "  ".repeat(depth), disclosure))];
    if mode != IconMode::None {
        let icon = Span::styled(
            symbol.to_owned(),
            tint.map_or(Style::default(), |color| Style::default().fg(color)),
        );
        spans.push(icon);
        let width = unicode_width::UnicodeWidthStr::width(symbol);
        spans.push(Span::raw(" ".repeat(3usize.saturating_sub(width))));
    }
    spans.push(Span::raw(entry.label()));
    ListItem::new(Line::from(spans))
}

fn input_tail(text: &str, width: usize) -> String {
    let mut chars = Vec::new();
    let mut used = 0;
    for ch in text.chars().rev() {
        let cells = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + cells > width {
            break;
        }
        chars.push(ch);
        used += cells;
    }
    chars.into_iter().rev().collect()
}

fn connection_list_area(area: Rect) -> Rect {
    let width = area.width.min(62);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y,
        width,
        area.height,
    )
}

fn connection_dialog_area(area: Rect) -> Rect {
    let width = area.width.min(64);
    let height = area.height.min(11);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

fn draw_connection_chooser(frame: &mut Frame, app: &mut App, area: Rect) {
    let list_area = connection_list_area(area);
    let list_block = Block::bordered().title("Saved connections");
    app.regions.chooser = list_block.inner(list_area);
    let mut items: Vec<ListItem> = app
        .profiles
        .iter()
        .map(|p| {
            ListItem::new(vec![
                Line::styled(
                    format!(" {}", p.name),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Line::styled(format!(" {}", p.server), Style::default().fg(Color::Gray)),
            ])
        })
        .collect();
    items.push(ListItem::new(" + New connection"));
    let mut state = ListState::default();
    state.select(Some(app.profile.min(items.len() - 1)));
    frame.render_stateful_widget(
        List::new(items)
            .block(list_block)
            .highlight_style(Style::default().add_modifier(Modifier::REVERSED)),
        list_area,
        &mut state,
    );
    app.regions.chooser_offset = state.offset();
    if app.mode == Mode::Connect {
        let popup = connection_dialog_area(area);
        frame.render_widget(Clear, popup);
        let name = app
            .profiles
            .get(app.profile)
            .map(|p| p.name.as_str())
            .unwrap_or("New connection");
        frame.render_widget(Block::bordered().title("Connect to Server"), popup);
        if popup.width < 18 || popup.height < 9 {
            return;
        }
        let width = popup.width.saturating_sub(15) as usize;
        let fields = [
            ("Server", input_tail(&app.credentials.server, width)),
            ("Username", input_tail(&app.credentials.username, width)),
            (
                "Password",
                input_tail(&"*".repeat(app.input.chars().count()), width),
            ),
        ];
        let mut lines = vec![
            Line::styled(
                format!(" {name}"),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Line::raw(""),
        ];
        for (i, (label, value)) in fields.iter().enumerate() {
            let focused = i == app.connect_focus;
            let field_width = width.min(32).max(1);
            let display = if focused {
                format!(
                    "{value}{}",
                    " ".repeat(
                        field_width
                            .saturating_sub(unicode_width::UnicodeWidthStr::width(value.as_str()))
                    )
                )
            } else {
                value.clone()
            };
            lines.push(Line::from(vec![
                Span::raw(format!(" {label:<10}")),
                Span::styled(
                    display,
                    if focused {
                        Style::default().add_modifier(Modifier::REVERSED)
                    } else {
                        Style::default()
                    },
                ),
            ]));
        }
        lines.push(Line::raw(""));
        lines.push(Line::raw(format!("   {CONNECT_BUTTON}    {CANCEL_BUTTON}")));
        let inner = Rect::new(popup.x + 1, popup.y + 1, popup.width - 2, popup.height - 2);
        for (row, field) in app.regions.connect_fields.iter_mut().enumerate() {
            *field = Rect::new(
                inner.x + 11,
                inner.y + 2 + row as u16,
                inner.width.saturating_sub(11),
                1,
            );
        }
        let connect_x = inner.x + 3;
        let cancel_x = connect_x + CONNECT_BUTTON.len() as u16 + 4;
        app.regions.connect_button =
            Rect::new(connect_x, inner.y + 6, CONNECT_BUTTON.len() as u16, 1).intersection(inner);
        app.regions.cancel_button =
            Rect::new(cancel_x, inner.y + 6, CANCEL_BUTTON.len() as u16, 1).intersection(inner);
        frame.render_widget(Paragraph::new(lines), inner);
        let value = &fields[app.connect_focus].1;
        let x = (popup.x + 12 + unicode_width::UnicodeWidthStr::width(value.as_str()) as u16)
            .min(popup.right() - 2);
        frame.set_cursor_position((x, popup.y + 3 + app.connect_focus as u16));
    }
}

fn printable(symbol: &str) -> Option<String> {
    symbol.contains(char::is_control).then(|| {
        symbol
            .chars()
            .map(|ch| if ch.is_control() { '\u{FFFD}' } else { ch })
            .collect()
    })
}

fn draw(frame: &mut Frame, app: &mut App) {
    draw_widgets(frame, app);
    for cell in &mut frame.buffer_mut().content {
        if let Some(replacement) = printable(cell.symbol()) {
            cell.set_symbol(&replacement);
        }
    }
}

fn draw_widgets(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    app.regions = Regions::default();
    let sections = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(5),
        Constraint::Length(1),
    ])
    .split(area);
    frame.render_widget(Paragraph::new(" 🎩 Distinguished "), sections[0]);
    if let Some(domain) = &app.domain_name {
        let connected = format!("Connected to: {domain} ");
        frame.render_widget(
            Paragraph::new(connected).alignment(Alignment::Right),
            sections[0],
        );
    }
    if matches!(
        app.mode,
        Mode::Profiles | Mode::Connect | Mode::RemoveProfile
    ) {
        draw_connection_chooser(frame, app, sections[1]);
        let help = if app.mode == Mode::Connect {
            "Tab Next field   Shift-Tab Previous   Enter Connect   Esc Cancel"
        } else {
            "Up/Down Select   Enter Open   n New   d Remove   q Quit"
        };
        frame.render_widget(Paragraph::new(help), sections[2]);
        return;
    }
    let searching = matches!(app.mode, Mode::Search | Mode::EditFilter | Mode::EditBase);
    let content = if searching {
        let vertical =
            Layout::vertical([Constraint::Length(5), Constraint::Min(5)]).split(sections[1]);
        let filter = if app.mode == Mode::EditFilter {
            app.input.as_str()
        } else {
            app.filter.as_str()
        };
        let base = if app.mode == Mode::EditBase {
            app.input.as_str()
        } else {
            app.base.as_str()
        };
        let scope = match app.scope {
            0 => "Base",
            1 => "One level",
            _ => "Subtree",
        };
        let limit = if app.limit == 0 {
            "All".to_owned()
        } else {
            app.limit.to_string()
        };
        let scope_text = format!("{scope:<9} ▾");
        let limit_text = format!("{limit} ▾");
        let value_style = |focus| {
            if app.mode == Mode::Search && app.search_focus == focus {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
            }
        };
        let label = |text: &str| Span::raw(format!(" {text:<14} "));
        let fields_block = Block::bordered().title("Search parameters");
        let fields_area = fields_block.inner(vertical[0]);
        let value_x = fields_area.x.saturating_add(SEARCH_LABEL_WIDTH);
        let scope_width = unicode_width::UnicodeWidthStr::width(scope_text.as_str()) as u16;
        let limit_width = unicode_width::UnicodeWidthStr::width(limit_text.as_str()) as u16;
        let filter_width = fields_area.width.saturating_sub(SEARCH_LABEL_WIDTH);
        let base_width = filter_width.saturating_sub(SCOPE_LABEL.len() as u16 + scope_width + 1);
        let base_visible = input_tail(base, usize::from(base_width.saturating_sub(1)));
        let filter_visible = input_tail(filter, usize::from(filter_width.saturating_sub(1)));
        let base_padding = usize::from(base_width)
            .saturating_sub(unicode_width::UnicodeWidthStr::width(base_visible.as_str()));
        let fields = vec![
            Line::from(vec![
                label("Base DN"),
                Span::styled(base_visible.clone(), value_style(SearchFocus::Base)),
                Span::raw(" ".repeat(base_padding)),
                Span::raw(SCOPE_LABEL),
                Span::styled(scope_text.clone(), value_style(SearchFocus::Scope)),
            ]),
            Line::from(vec![
                label("Filter"),
                Span::styled(filter_visible.clone(), value_style(SearchFocus::Filter)),
            ]),
            Line::from(vec![
                label("Results limit"),
                Span::styled(limit_text.clone(), value_style(SearchFocus::Limit)),
            ]),
        ];
        frame.render_widget(Paragraph::new(fields).block(fields_block), vertical[0]);
        let field = |row: u16, x: u16, width: u16| {
            Rect::new(x, fields_area.y.saturating_add(row), width, 1).intersection(fields_area)
        };
        let scope_x = value_x
            .saturating_add(base_width)
            .saturating_add(SCOPE_LABEL.len() as u16);
        app.regions.base = field(0, value_x, base_width);
        app.regions.scope = field(0, scope_x, scope_width);
        app.regions.filter = field(1, value_x, filter_width);
        app.regions.limit = field(2, value_x, limit_width);
        let editing_row = match app.mode {
            Mode::EditBase => Some(0),
            Mode::EditFilter => Some(1),
            Mode::Search if app.search_focus == SearchFocus::Base => Some(0),
            Mode::Search if app.search_focus == SearchFocus::Filter => Some(1),
            _ => None,
        };
        if let Some(row) = editing_row {
            let visible = if row == 0 {
                &base_visible
            } else {
                &filter_visible
            };
            let x = value_x
                .saturating_add(unicode_width::UnicodeWidthStr::width(visible.as_str()) as u16)
                .min(fields_area.right().saturating_sub(1));
            frame.set_cursor_position((x, fields_area.y.saturating_add(row)));
        }
        vertical[1]
    } else {
        sections[1]
    };
    let middle =
        Layout::horizontal([Constraint::Percentage(38), Constraint::Percentage(62)]).split(content);
    app.regions.list = Block::bordered().inner(middle[0]);
    app.regions.inspector = middle[1];
    app.list_page_size = usize::from(middle[0].height.saturating_sub(2)).max(1);
    app.inspector_page_size = middle[1].height.saturating_sub(2).max(1);
    let icons = icon_mode();
    let (left_title, items, selected): (String, Vec<ListItem>, usize) = match app.mode {
        Mode::Profiles => (
            "Saved connections".into(),
            if app.profiles.is_empty() {
                vec![ListItem::new(
                    "No saved connections. Press n to create one.",
                )]
            } else {
                app.profiles
                    .iter()
                    .map(|p| ListItem::new(format!("{}  {}", p.name, p.server)))
                    .collect()
            },
            app.profile,
        ),
        Mode::SaveProfile => (
            "Save connection".into(),
            vec![
                ListItem::new(format!(
                    "Name: {}",
                    input_tail(&app.input, middle[0].width.saturating_sub(9) as usize)
                )),
                ListItem::new("Enter Save   Esc Cancel"),
            ],
            0,
        ),
        Mode::RemoveProfile => (
            "Remove saved connection?".into(),
            vec![ListItem::new("y Remove   n Cancel")],
            0,
        ),
        Mode::Connect => {
            let focus = app.connection_field();
            let server = if focus == 0 {
                app.input.as_str()
            } else {
                app.credentials.server.as_str()
            };
            let username = if focus == 1 {
                app.input.as_str()
            } else {
                app.credentials.username.as_str()
            };
            let password = if focus == 2 {
                "*".repeat(app.input.chars().count())
            } else {
                String::new()
            };
            let items = vec![
                ListItem::new(format!(
                    "Server: {}",
                    input_tail(server, middle[0].width.saturating_sub(11) as usize)
                )),
                ListItem::new(format!(
                    "Username: {}",
                    input_tail(username, middle[0].width.saturating_sub(13) as usize)
                )),
                ListItem::new(format!(
                    "Password: {}",
                    input_tail(&password, middle[0].width.saturating_sub(13) as usize)
                )),
            ];
            ("Connect".into(), items, focus)
        }
        Mode::Search | Mode::EditFilter | Mode::EditBase => (
            format!("Search [{}]", app.results.len()),
            app.results
                .iter()
                .map(|e| entry_item(e, 0, " ", icons))
                .collect(),
            app.result_selected,
        ),
        Mode::RootDse => ("RootDSE".into(), Vec::new(), 0),
        Mode::Browse => (
            String::new(),
            app.nodes
                .iter()
                .map(|n| {
                    entry_item(
                        &n.entry,
                        n.depth,
                        if n.entry.container() {
                            if n.expanded { "▾" } else { "▸" }
                        } else {
                            " "
                        },
                        icons,
                    )
                })
                .collect(),
            app.selected,
        ),
    };
    if app.list_mode != app.mode {
        let same_list = matches!(
            app.list_mode,
            Mode::Search | Mode::EditFilter | Mode::EditBase
        ) && matches!(app.mode, Mode::Search | Mode::EditFilter | Mode::EditBase);
        if !same_list {
            app.list_state = ListState::default();
        }
        app.list_mode = app.mode;
    }
    let has_selection = !items.is_empty()
        && !(app.mode == Mode::Profiles && app.profiles.is_empty())
        && !matches!(app.mode, Mode::EditFilter | Mode::EditBase);
    let target = has_selection.then(|| selected.min(items.len() - 1));
    if app.list_state.selected() != target {
        app.list_state.select(target);
    }
    let is_focused =
        !matches!(app.mode, Mode::Browse | Mode::Search) || app.focused_panel == Panel::Tree;
    let highlight = if is_focused {
        Style::default()
            .bg(Color::DarkGray)
            .fg(Color::White)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    frame.render_stateful_widget(
        List::new(items)
            .block(Block::bordered().title(left_title).border_style(
                if matches!(app.mode, Mode::Browse | Mode::Search)
                    && app.focused_panel == Panel::Tree
                {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default()
                },
            ))
            .highlight_style(highlight),
        middle[0],
        &mut app.list_state,
    );
    if app.mode == Mode::Connect {
        let field = app.connection_field();
        let prefix = match field {
            0 => "Server: ".len(),
            1 => "Username: ".len(),
            _ => "Password: ".len(),
        };
        let width = middle[0].width.saturating_sub(3 + prefix as u16) as usize;
        let visible = input_tail(&app.input, width);
        let length = unicode_width::UnicodeWidthStr::width(visible.as_str());
        let x = middle[0]
            .x
            .saturating_add(1 + prefix as u16 + length as u16)
            .min(middle[0].right().saturating_sub(2));
        let y = middle[0].y.saturating_add(1 + field as u16);
        frame.set_cursor_position((x, y));
    }
    if app.mode == Mode::SaveProfile {
        let visible = input_tail(&app.input, middle[0].width.saturating_sub(9) as usize);
        let x = middle[0]
            .x
            .saturating_add(
                1 + "Name: ".len() as u16
                    + unicode_width::UnicodeWidthStr::width(visible.as_str()) as u16,
            )
            .min(middle[0].right().saturating_sub(2));
        frame.set_cursor_position((x, middle[0].y.saturating_add(1)));
    }
    let editing = matches!(app.mode, Mode::EditFilter | Mode::EditBase);
    let mut lines = vec![];
    if searching && app.results.is_empty() && !editing {
        lines.push(Line::raw("No results. Press s to search."));
    }
    if !editing {
        if let Some(entry) = app.selected_entry() {
            for (key, values) in &entry.attributes {
                for (i, value) in values.iter().enumerate() {
                    if value.starts_with("base64:") && !app.show_binary {
                        continue;
                    }
                    let label = if i == 0 { key.as_str() } else { "" };
                    let interpreted = display_value(
                        key,
                        value,
                        app.schema
                            .get(&key.split(';').next().unwrap_or(key).to_ascii_lowercase())
                            .map(String::as_str),
                    );
                    let shown = if key.eq_ignore_ascii_case("distinguishedName") {
                        display_dn_wrappable(&interpreted)
                    } else {
                        interpreted.clone()
                    };
                    lines.push(Line::raw(format!("{label:<26} {shown}")));
                    if interpreted != *value && !value.starts_with("base64:") {
                        lines.push(Line::styled(
                            format!("{:26} {}", "", value),
                            Style::default().fg(Color::Gray),
                        ));
                    }
                }
            }
        } else if !matches!(app.mode, Mode::Search | Mode::EditFilter | Mode::EditBase) {
            lines.push(Line::raw("Select a directory object"));
        }
    }
    let right_title = if app.mode == Mode::EditFilter {
        "Editing LDAP Filter".to_owned()
    } else if app.mode == Mode::EditBase {
        "Editing Base DN".to_owned()
    } else {
        app.selected_entry()
            .map(|entry| entry.dn.clone())
            .unwrap_or_default()
    };
    let has_attribute_header = !editing && app.selected_entry().is_some();
    let inner = Rect {
        x: middle[1].x.saturating_add(1),
        y: middle[1].y.saturating_add(1),
        width: middle[1].width.saturating_sub(2),
        height: middle[1].height.saturating_sub(2),
    };
    let body = Rect {
        y: inner.y.saturating_add(u16::from(has_attribute_header)),
        height: inner.height.saturating_sub(u16::from(has_attribute_header)),
        ..inner
    };
    let rendered_rows = wrapped_row_count(&lines, body.width as usize);
    app.inspector_max_scroll = rendered_rows
        .saturating_sub(body.height as usize)
        .min(u16::MAX as usize) as u16;
    app.attribute_scroll = app.attribute_scroll.min(app.inspector_max_scroll);
    frame.render_widget(Clear, middle[1]);
    frame.render_widget(
        Block::bordered().title(right_title).border_style(
            if matches!(app.mode, Mode::Browse | Mode::Search)
                && app.focused_panel == Panel::Inspector
            {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default()
            },
        ),
        middle[1],
    );
    if has_attribute_header {
        frame.render_widget(
            Paragraph::new("ATTRIBUTE                  VALUE")
                .style(Style::default().add_modifier(Modifier::BOLD)),
            Rect { height: 1, ..inner },
        );
    }
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((app.attribute_scroll, 0)),
        body,
    );
    if app.search_menu && app.mode == Mode::Search {
        let scope_menu = app.search_focus == SearchFocus::Scope;
        let options: &[&str] = if scope_menu {
            &["Base", "One level", "Subtree"]
        } else {
            &["All", "50", "100", "500", "1000"]
        };
        let selected = if scope_menu {
            app.scope as usize
        } else {
            LIMITS.iter().position(|n| *n == app.limit).unwrap_or(0)
        };
        let anchor = if scope_menu {
            app.regions.scope
        } else {
            app.regions.limit
        };
        let width = options
            .iter()
            .map(|option| unicode_width::UnicodeWidthStr::width(*option) as u16 + 4)
            .max()
            .unwrap_or(4);
        let popup = Rect::new(
            anchor
                .x
                .saturating_sub(1)
                .min(area.right().saturating_sub(width)),
            anchor.y.saturating_add(1),
            width,
            options.len() as u16 + 2,
        )
        .intersection(area);
        if !anchor.is_empty() && popup.width > 2 && popup.height > 2 {
            app.regions.menu = popup;
            let rows: Vec<ListItem> = options
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    ListItem::new(format!("{} {}", if i == selected { "▸" } else { " " }, v))
                })
                .collect();
            frame.render_widget(Clear, popup);
            frame.render_widget(
                List::new(rows)
                    .block(Block::bordered())
                    .highlight_style(Style::default().add_modifier(Modifier::REVERSED)),
                popup,
            );
        }
    }
    let help = match app.mode {
        Mode::Profiles => "↑↓ Select  Enter Connect  n New  d Remove  q Quit",
        Mode::SaveProfile => "Enter Save  Esc Cancel",
        Mode::RemoveProfile => "y Remove  n Cancel",
        Mode::Connect => "Enter Next/Connect  Esc Cancel",
        Mode::EditFilter | Mode::EditBase => "Enter Search  Esc Cancel",
        Mode::Search => {
            "Tab Next  Shift-Tab Previous  Enter Open/Select  ↑↓ Options  b Browse  q Quit"
        }
        Mode::RootDse => "b Browse  / Search  PgUp/PgDn Scroll  q Quit",
        Mode::Browse => "Tab Panel  ↑↓ Navigate  S Save connection  / Search  q Quit",
    };
    let available = sections[2].width as usize;
    let status = app.status.as_str();
    let help_width = unicode_width::UnicodeWidthStr::width(help);
    let separator = " | ";
    let separator_width = separator.len();
    let line = if status.is_empty() {
        help.to_owned()
    } else if available >= help_width + separator_width + 1 {
        let budget = available - help_width - separator_width;
        let mut status_part = String::new();
        for ch in status.chars() {
            if unicode_width::UnicodeWidthStr::width(status_part.as_str())
                + unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0)
                > budget
            {
                break;
            }
            status_part.push(ch);
        }
        format!("{status_part}{separator}{help}")
    } else if available >= help_width {
        help.to_owned()
    } else {
        let mut shortened = String::new();
        for ch in help.chars() {
            if unicode_width::UnicodeWidthStr::width(shortened.as_str())
                + unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0)
                > available
            {
                break;
            }
            shortened.push(ch);
        }
        shortened
    };
    frame.render_widget(Paragraph::new(line), sections[2]);
}
fn display_value(key: &str, value: &str, syntax: Option<&str>) -> String {
    let decoded = distinguished_core::attribute_decode::decode(key, value, syntax);
    let summary = decoded["summary"].as_str().unwrap_or(value);
    let details = decoded["details"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>();
    if details.is_empty() {
        summary.to_owned()
    } else {
        format!("{} · {}", summary, details.join(" · "))
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new();
    let mut terminal = ratatui::init();
    let restore_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = crossterm::execute!(io::stdout(), DisableMouseCapture);
        restore_hook(info);
    }));
    let result = (|| -> io::Result<()> {
        crossterm::execute!(io::stdout(), EnableMouseCapture)?;
        let mut previous_inspector = app.inspector_identity();
        let mut dirty = true;
        loop {
            if !dirty {
                if event::poll(Duration::from_millis(150))? {
                    match event::read()? {
                        Event::Key(key) if key.kind == KeyEventKind::Press => {
                            if !app.on_key(key.code) {
                                break;
                            }
                            dirty = true;
                        }
                        Event::Mouse(mouse) => {
                            if app.on_mouse(mouse, Instant::now()) {
                                dirty = true;
                            }
                        }
                        Event::Resize(..) => dirty = true,
                        _ => {}
                    }
                } else {
                    dirty = app.load_details();
                }
                continue;
            }
            dirty = false;
            let current_inspector = app.inspector_identity();
            let inspector_changed = current_inspector != previous_inspector;
            if inspector_changed {
                app.attribute_scroll = 0;
                previous_inspector = current_inspector;
            }
            let completed = terminal.draw(|frame| draw(frame, &mut app))?;
            if inspector_changed && app.mode == Mode::Browse {
                let sections = Layout::vertical([
                    Constraint::Length(1),
                    Constraint::Min(5),
                    Constraint::Length(1),
                ])
                .split(completed.area);
                let middle =
                    Layout::horizontal([Constraint::Percentage(38), Constraint::Percentage(62)])
                        .split(sections[1]);
                let area = middle[1];
                let cells: Vec<_> = (area.top()..area.bottom())
                    .flat_map(|y| (area.left()..area.right()).map(move |x| (x, y)))
                    .map(|(x, y)| (x, y, completed.buffer[(x, y)].clone()))
                    .collect();
                terminal
                    .backend_mut()
                    .draw(cells.iter().map(|(x, y, cell)| (*x, *y, cell)))?;
                Backend::flush(terminal.backend_mut())?;
            }
            let editing = match app.mode {
                Mode::Connect | Mode::SaveProfile | Mode::EditBase | Mode::EditFilter => true,
                Mode::Search => {
                    matches!(app.search_focus, SearchFocus::Base | SearchFocus::Filter)
                        && !app.search_menu
                }
                _ => false,
            };
            if editing {
                terminal.show_cursor()?;
            } else {
                terminal.hide_cursor()?;
            }
        }
        Ok(())
    })();
    let _ = crossterm::execute!(io::stdout(), DisableMouseCapture);
    ratatui::restore();
    result?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
    use ratatui::{backend::TestBackend, buffer::Buffer};

    fn app() -> App {
        App::with_profiles(Vec::new(), None)
    }
    fn node(dn: &str) -> Node {
        Node {
            entry: Entry {
                dn: dn.to_owned(),
                attributes: Vec::new(),
            },
            depth: 0,
            expanded: false,
            loaded: false,
            more: false,
            session: 0,
            details: None,
        }
    }
    fn container(dn: &str) -> Node {
        Node {
            entry: Entry::new(
                dn.to_owned(),
                vec![("hasSubordinates".to_owned(), vec!["TRUE".to_owned()])],
            ),
            loaded: true,
            ..node(dn)
        }
    }
    fn mouse(app: &mut App, kind: MouseEventKind, x: u16, y: u16, now: Instant) -> bool {
        app.on_mouse(
            MouseEvent {
                kind,
                column: x,
                row: y,
                modifiers: KeyModifiers::NONE,
            },
            now,
        )
    }
    fn click(app: &mut App, x: u16, y: u16, now: Instant) -> bool {
        mouse(app, MouseEventKind::Down(MouseButton::Left), x, y, now)
    }
    fn browse(nodes: Vec<Node>) -> App {
        let mut app = app();
        app.mode = Mode::Browse;
        app.nodes = nodes;
        app
    }
    fn render(terminal: &mut Terminal<TestBackend>, app: &mut App) {
        terminal.draw(|frame| draw(frame, app)).unwrap();
    }
    fn row(buffer: &Buffer, y: u16) -> String {
        (buffer.area.left()..buffer.area.right())
            .map(|x| buffer[(x, y)].symbol())
            .collect()
    }

    #[test]
    fn icon_modes_cover_every_object_kind() {
        let kinds = [
            Kind::Domain,
            Kind::OrganizationalUnit,
            Kind::Container,
            Kind::User,
            Kind::Group,
            Kind::Computer,
            Kind::Referral,
            Kind::Other,
        ];
        for kind in kinds {
            for mode in [IconMode::Unicode, IconMode::Nerd] {
                let (symbol, _) = object_icon(kind, mode);
                let width = unicode_width::UnicodeWidthStr::width(symbol);
                assert!((1..=2).contains(&width));
            }
            assert_eq!(object_icon(kind, IconMode::None).0, "");
        }
    }

    #[test]
    fn tree_icons_do_not_change_entry_selection() {
        let mut terminal = Terminal::new(TestBackend::new(80, 16)).unwrap();
        let mut app = browse(vec![node("CN=first"), node("CN=second")]);
        render(&mut terminal, &mut app);
        app.on_key(KeyCode::Down);
        render(&mut terminal, &mut app);
        assert_eq!(app.selected, 1);
        assert!(row(terminal.backend().buffer(), 3).contains("CN=second"));
    }

    #[test]
    fn inspector_identity_changes_with_directory_selection() {
        let mut app = browse(vec![node("OU=Admin,DC=example"), node("DC=example")]);
        let first = app.inspector_identity();
        app.selected = 1;
        assert_ne!(first, app.inspector_identity());
    }

    #[test]
    fn inspector_identity_changes_on_mode_switch_and_disconnect() {
        let mut app = browse(vec![node("DC=example")]);
        let browse_identity = app.inspector_identity();
        app.on_key(KeyCode::Char('r'));
        assert_ne!(browse_identity, app.inspector_identity());
        app.on_key(KeyCode::Char('b'));
        assert_eq!(browse_identity, app.inspector_identity());
        app.on_key(KeyCode::Char('c'));
        assert_eq!(app.mode, Mode::Profiles);
        assert!(app.selected_entry().is_none());
        assert_ne!(browse_identity, app.inspector_identity());
    }

    #[test]
    fn wraps_at_unescaped_dn_commas() {
        assert_eq!(
            display_dn_wrappable("CN=Alice,DC=example,DC=com"),
            "CN=Alice, DC=example, DC=com"
        );
        assert_eq!(
            display_dn_wrappable("CN=Alice, DC=example"),
            "CN=Alice, DC=example"
        );
        assert_eq!(
            display_dn_wrappable(r"CN=Smith\,Alice,DC=example"),
            r"CN=Smith\,Alice, DC=example"
        );
        assert_eq!(
            display_dn_wrappable(r"CN=Smith\, Alice,OU=People,DC=example"),
            r"CN=Smith\, Alice, OU=People, DC=example"
        );
        assert_eq!(
            display_dn_wrappable(r"CN=Backslash\\,DC=example"),
            r"CN=Backslash\\, DC=example"
        );
    }

    #[test]
    fn tab_switches_focus_and_navigation_is_scoped() {
        let mut app = browse(vec![node("DC=one"), node("DC=two")]);
        app.inspector_max_scroll = 40;
        app.inspector_page_size = 12;
        assert_eq!(app.focused_panel, Panel::Tree);
        app.on_key(KeyCode::Down);
        assert_eq!(app.selected, 1);
        app.on_key(KeyCode::Tab);
        assert_eq!(app.focused_panel, Panel::Inspector);
        app.on_key(KeyCode::Down);
        assert_eq!(app.selected, 1);
        assert_eq!(app.attribute_scroll, 1);
        app.on_key(KeyCode::PageDown);
        assert_eq!(app.attribute_scroll, 13);
        app.on_key(KeyCode::Tab);
        app.on_key(KeyCode::PageUp);
        assert_eq!(app.selected, 0);
        assert_eq!(app.attribute_scroll, 0);
    }

    #[test]
    fn page_navigation_uses_viewport_height() {
        let mut app = browse((0..30).map(|i| node(&format!("CN={i}"))).collect());
        app.list_page_size = 7;
        app.on_key(KeyCode::PageDown);
        assert_eq!(app.selected, 7);
        app.on_key(KeyCode::PageUp);
        assert_eq!(app.selected, 0);
        app.on_key(KeyCode::Tab);
        app.inspector_max_scroll = 100;
        app.inspector_page_size = 9;
        app.on_key(KeyCode::PageDown);
        assert_eq!(app.attribute_scroll, 9);
        app.on_key(KeyCode::PageUp);
        assert_eq!(app.attribute_scroll, 0);
    }

    #[test]
    fn moving_up_after_scrolling_moves_the_selection_not_the_viewport() {
        let mut terminal = Terminal::new(TestBackend::new(80, 12)).unwrap();
        let mut app = browse((0..30).map(|i| node(&format!("CN={i}"))).collect());
        render(&mut terminal, &mut app);
        for _ in 0..15 {
            app.on_key(KeyCode::Down);
            render(&mut terminal, &mut app);
        }
        let offset = app.list_state.offset();
        assert!(offset > 0);
        app.on_key(KeyCode::Up);
        render(&mut terminal, &mut app);
        assert_eq!(app.list_state.selected(), Some(14));
        assert_eq!(app.list_state.offset(), offset);
    }

    #[test]
    fn inspector_title_is_the_selected_entry_dn() {
        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        let mut app = browse(vec![
            node("OU=Ops,DC=example,DC=com"),
            node("CN=Alice,DC=example,DC=com"),
        ]);
        render(&mut terminal, &mut app);
        assert!(row(terminal.backend().buffer(), 1).contains("OU=Ops,DC=example,DC=com"));
        app.on_key(KeyCode::Down);
        render(&mut terminal, &mut app);
        assert!(row(terminal.backend().buffer(), 1).contains("CN=Alice,DC=example,DC=com"));
    }

    #[test]
    fn attribute_header_stays_visible_and_scrolling_stops_at_the_last_line() {
        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        let attributes = (0..60)
            .map(|i| (format!("attr{i:02}"), vec!["v".to_owned()]))
            .collect();
        let mut app = browse(vec![Node {
            entry: Entry::new("CN=Many,DC=example".into(), attributes),
            ..node("")
        }]);
        render(&mut terminal, &mut app);
        assert!(app.inspector_max_scroll > 0);
        app.on_key(KeyCode::Tab);
        app.on_key(KeyCode::End);
        render(&mut terminal, &mut app);
        let last = app.inspector_max_scroll;
        app.on_key(KeyCode::PageDown);
        app.on_key(KeyCode::Down);
        assert_eq!(app.attribute_scroll, last);
        render(&mut terminal, &mut app);
        let buffer = terminal.backend().buffer();
        assert!(row(buffer, 2).contains("ATTRIBUTE"));
        assert!(row(buffer, 3).contains(&format!("attr{last:02}")));
        assert!(row(buffer, 17).contains("attr59"));
    }

    #[test]
    fn clicking_the_tree_selects_rows_and_toggles_containers() {
        let mut terminal = Terminal::new(TestBackend::new(80, 16)).unwrap();
        let mut app = browse(vec![container("DC=one"), node("CN=two")]);
        render(&mut terminal, &mut app);
        let list = app.regions.list;
        let now = Instant::now();
        assert!(click(&mut app, list.x + 6, list.y + 1, now));
        assert_eq!(app.selected, 1);
        assert!(!app.nodes[0].expanded);
        assert!(click(
            &mut app,
            list.x,
            list.y,
            now + Duration::from_secs(1)
        ));
        assert_eq!(app.selected, 0);
        assert!(app.nodes[0].expanded);
        render(&mut terminal, &mut app);
        let later = now + Duration::from_secs(2);
        assert!(click(&mut app, list.x + 6, list.y, later));
        assert!(app.nodes[0].expanded);
        assert!(click(
            &mut app,
            list.x + 6,
            list.y,
            later + Duration::from_millis(200)
        ));
        assert!(!app.nodes[0].expanded);
        let inspector = app.regions.inspector;
        assert!(click(
            &mut app,
            inspector.x + 2,
            inspector.y + 2,
            later + Duration::from_secs(1)
        ));
        assert_eq!(app.focused_panel, Panel::Inspector);
    }

    #[test]
    fn wheel_scrolls_the_pane_under_the_pointer() {
        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        let attributes = (0..60)
            .map(|i| (format!("attr{i:02}"), vec!["v".to_owned()]))
            .collect();
        let mut app = browse(vec![
            Node {
                entry: Entry::new("CN=Many,DC=example".into(), attributes),
                ..node("")
            },
            node("CN=other"),
        ]);
        render(&mut terminal, &mut app);
        let inspector = app.regions.inspector;
        let list = app.regions.list;
        let now = Instant::now();
        let down = MouseEventKind::ScrollDown;
        assert!(mouse(&mut app, down, inspector.x + 2, inspector.y + 2, now));
        assert_eq!(app.attribute_scroll, 1);
        assert_eq!(app.selected, 0);
        assert_eq!(app.focused_panel, Panel::Tree);
        assert!(mouse(&mut app, down, list.x + 1, list.y, now));
        assert_eq!(app.selected, 1);
        assert_eq!(app.attribute_scroll, 0);
        assert!(mouse(&mut app, down, list.x + 1, list.y, now));
        assert_eq!(app.selected, 1);
        assert!(mouse(
            &mut app,
            MouseEventKind::ScrollUp,
            list.x + 1,
            list.y,
            now
        ));
        assert_eq!(app.selected, 0);
    }

    #[test]
    fn clicking_search_fields_focuses_them_and_menus_select_options() {
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        let mut app = app();
        app.mode = Mode::Search;
        render(&mut terminal, &mut app);
        let now = Instant::now();
        let filter = app.regions.filter;
        assert!(click(&mut app, filter.x + 2, filter.y, now));
        assert_eq!(app.search_focus, SearchFocus::Filter);
        assert!(!app.search_menu);
        let scope = app.regions.scope;
        assert!(click(
            &mut app,
            scope.x,
            scope.y,
            now + Duration::from_secs(1)
        ));
        assert_eq!(app.search_focus, SearchFocus::Scope);
        assert!(app.search_menu);
        render(&mut terminal, &mut app);
        let menu = app.regions.menu;
        assert!(click(
            &mut app,
            menu.x + 1,
            menu.y + 1,
            now + Duration::from_secs(2)
        ));
        assert_eq!(app.scope, 0);
        assert!(!app.search_menu);
        render(&mut terminal, &mut app);
        let limit = app.regions.limit;
        assert!(click(
            &mut app,
            limit.x,
            limit.y,
            now + Duration::from_secs(3)
        ));
        assert_eq!(app.search_focus, SearchFocus::Limit);
        assert!(app.search_menu);
        render(&mut terminal, &mut app);
        let menu = app.regions.menu;
        assert!(click(
            &mut app,
            menu.x + 1,
            menu.y + 2,
            now + Duration::from_secs(4)
        ));
        assert_eq!(app.limit, 50);
        assert!(!app.search_menu);
        render(&mut terminal, &mut app);
        let list = app.regions.list;
        assert!(click(
            &mut app,
            list.x + 1,
            list.y,
            now + Duration::from_secs(5)
        ));
        assert_eq!(app.search_focus, SearchFocus::Results);
    }

    #[test]
    fn clicking_saved_connections_selects_and_double_click_opens() {
        let profile = |name: &str| Profile {
            id: name.to_owned(),
            name: name.to_owned(),
            server: format!("ldaps://{name}.example"),
            username: "reader".to_owned(),
            page_size: None,
        };
        let mut app = App::with_profiles(vec![profile("first"), profile("second")], None);
        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        render(&mut terminal, &mut app);
        let list = app.regions.chooser;
        let now = Instant::now();
        assert!(click(&mut app, list.x + 2, list.y + 3, now));
        assert_eq!(app.profile, 1);
        assert_eq!(app.mode, Mode::Profiles);
        assert!(click(
            &mut app,
            list.x + 2,
            list.y + 3,
            now + Duration::from_millis(200)
        ));
        assert_eq!(app.mode, Mode::Connect);
        assert_eq!(app.credentials.server, "ldaps://second.example");
        assert_eq!(app.connect_focus, 2);
        render(&mut terminal, &mut app);
        let username = app.regions.connect_fields[1];
        assert!(click(
            &mut app,
            username.x,
            username.y,
            now + Duration::from_secs(1)
        ));
        assert_eq!(app.connect_focus, 1);
        let cancel = app.regions.cancel_button;
        assert!(click(
            &mut app,
            cancel.x,
            cancel.y,
            now + Duration::from_secs(2)
        ));
        assert_eq!(app.mode, Mode::Profiles);
    }

    #[test]
    fn loaded_status_matches_the_gui_wording() {
        assert_eq!(
            loaded_status(3, "Users", false, false),
            "Loaded 3 objects under Users"
        );
        assert_eq!(
            loaded_status(200, "Users", true, true),
            "Loaded 200 objects under Users (more available)"
        );
        assert_eq!(
            loaded_status(1000, "Users", false, true),
            "Loaded 1000 objects under Users (server size limit reached)"
        );
    }

    #[test]
    fn scope_sits_on_the_base_dn_row() {
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        let mut app = app();
        app.mode = Mode::Search;
        app.base = "DC=example,DC=com".into();
        render(&mut terminal, &mut app);
        let buffer = terminal.backend().buffer();
        let base_row = row(buffer, app.regions.base.y);
        assert!(base_row.contains("Base DN"));
        assert!(base_row.contains("DC=example,DC=com"));
        assert!(base_row.contains("Scope"));
        assert!(base_row.contains("Subtree"));
        assert_eq!(app.regions.scope.y, app.regions.base.y);
        assert_eq!(app.regions.scope.right() + 1, app.regions.filter.right());
        assert!(row(buffer, app.regions.filter.y).contains("Filter"));
        assert!(row(buffer, app.regions.limit.y).contains("Results limit"));
        assert_eq!(app.regions.base.x, app.regions.filter.x);
        assert_eq!(app.regions.base.x, app.regions.limit.x);
    }

    #[test]
    fn tab_follows_the_visual_order_of_search_fields() {
        let mut app = app();
        app.mode = Mode::Search;
        app.search_focus = SearchFocus::Base;
        app.on_key(KeyCode::Tab);
        assert_eq!(app.search_focus, SearchFocus::Scope);
        app.on_key(KeyCode::Tab);
        assert_eq!(app.search_focus, SearchFocus::Filter);
        app.on_key(KeyCode::Tab);
        assert_eq!(app.search_focus, SearchFocus::Limit);
    }

    #[test]
    fn server_supplied_control_characters_never_reach_the_terminal() {
        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        let hostile = "\u{1b}]0;owned\u{7}\u{1b}[2J";
        let mut app = browse(vec![Node {
            entry: Entry::new(
                format!("CN={hostile},DC=example"),
                vec![
                    ("name".to_owned(), vec![hostile.to_owned()]),
                    ("description".to_owned(), vec![hostile.to_owned()]),
                ],
            ),
            ..node("")
        }]);
        app.status = hostile.to_owned();
        render(&mut terminal, &mut app);
        let buffer = terminal.backend().buffer();
        assert!(
            buffer
                .content
                .iter()
                .all(|cell| !cell.symbol().contains(char::is_control))
        );
        assert!(
            (0..buffer.area.height)
                .map(|y| row(buffer, y))
                .any(|line| line.contains("owned"))
        );
    }

    #[test]
    fn saving_is_refused_when_saved_connections_could_not_be_loaded() {
        let mut app = App::with_profiles(Vec::new(), Some("unreadable".into()));
        app.connected = true;
        app.input = "Name".into();
        app.save_profile();
        assert!(app.status.contains("not saving"));
        assert!(app.profiles.is_empty());
    }
}
