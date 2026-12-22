use distinguished_core::ldap;
use std::collections::HashMap;

pub use distinguished_core::entry::{Entry, Kind};
pub use distinguished_core::ldap::{Page, QueryResult};

#[derive(Clone)]
pub struct Credentials {
    pub server: String,
    pub username: String,
    pub password: String,
    pub page_size: i32,
}

impl Credentials {
    fn core(&self) -> ldap::Credentials {
        ldap::Credentials {
            server: self.server.clone(),
            username: self.username.clone(),
            password: self.password.clone(),
        }
    }

    pub fn query(
        &self,
        base: &str,
        scope: i32,
        filter: &str,
        limit: i32,
    ) -> Result<QueryResult, String> {
        ldap::query(&self.core(), base, scope, filter, self.page_size, limit)
    }

    pub fn read_entry(&self, dn: &str) -> Result<Entry, String> {
        ldap::read_entry(&self.core(), dn)
    }

    pub fn schema(&self) -> Result<HashMap<String, String>, String> {
        Ok(ldap::load_schema(&self.core())?
            .into_iter()
            .map(|(name, syntax)| (name, syntax.oid))
            .collect())
    }

    pub fn start_page(&self, base: &str) -> Result<Page, String> {
        ldap::page_start(&self.core(), base, self.page_size)
    }

    pub fn disconnect(&self) {
        ldap::disconnect(&self.server, &self.username);
    }
}

pub fn next_page(session: u64) -> Result<Page, String> {
    ldap::page_next(session)
}
pub fn close_page(session: u64) {
    if session != 0 {
        ldap::page_close(session);
    }
}
