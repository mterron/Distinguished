mod backend;
use backend::{Credentials, Entry, Kind};
use std::{io, time::Duration};
use distinguished_core::profiles::{self, Profile};
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::{backend::Backend, prelude::*, widgets::{Block, Clear, Paragraph, List, ListItem, ListState, Wrap}};

#[derive(Clone)]
struct Node { entry:Entry, depth:usize, expanded:bool, loaded:bool, more:bool, session:u64, details:Option<Entry> }
#[derive(Clone,Copy,PartialEq,Debug)]
enum Mode { Profiles, Connect, Browse, Search, RootDse, EditFilter, EditBase, SaveProfile, RemoveProfile }
#[derive(Clone,Copy,PartialEq,Debug)]
enum Panel { Tree, Inspector }
struct App {
    profiles:Vec<Profile>, profile:usize, mode:Mode, credentials:Credentials,
    connected:bool, previous_mode:Mode,
    input:String, base:String, filter:String, scope:i32, limit:i32,
    root:Option<Entry>, nodes:Vec<Node>, selected:usize, results:Vec<Entry>, result_selected:usize,
    status:String, show_binary:bool, attribute_scroll:u16, inspector_max_scroll:u16,
    domain_name:Option<String>, focused_panel:Panel,
    schema:std::collections::HashMap<String,String>,
    list_state:ListState, list_mode:Mode,
    list_page_size:usize, inspector_page_size:u16,
}
fn load_profiles()->(Vec<Profile>,Option<String>) {
    match profiles::load() {Ok(list)=>(list,None),Err(e)=>(Vec::new(),Some(format!("Unable to load saved connections: {e}")))}
}
impl App {
    fn save_profile(&mut self) {
        if !self.connected {self.status="Connect before saving a connection".into();return;}
        let name=self.input.trim().to_owned();
        if name.is_empty(){self.status="Enter a connection name".into();return;}
        let mut updated=self.profiles.clone();
        let profile=Profile {
            id:updated.iter().find(|p|p.name.eq_ignore_ascii_case(&name)).map(|p|p.id.clone()).unwrap_or_else(profiles::new_id),
            name:name.clone(),server:self.credentials.server.clone(),username:self.credentials.username.clone(),
            page_size:Some(self.credentials.page_size),
        };
        match updated.iter().position(|p|p.id==profile.id) {Some(i)=>updated[i]=profile,None=>updated.push(profile)}
        match profiles::save(&updated) {
            Ok(())=>{self.profiles=updated;self.mode=self.previous_mode;self.input.clear();self.status="Connection saved (password excluded)".into();},
            Err(e)=>self.status=format!("Unable to save connection: {e}"),
        }
    }
    fn remove_profile(&mut self) {
        let Some(id)=self.profiles.get(self.profile).map(|p|p.id.clone()) else {self.mode=Mode::Profiles;return;};
        let updated:Vec<Profile>=self.profiles.iter().filter(|p|p.id!=id).cloned().collect();
        match profiles::save(&updated) {
            Ok(())=>{self.profiles=updated;self.profile=self.profile.min(self.profiles.len().saturating_sub(1));self.status="Saved connection removed".into();},
            Err(e)=>self.status=format!("Unable to remove connection: {e}"),
        }
        self.mode=Mode::Profiles;
    }
    fn new()->Self {
        let (profiles,load_error)=load_profiles();
        Self::with_profiles(profiles,load_error)
    }
    fn with_profiles(profiles:Vec<Profile>,load_error:Option<String>)->Self {
        let status=load_error.unwrap_or_else(||"Choose a connection; n: new, q: quit".into());
        Self {profiles,profile:0,mode:Mode::Profiles,connected:false,previous_mode:Mode::Browse,credentials:Credentials{server:String::new(),username:String::new(),password:String::new(),page_size:200},input:String::new(),base:String::new(),filter:"(objectClass=*)".into(),scope:2,limit:2000,root:None,nodes:vec![],selected:0,results:vec![],result_selected:0,status,show_binary:false,attribute_scroll:0,inspector_max_scroll:0,domain_name:None,focused_panel:Panel::Tree,schema:std::collections::HashMap::new(),
            list_state:ListState::default(),list_mode:Mode::Profiles,
            list_page_size:1,inspector_page_size:1}
    }
    fn choose(&mut self) {
        if let Some(p)=self.profiles.get(self.profile) {
            self.credentials.server=p.server.clone();self.credentials.username=p.username.clone();
            self.credentials.page_size=p.page_size.unwrap_or(200);
        } else {
            self.credentials.server.clear();self.credentials.username.clear();self.credentials.page_size=200;
        }
        self.credentials.password.clear();self.input.clear();self.mode=Mode::Connect;
        self.status=match self.connection_field() {
            0=>"Enter server URL, then press Enter",
            1=>"Enter username, then press Enter",
            _=>"Password focused. Type password, then press Enter",
        }.into();
    }
    fn connection_field(&self) -> usize {
        if self.credentials.server.is_empty() { 0 }
        else if self.credentials.username.is_empty() { 1 }
        else { 2 }
    }
    fn connect(&mut self) {
        self.credentials.password=std::mem::take(&mut self.input);
        if self.credentials.password.is_empty(){self.status="Password required".into();return;}
        self.connected=false;
        self.close_sessions();self.credentials.disconnect();
        self.status="Connecting to RootDSE…".into();
        match self.credentials.query("",0,"(objectClass=*)",1).map(|result|result.entries) {
            Ok(mut entries)=> {
                let Some(root)=entries.pop() else {self.status="RootDSE returned no entries".into();return;};
                let base=root.attr("defaultNamingContext").or_else(||root.attr("namingContexts")).map(str::to_owned);
                self.domain_name=None;self.schema.clear();
                match self.credentials.schema() {
                    Ok(schema)=>self.schema=schema,
                    Err(error)=>self.status=format!("Schema unavailable: {error}"),
                }
                self.root=Some(root);
                if let Some(base)=base {
                    self.base=base.clone();
                    match self.credentials.query(&base,0,"(objectClass=*)",1).map(|result|result.entries) {
                        Ok(mut domains)=> {
                            if let Some(entry)=domains.pop(){
                                self.domain_name=entry.attr("dc").map(str::to_owned);
                                let details=Some(entry.clone());
                                self.nodes=vec![Node{entry,depth:0,expanded:false,loaded:false,more:false,session:0,details}];
                                self.selected=0;
                            }
                        }
                        Err(e)=>{self.status=e;return;}
                    }
                }
                self.connected=true;
                self.mode=Mode::Browse;self.focused_panel=Panel::Tree;self.status="Connected. Right/Enter: expand, /: search, r: RootDSE".into();
            }
            Err(e)=>{self.status=e;self.credentials.password.clear();}
        }
    }
    fn inspector_identity(&self) -> (u8, Option<String>, bool) {
        let detailed=self.mode==Mode::Browse && self.nodes.get(self.selected).is_some_and(|n|n.details.is_some());
        (self.mode as u8, self.selected_entry().map(|entry| entry.dn.clone()), detailed)
    }
    fn load_details(&mut self) -> bool {
        if self.mode!=Mode::Browse {return false;}
        let i=self.selected;
        let Some(node)=self.nodes.get(i) else {return false;};
        if node.details.is_some() {return false;}
        let details=if node.entry.kind()==Kind::Referral {
            node.entry.clone()
        } else {
            let dn=node.entry.dn.clone();
            match self.credentials.read_entry(&dn) {
                Ok(entry)=>entry,
                Err(e)=>{self.status=e;self.nodes[i].entry.clone()}
            }
        };
        self.nodes[i].details=Some(details);
        true
    }
    fn selected_entry(&self)->Option<&Entry> {
        match self.mode {
            Mode::RootDse=>self.root.as_ref(),
            Mode::Search|Mode::EditFilter|Mode::EditBase=>self.results.get(self.result_selected),
            _=>self.nodes.get(self.selected).map(|n|n.details.as_ref().unwrap_or(&n.entry))
        }
    }
    fn close_sessions(&mut self){for n in &mut self.nodes {backend::close_page(n.session);n.session=0;}}
    fn expand(&mut self){
        let Some(node)=self.nodes.get(self.selected) else {return;};
        if !node.entry.container(){return;}
        if node.expanded {self.collapse();return;}
        if node.loaded {self.nodes[self.selected].expanded=true;return;}
        let base=node.entry.dn.clone();let depth=node.depth+1;
        match self.credentials.start_page(&base){
            Ok(page)=>{let i=self.selected;self.nodes[i].loaded=true;self.nodes[i].expanded=true;
                self.nodes[i].more=page.more;self.nodes[i].session=page.session;
                self.status=if page.truncated {"Server size limit reached; not all children are shown".into()} else {"Loaded directory children".into()};
                let additions=page.entries.into_iter().map(|entry|Node{entry,depth,expanded:false,loaded:false,more:false,session:0,details:None});
                self.nodes.splice(i+1..i+1,additions);}
            Err(e)=>self.status=e,
        }
    }
    fn collapse(&mut self){
        if self.nodes.is_empty(){return;}
        let i=self.selected;let depth=self.nodes[i].depth;
        if self.nodes[i].expanded {
            self.nodes[i].expanded=false;
            let mut end=i+1;while end<self.nodes.len()&&self.nodes[end].depth>depth{end+=1;}
            for node in self.nodes.drain(i+1..end){backend::close_page(node.session);}
            backend::close_page(self.nodes[i].session);self.nodes[i].session=0;
            self.nodes[i].loaded=false;self.nodes[i].more=false;
        } else if let Some(parent)=(0..i).rev().find(|&j|self.nodes[j].depth<depth){self.selected=parent;}
    }
    fn more(&mut self){
        let i=self.selected;
        let Some(node)=self.nodes.get(i) else{return;};
        if !node.more || node.session==0{return;}
        let session=node.session;let depth=node.depth+1;
        match backend::next_page(session){
            Ok(page)=>{
                let mut end=i+1;while end<self.nodes.len()&&self.nodes[end].depth>self.nodes[i].depth{end+=1;}
                let existing:std::collections::HashSet<_>=self.nodes[i+1..end].iter().map(|n|n.entry.dn.to_ascii_lowercase()).collect();
                let additions=page.entries.into_iter().filter(|e|!existing.contains(&e.dn.to_ascii_lowercase()))
                    .map(|entry|Node{entry,depth,expanded:false,loaded:false,more:false,session:0,details:None});
                self.nodes.splice(end..end,additions);
                self.nodes[i].more=page.more;self.nodes[i].session=page.session;
                self.status=if page.truncated {"Server size limit reached; not all children are shown".into()} else {"Loaded next LDAP page".into()};
            }
            Err(e)=>{self.nodes[i].more=false;self.nodes[i].session=0;self.status=format!("{e} (collapse and expand to reload)");}
        }
    }
    fn search(&mut self){
        match self.credentials.query(&self.base,self.scope,&self.filter,self.limit){
            Ok(result)=>{self.results=result.entries;self.result_selected=0;self.mode=Mode::Search;self.focused_panel=Panel::Tree;
                self.status=format!("{} search results (limit {}){}",self.results.len(),self.limit,
                    if result.truncated {"; truncated by the server's size limit"} else {""});}
            Err(e)=>{self.status=e;self.mode=Mode::Search;},
        }
    }
    fn on_key(&mut self,key:KeyCode)->bool{
        if matches!(self.mode, Mode::Browse | Mode::Search) && key==KeyCode::Tab {
            self.focused_panel = match self.focused_panel {
                Panel::Tree => Panel::Inspector,
                Panel::Inspector => Panel::Tree,
            };
            return true;
        }
        if matches!(self.mode, Mode::Browse | Mode::Search) {
            if self.focused_panel==Panel::Inspector {
                match key {
                    KeyCode::Up => self.attribute_scroll=self.attribute_scroll.saturating_sub(1),
                    KeyCode::Down => self.attribute_scroll=self.attribute_scroll.saturating_add(1).min(self.inspector_max_scroll),
                    KeyCode::PageUp => self.attribute_scroll=self.attribute_scroll.saturating_sub(self.inspector_page_size),
                    KeyCode::PageDown => self.attribute_scroll=self.attribute_scroll.saturating_add(self.inspector_page_size).min(self.inspector_max_scroll),
                    KeyCode::Home => self.attribute_scroll=0,
                    KeyCode::End => self.attribute_scroll=self.inspector_max_scroll,
                    KeyCode::Left | KeyCode::Right | KeyCode::Enter => {},
                    _ => {},
                }
                if matches!(key,KeyCode::Up|KeyCode::Down|KeyCode::PageUp|KeyCode::PageDown|KeyCode::Home|KeyCode::End|KeyCode::Left|KeyCode::Right|KeyCode::Enter) {return true;}
            } else if matches!(key,KeyCode::PageUp|KeyCode::PageDown|KeyCode::Home|KeyCode::End) {
                let size=self.list_page_size;
                let (selected,count)=if self.mode==Mode::Search {
                    (&mut self.result_selected,self.results.len())
                } else {(&mut self.selected,self.nodes.len())};
                *selected=match key {
                    KeyCode::PageUp=>selected.saturating_sub(size),
                    KeyCode::PageDown=>selected.saturating_add(size).min(count.saturating_sub(1)),
                    KeyCode::Home=>0,
                    KeyCode::End=>count.saturating_sub(1),
                    _=>*selected,
                };
                self.attribute_scroll=0;
                return true;
            }
        }
        match self.mode {
            Mode::Profiles=>match key {
                KeyCode::Char('q')|KeyCode::Esc=>return false,
                KeyCode::Up=>self.profile=self.profile.saturating_sub(1),
                KeyCode::Down=>if self.profile+1<self.profiles.len(){self.profile+=1},
                KeyCode::Enter=>if !self.profiles.is_empty(){self.choose()},
                KeyCode::Delete|KeyCode::Char('d')=>if !self.profiles.is_empty(){self.mode=Mode::RemoveProfile;self.status="Remove saved connection? y Confirm  n Cancel".into();},
                KeyCode::Char('n')=>{self.credentials.server.clear();self.credentials.username.clear();self.profile=self.profiles.len();self.choose();},
                _=>{}
            },
            Mode::RemoveProfile=>match key {
                KeyCode::Char('y')=>self.remove_profile(),
                KeyCode::Char('n')|KeyCode::Esc=>self.mode=Mode::Profiles,
                _=>{},
            },
            Mode::SaveProfile=>match key {
                KeyCode::Esc=>{self.input.clear();self.mode=self.previous_mode;},
                KeyCode::Enter=>self.save_profile(),
                KeyCode::Backspace=>{self.input.pop();},
                KeyCode::Char(c)=>self.input.push(c),
                _=>{},
            },
            Mode::Connect=>match key {
                KeyCode::Esc=>{self.input.clear();self.mode=Mode::Profiles;},
                KeyCode::Enter=>{
                    if self.credentials.server.is_empty(){self.credentials.server=std::mem::take(&mut self.input);self.status="Enter username, then Enter".into();}
                    else if self.credentials.username.is_empty(){self.credentials.username=std::mem::take(&mut self.input);self.status="Enter password, then Enter".into();}
                    else {self.connect();}
                },
                KeyCode::Backspace=>{self.input.pop();},
                KeyCode::Char(c)=>self.input.push(c),
                _=>{}
            },
            Mode::EditFilter|Mode::EditBase=>match key {
                KeyCode::Esc=>{self.input.clear();self.mode=Mode::Search;},
                KeyCode::Enter=>{
                    let updated=std::mem::take(&mut self.input);
                    if self.mode==Mode::EditFilter {self.filter=updated;} else {self.base=updated;}
                    self.search();
                },
                KeyCode::Backspace=>{self.input.pop();},KeyCode::Char(c)=>self.input.push(c),_=>{}
            },
            _=>match key {
                KeyCode::Char('q')=>return false,
                KeyCode::Char('S') if self.connected=>{self.previous_mode=self.mode;self.mode=Mode::SaveProfile;self.input=self.credentials.server.clone();},
                KeyCode::Char('c')=>{self.connected=false;self.close_sessions();self.credentials.disconnect();self.credentials.password.clear();self.input.clear();self.mode=Mode::Profiles;self.nodes.clear();self.results.clear();self.root=None;self.attribute_scroll=0;self.inspector_max_scroll=0;self.domain_name=None;self.schema.clear();},
                KeyCode::Char('b')=>{self.mode=Mode::Browse;self.focused_panel=Panel::Tree;},
                KeyCode::Char('r')=>{self.mode=Mode::RootDse;self.focused_panel=Panel::Inspector;},
                KeyCode::Char('/')=>{self.mode=Mode::Search;self.focused_panel=Panel::Tree;self.attribute_scroll=0;},
                KeyCode::Char('f') if self.mode==Mode::Search=>{self.input=self.filter.clone();self.mode=Mode::EditFilter;self.status="Editing LDAP filter (Enter to search, Esc to cancel)".into();},
                KeyCode::Char('d') if self.mode==Mode::Search=>{self.input=self.base.clone();self.mode=Mode::EditBase;self.status="Editing base DN (Enter to search, Esc to cancel)".into();},
                KeyCode::Char('s') if self.mode==Mode::Search=>self.search(),
                KeyCode::Char('t') if self.mode==Mode::Search=>self.scope=(self.scope+1)%3,
                KeyCode::Char('m') if self.mode==Mode::Browse && self.focused_panel==Panel::Tree=>self.more(),
                KeyCode::Char('x')=>self.show_binary=!self.show_binary,
                KeyCode::PageDown=>self.attribute_scroll=self.attribute_scroll.saturating_add(12).min(self.inspector_max_scroll),
                KeyCode::PageUp=>self.attribute_scroll=self.attribute_scroll.saturating_sub(12),
                KeyCode::Up=>{if self.mode==Mode::Search{self.result_selected=self.result_selected.saturating_sub(1)}else{self.selected=self.selected.saturating_sub(1)}self.attribute_scroll=0;},
                KeyCode::Down=>{if self.mode==Mode::Search{self.result_selected=(self.result_selected+1).min(self.results.len().saturating_sub(1))}else{self.selected=(self.selected+1).min(self.nodes.len().saturating_sub(1))}self.attribute_scroll=0;},
                KeyCode::Left if self.mode==Mode::Browse && self.focused_panel==Panel::Tree=>self.collapse(),
                KeyCode::Right|KeyCode::Enter if self.mode==Mode::Browse && self.focused_panel==Panel::Tree=>self.expand(),
                _=>{}
            }
        }
        true
    }
}
impl Drop for App {fn drop(&mut self){self.close_sessions();self.credentials.disconnect();self.credentials.password.clear();}}
fn wrapped_row_count(lines: &[Line<'_>], width: usize) -> usize {
    if width == 0 { return 0; }
    lines.iter().map(|line| {
        let text = line.spans.iter().map(|span|span.content.as_ref()).collect::<String>();
        text.split('\n').map(|segment| {
            let cells = unicode_width::UnicodeWidthStr::width(segment);
            cells.max(1).div_ceil(width)
        }).sum::<usize>()
    }).sum()
}

fn display_dn_wrappable(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut backslashes = 0usize;
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        result.push(ch);
        if ch == ',' && backslashes % 2 == 0 &&
            !chars.peek().is_some_and(|next| next.is_whitespace()) {
            result.push(' ');
        }
        if ch == '\\' { backslashes += 1; } else { backslashes = 0; }
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IconMode { Unicode, Nerd, None }

fn icon_mode() -> IconMode {
    match std::env::var("DN_ICONS").unwrap_or_default().to_ascii_lowercase().as_str() {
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
            Kind::Other => ("◇", None),
        },
        IconMode::Nerd => match kind {
            Kind::Domain => ("󰖟", Some(Color::Green)),
            Kind::OrganizationalUnit => ("󰉋", Some(Color::Yellow)),
            Kind::Container => ("󰉋", None),
            Kind::User => ("󰀄", Some(Color::Blue)),
            Kind::Group => ("󰡉", Some(Color::LightYellow)),
            Kind::Computer => ("󰍹", Some(Color::Cyan)),
            Kind::Referral => ("󰁔", None),
            Kind::Other => ("󰈙", None),
        },
    }
}

fn entry_item(entry: &Entry, depth: usize, disclosure: &str, mode: IconMode) -> ListItem<'static> {
    let (symbol, tint) = object_icon(entry.kind(), mode);
    let mut spans = vec![Span::raw(format!("{}{} ", "  ".repeat(depth), disclosure))];
    if mode != IconMode::None {
        let icon = Span::styled(symbol.to_owned(), tint.map_or(Style::default(), |color| Style::default().fg(color)));
        spans.push(icon);
        let width = unicode_width::UnicodeWidthStr::width(symbol);
        spans.push(Span::raw(" ".repeat(3usize.saturating_sub(width))));
    }
    spans.push(Span::raw(entry.label()));
    ListItem::new(Line::from(spans))
}

fn draw(frame:&mut Frame,app:&mut App){
    let area=frame.area();
    let sections=Layout::vertical([Constraint::Length(1),Constraint::Min(5),Constraint::Length(1)]).split(area);
    frame.render_widget(Paragraph::new(" 🎩 Distinguished "), sections[0]);
    if let Some(domain) = &app.domain_name {
        let connected = format!("Connected to: {domain} ");
        frame.render_widget(Paragraph::new(connected).alignment(Alignment::Right), sections[0]);
    }
    let middle=Layout::horizontal([Constraint::Percentage(38),Constraint::Percentage(62)]).split(sections[1]);
    app.list_page_size=usize::from(middle[0].height.saturating_sub(2)).max(1);
    app.inspector_page_size=middle[1].height.saturating_sub(2).max(1);
    let icons = icon_mode();
    let (left_title,items,selected):(String,Vec<ListItem>,usize)=match app.mode {
        Mode::Profiles=> ("Saved connections".into(),if app.profiles.is_empty(){vec![ListItem::new("No saved connections. Press n to create one.")]}else{app.profiles.iter().map(|p|ListItem::new(format!("{}  {}",p.name,p.server))).collect()},app.profile),
        Mode::SaveProfile=>("Save connection".into(),vec![ListItem::new(format!("Name: {}",app.input)),ListItem::new("Enter Save   Esc Cancel")],0),
        Mode::RemoveProfile=>("Remove saved connection?".into(),vec![ListItem::new("y Remove   n Cancel")],0),
        Mode::Connect=>{
            let focus=app.connection_field();
            let server=if focus==0 {app.input.as_str()}else{app.credentials.server.as_str()};
            let username=if focus==1 {app.input.as_str()}else{app.credentials.username.as_str()};
            let password=if focus==2 {"*".repeat(app.input.chars().count())}else{String::new()};
            let items=vec![
                ListItem::new(format!("Server: {server}")),
                ListItem::new(format!("Username: {username}")),
                ListItem::new(format!("Password: {password}")),
            ];
            ("Connect".into(),items,focus)
        },
        Mode::Search|Mode::EditFilter|Mode::EditBase=>(format!("Search [{}]",app.results.len()),app.results.iter().map(|e|entry_item(e, 0, " ", icons)).collect(),app.result_selected),
        Mode::RootDse=>("RootDSE".into(),Vec::new(),0),
        Mode::Browse=>(String::new(),app.nodes.iter().map(|n|entry_item(&n.entry, n.depth, if n.entry.container(){if n.expanded{"▾"}else{"▸"}}else{" "}, icons)).collect(),app.selected),
    };
    if app.list_mode != app.mode {
        let same_list = matches!(app.list_mode, Mode::Search|Mode::EditFilter|Mode::EditBase)
            && matches!(app.mode, Mode::Search|Mode::EditFilter|Mode::EditBase);
        if !same_list { app.list_state = ListState::default(); }
        app.list_mode = app.mode;
    }
    let has_selection = !items.is_empty()
        && !(app.mode==Mode::Profiles && app.profiles.is_empty())
        && !matches!(app.mode,Mode::EditFilter|Mode::EditBase);
    let target = has_selection.then(|| selected.min(items.len()-1));
    if app.list_state.selected() != target { app.list_state.select(target); }
    let is_focused = !matches!(app.mode,Mode::Browse|Mode::Search)
        || app.focused_panel==Panel::Tree;
    let highlight = if is_focused {
        Style::default().bg(Color::DarkGray).fg(Color::White).add_modifier(Modifier::BOLD)
    } else { Style::default() };
    frame.render_stateful_widget(List::new(items).block(Block::bordered().title(left_title).border_style(
        if matches!(app.mode,Mode::Browse|Mode::Search) && app.focused_panel==Panel::Tree {
            Style::default().fg(Color::Yellow)
        } else {Style::default()}
    )).highlight_style(highlight),middle[0],&mut app.list_state);
    if app.mode==Mode::Connect {
        let field=app.connection_field();
        let prefix=match field {0=>"Server: ".len(),1=>"Username: ".len(),_=>"Password: ".len()};
        let length=unicode_width::UnicodeWidthStr::width(app.input.as_str());
        let x=middle[0].x.saturating_add(1+prefix as u16+length as u16)
            .min(middle[0].right().saturating_sub(2));
        let y=middle[0].y.saturating_add(1+field as u16);
        frame.set_cursor_position((x,y));
    }
    if app.mode==Mode::SaveProfile {
        let x=middle[0].x.saturating_add(1+"Name: ".len() as u16+
            unicode_width::UnicodeWidthStr::width(app.input.as_str()) as u16)
            .min(middle[0].right().saturating_sub(2));
        frame.set_cursor_position((x,middle[0].y.saturating_add(1)));
    }
    let editing=matches!(app.mode,Mode::EditFilter|Mode::EditBase);
    let mut lines=vec![];
    if matches!(app.mode,Mode::Search|Mode::EditFilter|Mode::EditBase) {
        lines.push(Line::styled("SEARCH",Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)));
        lines.push(Line::raw(format!("Base DN: {}",if app.mode==Mode::EditBase{app.input.as_str()}else{app.base.as_str()})));
        lines.push(Line::raw(format!("Filter: {}",if app.mode==Mode::EditFilter{app.input.as_str()}else{app.filter.as_str()})));
        lines.push(Line::raw(format!("Scope: {}",match app.scope {0=>"Base",1=>"One level",_=>"Subtree"})));
        lines.push(Line::raw(""));
        if editing {
            lines.push(Line::styled("Editing highlighted field · Enter: search · Esc: cancel",Style::default().fg(Color::Yellow)));
        } else if app.results.is_empty() {
            lines.push(Line::styled("No results. Press s to search, f to edit filter, d to edit base.",Style::default().fg(Color::Gray)));
        }
    }
    if !editing {
      if let Some(entry)=app.selected_entry() {
        for (key,values) in &entry.attributes {
            for (i,value) in values.iter().enumerate(){
                if value.starts_with("base64:") && !app.show_binary {continue;}
                let label=if i==0{key.as_str()}else{""};
                let interpreted=display_value(key,value,app.schema.get(&key.split(';').next().unwrap_or(key).to_ascii_lowercase()).map(String::as_str));
                let shown = if key.eq_ignore_ascii_case("distinguishedName") {
                    display_dn_wrappable(&interpreted)
                } else {
                    interpreted.clone()
                };
                lines.push(Line::raw(format!("{label:<26} {shown}")));
                if interpreted!=*value && !value.starts_with("base64:"){
                    lines.push(Line::styled(format!("{:26} {}","",value),Style::default().fg(Color::Gray)));
                }
            }
        }
      } else if !matches!(app.mode,Mode::Search|Mode::EditFilter|Mode::EditBase) {
          lines.push(Line::raw("Select a directory object"));
      }
    }
    let right_title=if app.mode==Mode::EditFilter {"Editing LDAP Filter".to_owned()}
        else if app.mode==Mode::EditBase {"Editing Base DN".to_owned()}
        else {app.selected_entry().map(|entry| entry.dn.clone()).unwrap_or_default()};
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
    app.inspector_max_scroll = rendered_rows.saturating_sub(body.height as usize)
        .min(u16::MAX as usize) as u16;
    app.attribute_scroll = app.attribute_scroll.min(app.inspector_max_scroll);
    frame.render_widget(Clear, middle[1]);
    frame.render_widget(Block::bordered().title(right_title).border_style(
        if matches!(app.mode,Mode::Browse|Mode::Search) && app.focused_panel==Panel::Inspector {
            Style::default().fg(Color::Yellow)
        } else { Style::default() }
    ),middle[1]);
    if has_attribute_header {
        frame.render_widget(Paragraph::new("ATTRIBUTE                  VALUE")
            .style(Style::default().add_modifier(Modifier::BOLD)),
            Rect { height: 1, ..inner });
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap{trim:false})
        .scroll((app.attribute_scroll,0)),body);
    if editing {
        let prefix=if app.mode==Mode::EditBase {"Base DN: ".len()}else{"Filter: ".len()};
        let line=if app.mode==Mode::EditBase {2}else{3};
        let x=middle[1].x.saturating_add(1+prefix as u16+unicode_width::UnicodeWidthStr::width(app.input.as_str()) as u16)
            .min(middle[1].right().saturating_sub(2));
        let y=middle[1].y.saturating_add(line);
        frame.set_cursor_position((x,y));
    }
    let help = match app.mode {
        Mode::Profiles => "↑↓ Select  Enter Connect  n New  d Remove  q Quit",
        Mode::SaveProfile => "Enter Save  Esc Cancel",
        Mode::RemoveProfile => "y Remove  n Cancel",
        Mode::Connect => "Enter Next/Connect  Esc Cancel",
        Mode::EditFilter | Mode::EditBase => "Enter Search  Esc Cancel",
        Mode::Search => "Tab Panel  ↑↓ Navigate  S Save connection  f Filter  d Base  b Browse  q Quit",
        Mode::RootDse => "b Browse  / Search  PgUp/PgDn Scroll  q Quit",
        Mode::Browse => "Tab Panel  ↑↓ Navigate  S Save connection  / Search  q Quit",
    };
    let available = sections[2].width as usize;
    let status = app.status.as_str();
    let help_width = unicode_width::UnicodeWidthStr::width(help);
    let separator = " | ";
    let separator_width = separator.len();
    let line = if available >= help_width + separator_width + 1 {
        let budget = available - help_width - separator_width;
        let mut status_part = String::new();
        for ch in status.chars() {
            if unicode_width::UnicodeWidthStr::width(status_part.as_str())
                + unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0) > budget { break; }
            status_part.push(ch);
        }
        format!("{status_part}{separator}{help}")
    } else if available >= help_width {
        help.to_owned()
    } else {
        let mut shortened = String::new();
        for ch in help.chars() {
            if unicode_width::UnicodeWidthStr::width(shortened.as_str())
                + unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0) > available { break; }
            shortened.push(ch);
        }
        shortened
    };
    frame.render_widget(Paragraph::new(line),sections[2]);
}
fn display_value(key:&str,value:&str,syntax:Option<&str>)->String {
    let decoded=distinguished_core::attribute_decode::decode(key,value,syntax);
    let summary=decoded["summary"].as_str().unwrap_or(value);
    let details=decoded["details"].as_array().into_iter().flatten()
        .filter_map(|v|v.as_str()).collect::<Vec<_>>();
    if details.is_empty(){summary.to_owned()}else{format!("{} · {}",summary,details.join(" · "))}
}
fn main()->Result<(),Box<dyn std::error::Error>>{
    let mut app=App::new();
    let mut terminal=ratatui::init();
    let result=(||->io::Result<()> {
        let mut previous_inspector = app.inspector_identity();
        let mut dirty = true;
        loop {
            if !dirty {
                if event::poll(Duration::from_millis(150))? {
                    match event::read()? {
                        Event::Key(key) if key.kind==KeyEventKind::Press => {
                            if !app.on_key(key.code){break;}
                            dirty = true;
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
            let completed = terminal.draw(|frame|draw(frame,&mut app))?;
            if inspector_changed {
                let sections = Layout::vertical([
                    Constraint::Length(1), Constraint::Min(5), Constraint::Length(1),
                ]).split(completed.area);
                let middle = Layout::horizontal([
                    Constraint::Percentage(38), Constraint::Percentage(62),
                ]).split(sections[1]);
                let area = middle[1];
                let cells: Vec<_> = (area.top()..area.bottom())
                    .flat_map(|y| (area.left()..area.right()).map(move |x| (x, y)))
                    .map(|(x, y)| (x, y, completed.buffer[(x, y)].clone()))
                    .collect();
                terminal.backend_mut().draw(
                    cells.iter().map(|(x, y, cell)| (*x, *y, cell)),
                )?;
                Backend::flush(terminal.backend_mut())?;
            }
        }
        Ok(())
    })();
    ratatui::restore();
    result?;Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, buffer::Buffer};

    fn app() -> App { App::with_profiles(Vec::new(), None) }
    fn node(dn: &str) -> Node {
        Node { entry: Entry { dn: dn.to_owned(), attributes: Vec::new() }, depth: 0,
               expanded: false, loaded: false, more: false, session: 0, details: None }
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
        (buffer.area.left()..buffer.area.right()).map(|x| buffer[(x, y)].symbol()).collect()
    }

    #[test]
    fn icon_modes_cover_every_object_kind() {
        let kinds = [Kind::Domain, Kind::OrganizationalUnit, Kind::Container, Kind::User,
            Kind::Group, Kind::Computer, Kind::Referral, Kind::Other];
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
        assert_eq!(display_dn_wrappable("CN=Alice,DC=example,DC=com"), "CN=Alice, DC=example, DC=com");
        assert_eq!(display_dn_wrappable("CN=Alice, DC=example"), "CN=Alice, DC=example");
        assert_eq!(display_dn_wrappable(r"CN=Smith\,Alice,DC=example"), r"CN=Smith\,Alice, DC=example");
        assert_eq!(display_dn_wrappable(r"CN=Smith\, Alice,OU=People,DC=example"),
                   r"CN=Smith\, Alice, OU=People, DC=example");
        assert_eq!(display_dn_wrappable(r"CN=Backslash\\,DC=example"), r"CN=Backslash\\, DC=example");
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
        let mut app = browse(vec![node("OU=Ops,DC=example,DC=com"), node("CN=Alice,DC=example,DC=com")]);
        render(&mut terminal, &mut app);
        assert!(row(terminal.backend().buffer(), 1).contains("OU=Ops,DC=example,DC=com"));
        app.on_key(KeyCode::Down);
        render(&mut terminal, &mut app);
        assert!(row(terminal.backend().buffer(), 1).contains("CN=Alice,DC=example,DC=com"));
    }

    #[test]
    fn attribute_header_stays_visible_and_scrolling_stops_at_the_last_line() {
        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        let attributes = (0..60).map(|i| (format!("attr{i:02}"), vec!["v".to_owned()])).collect();
        let mut app = browse(vec![Node { entry: Entry::new("CN=Many,DC=example".into(), attributes), ..node("") }]);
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
}
