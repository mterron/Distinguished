use crate::{entry::Entry, schema};
use base64::{Engine, engine::general_purpose::STANDARD};
use ldap3::{
    LdapConn, LdapConnSettings, LdapError, ResultEntry, Scope, SearchEntry,
    adapters::PagedResults,
    controls::{Control, ControlType, PagedResults as PageControl},
    parse_refs,
    result::LdapResult,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        Mutex, MutexGuard, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

const PAGED_RESULTS_OID: &str = "1.2.840.113556.1.4.319";
const ALL_ATTRIBUTES: [&str; 2] = ["*", "+"];
const TREE_ATTRIBUTES: [&str; 3] = ["objectClass", "name", "hasSubordinates"];
const NO_ATTRIBUTES: [&str; 1] = ["1.1"];
const MAX_IDLE_CONNECTIONS: usize = 2;
const SIZE_LIMIT_EXCEEDED: u32 = 4;
const OPERATION_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone)]
pub struct Credentials {
    pub server: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug)]
pub struct Page {
    pub entries: Vec<Entry>,
    pub session: u64,
    pub more: bool,
    pub truncated: bool,
}

#[derive(Debug)]
pub struct QueryResult {
    pub entries: Vec<Entry>,
    pub truncated: bool,
}

pub use crate::schema::AttributeSyntax;

enum Failure {
    Transport(String),
    Server(String),
}

type Key = (String, String);

fn key(credentials: &Credentials) -> Key {
    (credentials.server.clone(), credentials.username.clone())
}

fn lock<T>(cell: &'static OnceLock<Mutex<T>>) -> MutexGuard<'static, T>
where
    T: Default,
{
    cell.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn validate(credentials: &Credentials) -> Result<(), String> {
    if !credentials.server.starts_with("ldaps://") {
        return Err("An ldaps:// URL is required".into());
    }
    if credentials.username.is_empty() || credentials.password.is_empty() {
        return Err("Username and password are required".into());
    }
    Ok(())
}

fn scope(value: i32) -> Result<Scope, String> {
    match value {
        0 => Ok(Scope::Base),
        1 => Ok(Scope::OneLevel),
        2 => Ok(Scope::Subtree),
        _ => Err("Invalid search scope".into()),
    }
}

fn page_size(value: i32) -> i32 {
    value.clamp(1, 1000)
}

static TLS_EXCEPTIONS: OnceLock<Mutex<HashSet<Key>>> = OnceLock::new();

pub fn set_tls_exception(server: &str, username: &str, enabled: bool) {
    let key = (server.to_owned(), username.to_owned());
    let changed = {
        let mut set = lock(&TLS_EXCEPTIONS);
        if enabled {
            set.insert(key)
        } else {
            set.remove(&key)
        }
    };
    if changed {
        disconnect(server, username);
    }
}

fn tls_exception(server: &str, username: &str) -> bool {
    lock(&TLS_EXCEPTIONS).contains(&(server.to_owned(), username.to_owned()))
}

fn bind(credentials: &Credentials) -> Result<LdapConn, String> {
    let settings = LdapConnSettings::new()
        .set_conn_timeout(Duration::from_secs(10))
        .set_no_tls_verify(tls_exception(&credentials.server, &credentials.username));
    let mut ldap = LdapConn::with_settings(settings, &credentials.server)
        .map_err(|e| format!("Connection/TLS: {e}"))?;
    let result = ldap
        .with_timeout(OPERATION_TIMEOUT)
        .simple_bind(&credentials.username, &credentials.password)
        .map_err(|e| format!("Simple bind: {e}"))?;
    if result.rc != 0 {
        let _ = ldap.unbind();
        return Err(format!(
            "Simple bind rejected (LDAP {}): {}",
            result.rc, result.text
        ));
    }
    Ok(ldap)
}

#[derive(Default)]
struct Pool {
    generation: u64,
    idle: Vec<LdapConn>,
}
static POOLS: OnceLock<Mutex<HashMap<Key, Pool>>> = OnceLock::new();

struct Connection {
    ldap: LdapConn,
    key: Key,
    generation: u64,
}

fn checkout(credentials: &Credentials) -> Result<(Connection, bool), String> {
    validate(credentials)?;
    let key = key(credentials);
    let (idle, generation) = {
        let mut pools = lock(&POOLS);
        let pool = pools.entry(key.clone()).or_default();
        (pool.idle.pop(), pool.generation)
    };
    match idle {
        Some(ldap) => Ok((
            Connection {
                ldap,
                key,
                generation,
            },
            true,
        )),
        None => Ok((
            Connection {
                ldap: bind(credentials)?,
                key,
                generation,
            },
            false,
        )),
    }
}

fn checkin(mut connection: Connection) {
    {
        let mut pools = lock(&POOLS);
        let pool = pools.entry(connection.key.clone()).or_default();
        if pool.generation == connection.generation && pool.idle.len() < MAX_IDLE_CONNECTIONS {
            pool.idle.push(connection.ldap);
            return;
        }
    }
    let _ = connection.ldap.unbind();
}

fn with_connection<T>(
    credentials: &Credentials,
    mut operation: impl FnMut(&mut LdapConn) -> Result<(T, bool), Failure>,
) -> Result<T, String> {
    let mut may_retry = true;
    loop {
        let (mut connection, reused) = checkout(credentials)?;
        match operation(&mut connection.ldap) {
            Ok((value, true)) => {
                checkin(connection);
                return Ok(value);
            }
            Ok((value, false)) => {
                let _ = connection.ldap.unbind();
                return Ok(value);
            }
            Err(Failure::Server(message)) => {
                checkin(connection);
                return Err(message);
            }
            Err(Failure::Transport(message)) => {
                let _ = connection.ldap.unbind();
                if !(reused && may_retry) {
                    return Err(message);
                }
                may_retry = false;
            }
        }
    }
}

pub fn disconnect(server: &str, username: &str) {
    let key = (server.to_owned(), username.to_owned());
    let idle = {
        let mut pools = lock(&POOLS);
        let pool = pools.entry(key.clone()).or_default();
        pool.generation += 1;
        std::mem::take(&mut pool.idle)
    };
    let sessions: Vec<PageSession> = {
        let mut sessions = lock(&SESSIONS);
        let ids: Vec<u64> = sessions
            .iter()
            .filter(|(_, s)| s.connection.key == key)
            .map(|(id, _)| *id)
            .collect();
        ids.into_iter()
            .filter_map(|id| sessions.remove(&id))
            .collect()
    };
    lock(&PAGING_SUPPORT).remove(&key);
    lock(&SCHEMA_CACHE).remove(&key);
    if idle.is_empty() && sessions.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for session in sessions {
            release(session);
        }
        for mut ldap in idle {
            let _ = ldap.unbind();
        }
    });
}

fn outcome(status: &LdapResult, context: &str) -> Result<bool, Failure> {
    match status.rc {
        0 => Ok(false),
        SIZE_LIMIT_EXCEEDED => Ok(true),
        rc => Err(Failure::Server(format!(
            "{context} failed (LDAP {rc}): {}",
            status.text
        ))),
    }
}

fn transport(context: &str) -> impl Fn(LdapError) -> Failure + '_ {
    move |e| Failure::Transport(format!("{context}: {e}"))
}

fn to_entry(item: ResultEntry) -> Entry {
    let entry = SearchEntry::construct(item);
    let mut attributes: HashMap<String, Vec<String>> = entry.attrs.into_iter().collect();
    for (name, values) in entry.bin_attrs {
        let encoded = values
            .into_iter()
            .map(|v| format!("base64:{}", STANDARD.encode(v)));
        attributes.entry(name).or_default().extend(encoded);
    }
    Entry::new(entry.dn, attributes.into_iter().collect())
}

fn convert(item: ResultEntry) -> Option<Entry> {
    if item.is_intermediate() {
        return None;
    }
    if item.is_ref() {
        return referral(parse_refs(item.0));
    }
    Some(to_entry(item))
}

fn search_entry(item: ResultEntry) -> Option<Entry> {
    if item.is_ref() {
        return None;
    }
    convert(item).filter(|entry| entry.kind() != crate::entry::Kind::Referral)
}

fn referral(urls: Vec<String>) -> Option<Entry> {
    let first = urls.first()?;
    let dn = referral_dn(first).unwrap_or_else(|| first.clone());
    Some(Entry::new(
        dn,
        vec![
            ("objectClass".into(), vec!["referral".into()]),
            ("ref".into(), urls),
        ],
    ))
}

fn referral_dn(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let (_, path) = rest.split_once('/')?;
    let encoded = path.split('?').next().unwrap_or_default();
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut index = 0;
    while index < encoded.len() {
        if encoded.as_bytes()[index] == b'%' {
            bytes.push(u8::from_str_radix(encoded.get(index + 1..index + 3)?, 16).ok()?);
            index += 3;
        } else {
            bytes.push(encoded.as_bytes()[index]);
            index += 1;
        }
    }
    String::from_utf8(bytes).ok().filter(|dn| !dn.is_empty())
}

#[allow(clippy::too_many_arguments)]
fn search(
    ldap: &mut LdapConn,
    base: &str,
    search_scope: Scope,
    filter: &str,
    attributes: &[&str],
    size: i32,
    max_entries: i32,
    paged: bool,
) -> Result<(QueryResult, bool), Failure> {
    let max = if max_entries <= 0 {
        usize::MAX
    } else {
        max_entries as usize
    };
    if !paged {
        let response = ldap
            .with_timeout(OPERATION_TIMEOUT)
            .search(base, search_scope, filter, attributes.to_vec())
            .map_err(transport("Search"))?;
        let mut truncated = outcome(&response.1, "Search")?;
        let mut entries: Vec<Entry> = response.0.into_iter().filter_map(search_entry).collect();
        truncated |= entries.len() > max;
        entries.truncate(max);
        return Ok((QueryResult { entries, truncated }, true));
    }
    let mut stream = ldap
        .with_timeout(OPERATION_TIMEOUT)
        .streaming_search_with(
            PagedResults::new(page_size(size)),
            base,
            search_scope,
            filter,
            attributes.to_vec(),
        )
        .map_err(transport("Paged search"))?;
    let mut entries = Vec::new();
    loop {
        match stream.next() {
            Ok(Some(item)) => {
                let Some(entry) = search_entry(item) else {
                    continue;
                };
                entries.push(entry);
                if entries.len() >= max {
                    return Ok((
                        QueryResult {
                            entries,
                            truncated: false,
                        },
                        false,
                    ));
                }
            }
            Ok(None) => break,
            Err(e) => return Err(transport("Paged search stream")(e)),
        }
    }
    let truncated = outcome(&stream.result(), "Paged search")?;
    Ok((QueryResult { entries, truncated }, true))
}

static PAGING_SUPPORT: OnceLock<Mutex<HashMap<Key, bool>>> = OnceLock::new();

fn supports_paging(credentials: &Credentials) -> Result<bool, String> {
    if let Some(&known) = lock(&PAGING_SUPPORT).get(&key(credentials)) {
        return Ok(known);
    }
    let root = with_connection(credentials, |ldap| {
        search(
            ldap,
            "",
            Scope::Base,
            "(objectClass=*)",
            &["supportedControl"],
            1,
            1,
            false,
        )
    })?;
    let controls = root
        .entries
        .first()
        .map(|entry| entry.values("supportedControl").to_vec())
        .unwrap_or_default();
    let supported = controls.is_empty() || controls.iter().any(|oid| oid == PAGED_RESULTS_OID);
    lock(&PAGING_SUPPORT).insert(key(credentials), supported);
    Ok(supported)
}

fn run(
    credentials: &Credentials,
    base: &str,
    search_scope: Scope,
    filter: &str,
    attributes: &[&str],
    size: i32,
    max_entries: i32,
) -> Result<QueryResult, String> {
    if search_scope != Scope::Base && base.is_empty() {
        return Err("Base DN is empty".into());
    }
    let paged = search_scope != Scope::Base && supports_paging(credentials)?;
    with_connection(credentials, |ldap| {
        search(
            ldap,
            base,
            search_scope,
            filter,
            attributes,
            size,
            max_entries,
            paged,
        )
    })
}

pub fn query(
    credentials: &Credentials,
    base: &str,
    search_scope: i32,
    filter: &str,
    size: i32,
    max_entries: i32,
) -> Result<QueryResult, String> {
    let search_scope = scope(search_scope)?;
    run(
        credentials,
        base,
        search_scope,
        filter,
        &ALL_ATTRIBUTES,
        size,
        max_entries,
    )
}

pub fn read_entry(credentials: &Credentials, dn: &str) -> Result<Entry, String> {
    run(
        credentials,
        dn,
        Scope::Base,
        "(objectClass=*)",
        &ALL_ATTRIBUTES,
        1,
        1,
    )?
    .entries
    .into_iter()
    .next()
    .ok_or_else(|| format!("{dn} was not found"))
}

struct PageSession {
    connection: Connection,
    base: String,
    cookie: Vec<u8>,
    size: i32,
}
static SESSIONS: OnceLock<Mutex<HashMap<u64, PageSession>>> = OnceLock::new();
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

fn fetch(session: &mut PageSession) -> Result<(Vec<Entry>, bool, bool), Failure> {
    let control = PageControl {
        size: session.size,
        cookie: session.cookie.clone(),
    };
    let response = session
        .connection
        .ldap
        .with_controls(control)
        .with_timeout(OPERATION_TIMEOUT)
        .search(
            &session.base,
            Scope::OneLevel,
            "(objectClass=*)",
            TREE_ATTRIBUTES.to_vec(),
        )
        .map_err(transport("Paged search"))?;
    let truncated = outcome(&response.1, "Paged search")?;
    let cookie = response
        .1
        .ctrls
        .iter()
        .find_map(|control| match control {
            Control(Some(ControlType::PagedResults), raw) => {
                Some(raw.parse::<PageControl>().cookie)
            }
            Control(None, raw) if raw.ctype == PAGED_RESULTS_OID => {
                Some(raw.parse::<PageControl>().cookie)
            }
            _ => None,
        })
        .unwrap_or_default();
    let more = !cookie.is_empty();
    session.cookie = cookie;
    Ok((
        response.0.into_iter().filter_map(convert).collect(),
        more,
        truncated,
    ))
}

fn release(mut session: PageSession) {
    if !session.cookie.is_empty() {
        let control = PageControl {
            size: 0,
            cookie: std::mem::take(&mut session.cookie),
        };
        let cancelled = session
            .connection
            .ldap
            .with_controls(control)
            .with_timeout(OPERATION_TIMEOUT)
            .search(
                &session.base,
                Scope::OneLevel,
                "(objectClass=*)",
                NO_ATTRIBUTES.to_vec(),
            );
        if cancelled.is_err() {
            let _ = session.connection.ldap.unbind();
            return;
        }
    }
    checkin(session.connection);
}

fn deliver(
    session: PageSession,
    entries: Vec<Entry>,
    more: bool,
    truncated: bool,
    id: Option<u64>,
) -> Page {
    if !more {
        checkin(session.connection);
        return Page {
            entries,
            session: 0,
            more,
            truncated,
        };
    }
    let id = id.unwrap_or_else(|| NEXT_SESSION.fetch_add(1, Ordering::Relaxed));
    lock(&SESSIONS).insert(id, session);
    Page {
        entries,
        session: id,
        more,
        truncated,
    }
}

pub fn page_start(credentials: &Credentials, base: &str, size: i32) -> Result<Page, String> {
    if !supports_paging(credentials)? {
        let result = run(
            credentials,
            base,
            Scope::OneLevel,
            "(objectClass=*)",
            &TREE_ATTRIBUTES,
            size,
            0,
        )?;
        return Ok(Page {
            entries: result.entries,
            session: 0,
            more: false,
            truncated: result.truncated,
        });
    }
    let mut may_retry = true;
    loop {
        let (connection, reused) = checkout(credentials)?;
        let mut session = PageSession {
            connection,
            base: base.to_owned(),
            cookie: Vec::new(),
            size: page_size(size),
        };
        match fetch(&mut session) {
            Ok((entries, more, truncated)) => {
                return Ok(deliver(session, entries, more, truncated, None));
            }
            Err(Failure::Server(message)) => {
                checkin(session.connection);
                return Err(message);
            }
            Err(Failure::Transport(message)) => {
                let _ = session.connection.ldap.unbind();
                if !(reused && may_retry) {
                    return Err(message);
                }
                may_retry = false;
            }
        }
    }
}

pub fn page_next(id: u64) -> Result<Page, String> {
    let mut session = lock(&SESSIONS)
        .remove(&id)
        .ok_or_else(|| "Paging session expired".to_string())?;
    match fetch(&mut session) {
        Ok((entries, more, truncated)) => Ok(deliver(session, entries, more, truncated, Some(id))),
        Err(Failure::Server(message)) => {
            checkin(session.connection);
            Err(message)
        }
        Err(Failure::Transport(message)) => {
            let _ = session.connection.ldap.unbind();
            Err(message)
        }
    }
}

pub fn page_close(id: u64) {
    let Some(session) = lock(&SESSIONS).remove(&id) else {
        return;
    };
    std::thread::spawn(move || release(session));
}

static SCHEMA_CACHE: OnceLock<Mutex<HashMap<Key, BTreeMap<String, AttributeSyntax>>>> =
    OnceLock::new();

pub fn load_schema(credentials: &Credentials) -> Result<BTreeMap<String, AttributeSyntax>, String> {
    if let Some(found) = lock(&SCHEMA_CACHE).get(&key(credentials)) {
        return Ok(found.clone());
    }
    let root = run(
        credentials,
        "",
        Scope::Base,
        "(objectClass=*)",
        &["schemaNamingContext", "subschemaSubentry"],
        1,
        1,
    )?
    .entries
    .into_iter()
    .next()
    .ok_or_else(|| "RootDSE returned no entry".to_string())?;
    let definitions = if let Some(base) = root.attr("schemaNamingContext") {
        let attributes = [
            "lDAPDisplayName",
            "attributeSyntax",
            "oMSyntax",
            "isSingleValued",
        ];
        schema::from_attribute_schema(
            &run(
                credentials,
                base,
                Scope::Subtree,
                "(objectClass=attributeSchema)",
                &attributes,
                1000,
                0,
            )?
            .entries,
        )
    } else if let Some(base) = root.attr("subschemaSubentry") {
        let entries = run(
            credentials,
            base,
            Scope::Base,
            "(objectClass=subschema)",
            &["attributeTypes"],
            1,
            1,
        )?
        .entries;
        schema::from_attribute_types(
            entries
                .first()
                .map_or(&[][..], |entry| entry.values("attributeTypes")),
        )
    } else {
        return Err("The server does not publish a schema".into());
    };
    lock(&SCHEMA_CACHE).insert(key(credentials), definitions.clone());
    Ok(definitions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::Kind;

    fn credentials(server: &str, password: &str) -> Credentials {
        Credentials {
            server: server.into(),
            username: "EXAMPLE\\user".into(),
            password: password.into(),
        }
    }

    fn status(rc: u32) -> LdapResult {
        LdapResult {
            rc,
            matched: String::new(),
            text: "detail".into(),
            refs: Vec::new(),
            ctrls: Vec::new(),
        }
    }

    #[test]
    fn requires_ldaps_and_credentials_before_connecting() {
        assert!(
            query(
                &credentials("ldap://dc", "x"),
                "",
                0,
                "(objectClass=*)",
                10,
                0
            )
            .unwrap_err()
            .contains("ldaps://")
        );
        assert!(
            query(
                &credentials("ldaps://dc", ""),
                "",
                0,
                "(objectClass=*)",
                10,
                0
            )
            .unwrap_err()
            .contains("password")
        );
        assert!(page_start(&credentials("ldap://dc", "x"), "DC=x", 10).is_err());
        assert!(
            read_entry(&credentials("ldap://dc", "x"), "DC=x")
                .unwrap_err()
                .contains("ldaps://")
        );
        assert!(
            load_schema(&credentials("ldap://dc", "x"))
                .unwrap_err()
                .contains("ldaps://")
        );
    }

    #[test]
    fn rejects_invalid_scope_and_empty_base_before_connecting() {
        assert_eq!(
            query(&credentials("ldaps://dc", "x"), "", 7, "(x=*)", 10, 0).unwrap_err(),
            "Invalid search scope"
        );
        assert_eq!(
            query(&credentials("ldaps://dc", "x"), "", 2, "(x=*)", 10, 0).unwrap_err(),
            "Base DN is empty"
        );
    }

    #[test]
    fn unknown_paging_session_is_an_error_and_close_is_idempotent() {
        assert_eq!(page_next(987_654).unwrap_err(), "Paging session expired");
        page_close(987_654);
        page_close(987_654);
    }

    #[test]
    fn tls_exception_is_scoped_to_server_and_user() {
        set_tls_exception("ldaps://a", "u", true);
        assert!(tls_exception("ldaps://a", "u"));
        assert!(!tls_exception("ldaps://a", "other"));
        set_tls_exception("ldaps://a", "u", false);
        assert!(!tls_exception("ldaps://a", "u"));
    }

    #[test]
    fn changing_the_tls_exception_or_disconnecting_retires_pooled_connections() {
        let generation = || {
            lock(&POOLS)
                .get(&("ldaps://tls".to_owned(), "u".to_owned()))
                .map_or(0, |p| p.generation)
        };
        let start = generation();
        set_tls_exception("ldaps://tls", "u", true);
        set_tls_exception("ldaps://tls", "u", true);
        assert_eq!(generation(), start + 1);
        set_tls_exception("ldaps://tls", "u", false);
        disconnect("ldaps://tls", "u");
        assert_eq!(generation(), start + 3);
    }

    #[test]
    fn page_size_is_clamped() {
        assert_eq!(page_size(0), 1);
        assert_eq!(page_size(5000), 1000);
        assert_eq!(page_size(200), 200);
    }

    #[test]
    fn size_limit_is_truncation_and_other_codes_are_errors() {
        assert!(matches!(outcome(&status(0), "Search"), Ok(false)));
        assert!(matches!(outcome(&status(4), "Search"), Ok(true)));
        match outcome(&status(32), "Search") {
            Err(Failure::Server(message)) => assert_eq!(message, "Search failed (LDAP 32): detail"),
            _ => panic!("expected a server failure"),
        }
    }

    #[test]
    fn search_excludes_referral_entries() {
        let ordinary = Entry::new(
            "cn=Alice,dc=example,dc=org".into(),
            vec![("objectClass".into(), vec!["person".into()])],
        );
        let pointer = referral(vec!["ldap://dc.example.org/dc=example,dc=org".into()]).unwrap();
        assert_ne!(ordinary.kind(), Kind::Referral);
        assert_eq!(pointer.kind(), Kind::Referral);
        assert_eq!(
            vec![ordinary.clone(), pointer]
                .into_iter()
                .filter(|entry| entry.kind() != Kind::Referral)
                .collect::<Vec<_>>()
                .len(),
            1
        );
    }

    #[test]
    fn referral_urls_yield_their_target_dn() {
        assert_eq!(
            referral_dn("ldap://dc.example.com/DC=DomainDnsZones,DC=example,DC=com").as_deref(),
            Some("DC=DomainDnsZones,DC=example,DC=com")
        );
        assert_eq!(
            referral_dn("ldaps://h:636/ou=Sales%20EMEA,dc=example,dc=org??one").as_deref(),
            Some("ou=Sales EMEA,dc=example,dc=org")
        );
        assert_eq!(referral_dn("ldap://h"), None);
        assert_eq!(referral_dn("ldap://h/"), None);
        assert_eq!(referral_dn("ldap://h/%zz"), None);
        assert_eq!(referral_dn("not a url"), None);
    }

    #[test]
    fn referral_entries_are_leaves_that_keep_every_url() {
        let urls = vec![
            "ldap://a.example.com/dc=a,dc=example,dc=com".to_owned(),
            "ldap://b.example.com/dc=a,dc=example,dc=com".to_owned(),
        ];
        let entry = referral(urls.clone()).unwrap();
        assert_eq!(entry.dn, "dc=a,dc=example,dc=com");
        assert_eq!(entry.kind(), Kind::Referral);
        assert!(!entry.container());
        assert_eq!(entry.values("ref"), urls.as_slice());
        assert_eq!(referral(vec!["opaque".into()]).unwrap().dn, "opaque");
        assert!(referral(Vec::new()).is_none());
    }
}
